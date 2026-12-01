//! 轉檔工作：複製、並行試轉、取消、原子寫入、進度事件。不依賴 Tauri，方便測試。

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::encoders::{avif, webp};
use crate::metrics::{Psnr, psnr_rgba};
use crate::scanner::{self, Action, Entry, ScanResult, SourceKind};
use crate::select::{Candidate, Picker, Selection, bisect, bisect_into, bisect_steps, select};
use crate::source::{self, SourceImage};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Format {
    Webp,
    Avif,
}

impl Format {
    pub fn ext(self) -> &'static str {
        match self {
            Format::Webp => "webp",
            Format::Avif => "avif",
        }
    }
}

fn default_formats() -> Vec<Format> {
    vec![Format::Webp]
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    Copy,
    /// 來源是資料夾時在資料夾內轉檔；來源是圖片時輸出到各自原圖旁
    InPlace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Layout {
    SideBySide,
    PerFormatFolder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WhenLarger {
    ForceOutput,
    KeepOriginal,
}

/// 畫質下限（PSNR ≥ 40 dB，即 Tier 40）未達到時的處理方式。
/// 預設 `Allow` 不強制 40 dB，選 `KeepOriginal` 或 `Lossless` 時才啟用 40 dB 下限。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BelowFloor {
    /// 不設 40 dB 下限，照樣依 Tier 與體積規則輸出最佳結果（同 cpwebp.sh）。
    #[default]
    Allow,
    /// 不輸出這個格式，保留原圖。
    KeepOriginal,
    /// 改用數學無損編碼，畫質一定達標，但體積可能比原圖大。
    Lossless,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobOptions {
    pub sources: Vec<String>,
    pub target: Option<String>,
    pub mode: Mode,
    pub concurrency: usize,
    /// 只在原地模式生效：輸出成功後刪除原始圖。
    pub delete_original: bool,
    pub output_layout: Layout,
    pub when_larger: WhenLarger,
    /// 畫質下限（40 dB）沒達到時的處理；未傳時不設下限（照樣輸出）。
    #[serde(default)]
    pub below_floor: BelowFloor,
    /// 要輸出的格式，至少一種；同一張圖依 WebP、AVIF 的順序處理，原圖只解碼一次。
    #[serde(default = "default_formats")]
    pub output_formats: Vec<Format>,
    /// AVIF 的參數策略，預設固定參數。
    #[serde(default)]
    pub avif_strategy: avif::AvifStrategy,
    /// WebP 無損的壓縮力度（PNG 的第一組試轉與未達 40 dB 時的無損），預設平衡（`-z 6`）。
    #[serde(default)]
    pub webp_lossless: webp::LosslessEffort,
    /// 已轉過的格式不再轉：輸出位置已有檔案、同批會複製過去，或原圖旁已有同名輸出。
    #[serde(default = "yes")]
    pub skip_converted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Ok,
    Larger,
    /// 開了畫質下限且選「保留原圖」，沒有結果達到 40 dB，沒有寫出。
    BelowFloor,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileResult {
    pub path: String,
    pub format: Format,
    pub status: Status,
    /// 是否真的寫出檔案（「比原圖大時保留原圖」會是 false）。
    pub written: bool,
    pub orig_bytes: u64,
    pub out_bytes: Option<u64>,
    pub psnr: Option<Psnr>,
    pub tier: Option<u8>,
    pub trial: Option<String>,
    /// 輸出檔絕對路徑，供「在 Finder 顯示」。
    pub output_path: Option<String>,
    /// 原圖絕對路徑，供報告比對新舊圖。
    pub source_path: String,
    /// 原地模式勾了刪除原圖，且已刪掉（無法再比對原圖）。
    pub source_deleted: bool,
    pub error: Option<String>,
    /// 這個格式跑過的每組試轉，依執行順序（含未達標改用無損的那次），供報告查看選擇依據。
    pub trials: Vec<TrialRecord>,
}

/// 一次試轉的結果摘要（不含編碼資料）。成功時有體積與畫質，失敗時只有 `error`。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrialRecord {
    pub name: String,
    pub bytes: Option<u64>,
    pub psnr: Option<Psnr>,
    pub tier: Option<u8>,
    pub error: Option<String>,
}

impl TrialRecord {
    fn of(name: &str, r: &Result<Candidate, String>) -> Self {
        match r {
            Ok(c) => TrialRecord {
                name: name.to_string(),
                bytes: Some(c.data.len() as u64),
                psnr: Some(c.psnr),
                tier: Some(c.tier),
                error: None,
            },
            Err(e) => TrialRecord {
                name: name.to_string(),
                bytes: None,
                psnr: None,
                tier: None,
                error: Some(e.clone()),
            },
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ProgressEvent {
    JobStarted {
        total: usize,
        /// 每種格式都已轉過、整張跳過的圖片數。
        skipped: usize,
        copy_total: usize,
        concurrency: usize,
        output_root: Option<String>,
    },
    CopyProgress {
        done: usize,
        total: usize,
    },
    FileStarted {
        path: String,
    },
    /// 某格式開始一次編碼。index／total 為該格式內的第幾組參數（AVIF 固定參數只有 1 組）。
    TrialStarted {
        path: String,
        format: Format,
        index: usize,
        total: usize,
        name: String,
    },
    /// 一張圖的所有格式都處理完（取消時可能只有部分格式）。
    FileDone {
        path: String,
        results: Vec<FileResult>,
    },
    JobDone {
        canceled: bool,
        elapsed_ms: u64,
        error: Option<String>,
    },
}

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// 執行一個工作；回傳前一定會送出 `JobDone`。
pub fn run(opts: &JobOptions, cancel: &AtomicBool, emit: &(dyn Fn(ProgressEvent) + Sync)) {
    let t0 = Instant::now();
    let error = run_inner(opts, cancel, emit).err();
    emit(ProgressEvent::JobDone {
        canceled: cancel.load(Ordering::Relaxed),
        elapsed_ms: t0.elapsed().as_millis() as u64,
        error,
    });
}

fn run_inner(
    opts: &JobOptions,
    cancel: &AtomicBool,
    emit: &(dyn Fn(ProgressEvent) + Sync),
) -> Result<(), String> {
    let formats = normalized_formats(opts)?;
    let sources: Vec<PathBuf> = opts.sources.iter().map(PathBuf::from).collect();
    let scan = scanner::scan(&sources)?;
    let out_root = plan_output_root(opts, &scan)?;
    if let Some(root) = &out_root
        && opts.mode == Mode::Copy
    {
        std::fs::create_dir_all(root).map_err(|e| format!("無法建立目標資料夾：{e}"))?;
    }

    let plan = plan_converts(opts, out_root.as_deref(), &scan, &formats);
    // 選圖片＋複製到目標：只把轉出的檔寫進目標，不複製原圖
    let copies: Vec<&Entry> = if copies_originals(opts, &scan) {
        scan.entries.iter().collect()
    } else {
        Vec::new()
    };
    let concurrency = opts.concurrency.clamp(1, 64);
    // 工作池已經同時處理多張圖，每張 AVIF 分到的執行緒要壓低，否則總數會變成 N × 核心數
    let cpus = std::thread::available_parallelism().map_or(4, |n| n.get());
    let ctx = Ctx {
        opts,
        avif_threads: (cpus / concurrency).max(1),
        cancel,
        emit,
    };
    emit(ProgressEvent::JobStarted {
        total: plan.todo.len(),
        skipped: plan.skipped,
        copy_total: copies.len(),
        concurrency,
        output_root: out_root.as_ref().map(|p| p.to_string_lossy().into_owned()),
    });

    if let Some(root) = &out_root
        && opts.mode == Mode::Copy
    {
        for (i, e) in copies.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            let dest = root.join(&e.rel_path);
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|err| format!("無法建立 {}：{err}", parent.display()))?;
            }
            std::fs::copy(&e.abs_path, &dest)
                .map_err(|err| format!("複製 {} 失敗：{err}", e.rel_path))?;
            emit(ProgressEvent::CopyProgress {
                done: i + 1,
                total: copies.len(),
            });
        }
    }

    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(concurrency)
        .build()
        .map_err(|e| format!("無法建立工作池：{e}"))?;
    pool.install(|| {
        plan.todo.par_iter().for_each(|(e, formats)| {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            emit(ProgressEvent::FileStarted {
                path: e.rel_path.clone(),
            });
            let results = convert_one(&ctx, out_root.as_deref(), e, formats);
            if !results.is_empty() {
                emit(ProgressEvent::FileDone {
                    path: e.rel_path.clone(),
                    results,
                });
            }
        });
    });
    Ok(())
}

fn copies_originals(opts: &JobOptions, scan: &ScanResult) -> bool {
    opts.mode == Mode::Copy && scan.kind == SourceKind::Folder
}

/// 複製到目標時，原圖（含既有的 webp／avif）會被複製到的位置。
fn copy_targets(opts: &JobOptions, root: Option<&Path>, scan: &ScanResult) -> Vec<PathBuf> {
    match root {
        Some(root) if copies_originals(opts, scan) => scan
            .entries
            .iter()
            .map(|e| root.join(&e.rel_path))
            .collect(),
        _ => Vec::new(),
    }
}

/// macOS 預設不分大小寫，比對路徑時一律轉小寫。
fn path_key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

/// 這次要轉的圖，與每張還缺的格式。
struct Plan<'a> {
    todo: Vec<(&'a Entry, Vec<Format>)>,
    /// 每種格式都已轉過、整張跳過的圖片數。
    skipped: usize,
}

/// `run` 與 `preflight` 共用：開了「跳過已轉過」時，輸出已存在、同批會複製過去，
/// 或原圖旁已有同名輸出的格式不再轉；全部格式都有的整張跳過。
fn plan_converts<'a>(
    opts: &JobOptions,
    root: Option<&Path>,
    scan: &'a ScanResult,
    formats: &[Format],
) -> Plan<'a> {
    let copied: std::collections::HashSet<String> = copy_targets(opts, root, scan)
        .iter()
        .map(|p| path_key(p))
        .collect();
    let mut plan = Plan {
        todo: Vec::new(),
        skipped: 0,
    };
    for e in scan.entries.iter().filter(|e| e.action == Action::Convert) {
        let need: Vec<Format> = formats
            .iter()
            .copied()
            .filter(|&f| {
                if !opts.skip_converted {
                    return true;
                }
                let dest = output_path(opts, root, e, f);
                let done = e.existing_outputs.iter().any(|x| x == f.ext())
                    || dest.exists()
                    || copied.contains(&path_key(&dest));
                !done
            })
            .collect();
        if need.is_empty() {
            plan.skipped += 1;
        } else {
            plan.todo.push((e, need));
        }
    }
    plan
}

fn normalized_formats(opts: &JobOptions) -> Result<Vec<Format>, String> {
    let mut formats = opts.output_formats.clone();
    formats.sort();
    formats.dedup();
    if formats.is_empty() {
        return Err("請至少選擇一種輸出格式".into());
    }
    if formats.contains(&Format::Avif) {
        opts.avif_strategy.validate()?;
    }
    Ok(formats)
}

/// 輸出根目錄：複製模式為目標（來源是資料夾或圖片皆可）；原地模式來源是資料夾時為來源，是圖片時為 None（各自輸出到原圖旁）。
fn plan_output_root(opts: &JobOptions, scan: &ScanResult) -> Result<Option<PathBuf>, String> {
    match (opts.mode, scan.kind) {
        (Mode::InPlace, SourceKind::Files) => Ok(None),
        (Mode::InPlace, SourceKind::Folder) => Ok(scan.root.as_ref().map(PathBuf::from)),
        (Mode::Copy, kind) => {
            let target = opts
                .target
                .as_deref()
                .filter(|t| !t.trim().is_empty())
                .ok_or("請選擇目標資料夾")?;
            let target = PathBuf::from(target);
            // 不在這裡建立目標資料夾：預檢也走這段，不能有副作用
            if kind == SourceKind::Folder {
                let src = PathBuf::from(scan.root.as_deref().unwrap_or_default());
                let (s, t) = (canon(&src), canon_lenient(&target));
                if s == t {
                    return Err("目標與來源相同，請改用原地處理".into());
                }
                if t.starts_with(&s) {
                    return Err("目標資料夾不能放在來源資料夾裡面".into());
                }
            }
            Ok(Some(target))
        }
    }
}

fn canon(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}

/// 路徑還不存在時，取最近一層存在的上層做 canonicalize，再接回其餘部分
/// （macOS 的 /var 與 /private/var 這類連結才比得出來）。
fn canon_lenient(p: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut cur = p;
    loop {
        if let Ok(c) = cur.canonicalize() {
            return rest.iter().rev().fold(c, |acc, part| acc.join(part));
        }
        match (cur.file_name(), cur.parent()) {
            (Some(name), Some(parent)) => {
                rest.push(name.to_os_string());
                cur = parent;
            }
            _ => return p.to_path_buf(),
        }
    }
}

/// 預檢結果：開始前給使用者確認的摘要，不寫入任何檔案。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preflight {
    pub convert_count: usize,
    pub convert_bytes: u64,
    /// 每種格式都已轉過、這次跳過的圖片數。
    pub skipped_count: usize,
    /// 複製模式才有：要複製到目標的檔案（含會轉檔的原圖）。
    pub copy_count: usize,
    pub copy_bytes: u64,
    pub formats: Vec<Format>,
    /// 會寫出的輸出檔數（轉檔張數 × 格式數）。
    pub output_count: usize,
    /// 複製模式為目標、原地模式為來源資料夾；原地處理圖片時為 None。
    pub output_root: Option<String>,
    /// 複製模式：目標資料夾是否已存在。
    pub target_exists: bool,
    /// 已存在、會被覆寫的檔案數（輸出檔與複製過去的原圖）。
    pub overwrite_count: usize,
    /// 前幾個會被覆寫的檔案，相對於輸出根目錄（沒有輸出根目錄時為完整路徑）。
    pub overwrite_samples: Vec<String>,
    pub clash_groups: Vec<String>,
    /// 原地模式勾了刪除原圖時，可能被刪的原圖數。
    pub delete_count: usize,
}

const OVERWRITE_SAMPLES: usize = 5;

/// 與 `run` 用同一套規則算出輸出路徑，檢查設定是否可執行、哪些檔案會被覆寫。
pub fn preflight(opts: &JobOptions) -> Result<Preflight, String> {
    let formats = normalized_formats(opts)?;
    let sources: Vec<PathBuf> = opts.sources.iter().map(PathBuf::from).collect();
    let scan = scanner::scan(&sources)?;
    let out_root = plan_output_root(opts, &scan)?;
    let plan = plan_converts(opts, out_root.as_deref(), &scan, &formats);
    if plan.todo.is_empty() {
        return Err(if plan.skipped > 0 {
            format!("{} 張圖片都已轉過，沒有需要轉檔的圖片", plan.skipped)
        } else {
            "沒有可轉檔的圖片".into()
        });
    }

    let targets = copy_targets(opts, out_root.as_deref(), &scan);
    let (copy_count, copy_bytes) = if copies_originals(opts, &scan) {
        (
            scan.entries.len(),
            scan.entries.iter().map(|e| e.size).sum(),
        )
    } else {
        (0, 0)
    };
    // 同一批複製過去的檔案也會被輸出蓋掉（關閉「跳過已轉過」時）
    let copied: std::collections::HashSet<String> = targets.iter().map(|p| path_key(p)).collect();
    let mut existing: Vec<&PathBuf> = targets.iter().filter(|p| p.exists()).collect();
    let outputs: Vec<PathBuf> = plan
        .todo
        .iter()
        .flat_map(|(e, fs)| {
            fs.iter()
                .map(|&f| output_path(opts, out_root.as_deref(), e, f))
        })
        .collect();
    existing.extend(
        outputs
            .iter()
            .filter(|p| p.exists() || copied.contains(&path_key(p))),
    );
    let show = |p: &Path| match &out_root {
        Some(root) => p
            .strip_prefix(root)
            .unwrap_or(p)
            .to_string_lossy()
            .into_owned(),
        None => p.to_string_lossy().into_owned(),
    };

    Ok(Preflight {
        convert_count: plan.todo.len(),
        convert_bytes: plan.todo.iter().map(|(e, _)| e.size).sum(),
        skipped_count: plan.skipped,
        copy_count,
        copy_bytes,
        output_count: outputs.len(),
        target_exists: opts.mode == Mode::Copy && out_root.as_ref().is_some_and(|r| r.exists()),
        overwrite_count: existing.len(),
        overwrite_samples: existing
            .iter()
            .take(OVERWRITE_SAMPLES)
            .map(|p| show(p))
            .collect(),
        clash_groups: scan.clash_groups.clone(),
        delete_count: if opts.mode == Mode::InPlace && opts.delete_original {
            plan.todo.len()
        } else {
            0
        },
        formats,
        output_root: out_root.map(|p| p.to_string_lossy().into_owned()),
    })
}

fn output_path(opts: &JobOptions, root: Option<&Path>, e: &Entry, format: Format) -> PathBuf {
    let rel = format!(
        "{}.{}",
        e.output_base.as_deref().unwrap_or_default(),
        format.ext()
    );
    match root {
        // 選圖片＋複製到目標時，相對路徑是相對於所有圖片共同的上層資料夾，不同資料夾的同名圖不會互蓋
        Some(root) => {
            let base = if opts.output_layout == Layout::PerFormatFolder {
                root.join(format.ext())
            } else {
                root.to_path_buf()
            };
            base.join(rel)
        }
        // 原地處理圖片來源時，相對路徑可能帶資料夾（不同資料夾的同名圖），輸出只取檔名放在原圖旁
        None => e
            .abs_path
            .with_file_name(rel.rsplit('/').next().unwrap_or(&rel)),
    }
}

/// 單次工作內不變的參數，傳給每張圖的處理函式。
struct Ctx<'a> {
    opts: &'a JobOptions,
    avif_threads: usize,
    cancel: &'a AtomicBool,
    emit: &'a (dyn Fn(ProgressEvent) + Sync),
}

impl Ctx<'_> {
    fn canceled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

/// 處理一張圖的指定格式（已轉過的格式不在其中）。取消時只回傳已完成的格式（可能為空，空的不算進報告）。
fn convert_one(ctx: &Ctx, root: Option<&Path>, e: &Entry, formats: &[Format]) -> Vec<FileResult> {
    let blank = |format| FileResult {
        path: e.rel_path.clone(),
        format,
        status: Status::Failed,
        written: false,
        orig_bytes: e.size,
        out_bytes: None,
        psnr: None,
        tier: None,
        trial: None,
        output_path: None,
        source_path: e.abs_path.to_string_lossy().into_owned(),
        source_deleted: false,
        error: None,
        trials: Vec::new(),
    };
    let src = match source::load(&e.abs_path) {
        Ok(s) => s,
        Err(err) => {
            return formats
                .iter()
                .map(|&f| FileResult {
                    error: Some(err.clone()),
                    ..blank(f)
                })
                .collect();
        }
    };

    let mut results = Vec::new();
    for &format in formats {
        let Some((selection, trials)) = select_format(ctx, e, &src, format) else {
            return results; // 取消
        };
        let dest = output_path(ctx.opts, root, e, format);
        let result = FileResult {
            trials,
            ..blank(format)
        };
        results.push(finish_format(ctx, result, selection, &dest));
    }

    if ctx.opts.mode == Mode::InPlace
        && ctx.opts.delete_original
        // 每種格式都真的寫出，才刪原圖（「比原圖大時保留原圖」的格式還要靠它）
        && results.iter().all(|r| r.written)
        && results
            .iter()
            .filter_map(|r| r.output_path.as_deref())
            .all(|p| canon(Path::new(p)) != canon(&e.abs_path))
    {
        match std::fs::remove_file(&e.abs_path) {
            Ok(()) => results.iter_mut().for_each(|r| r.source_deleted = true),
            Err(err) => {
                for r in &mut results {
                    r.error = Some(format!("已輸出，但刪除原圖失敗：{err}"));
                }
            }
        }
    }
    results
}

/// 跑某格式的試轉並挑選，連同每組試轉的紀錄；取消時回傳 None。
fn select_format(
    ctx: &Ctx,
    e: &Entry,
    src: &SourceImage,
    format: Format,
) -> Option<(Selection, Vec<TrialRecord>)> {
    let is_png = e.ext == "png";
    let floor = ctx.opts.below_floor != BelowFloor::Allow;
    let log = RefCell::new(Vec::new());
    let track = |name: &str, r: Result<Candidate, String>| {
        log.borrow_mut().push(TrialRecord::of(name, &r));
        r
    };
    let started = |index, total, name: &str| {
        (ctx.emit)(ProgressEvent::TrialStarted {
            path: e.rel_path.clone(),
            format,
            index,
            total,
            name: name.to_string(),
        })
    };
    let selection = match format {
        Format::Webp => 'webp: {
            let plan = webp::search_plan(is_png, ctx.opts.webp_lossless);
            // JPG 補跑近無損時才把那幾次加進總數
            let total = Cell::new(plan.max_trials());
            let run = |t: webp::Trial| {
                if ctx.canceled() {
                    return None;
                }
                let index = log.borrow().len() + 1;
                started(index, total.get().max(index), &t.name);
                let name = t.name.clone();
                let r = webp::encode(src, t.params).and_then(|data| {
                    let (_, _, px) = webp::decode_rgba(&data)?;
                    Ok(Candidate::new(t.name, data, psnr_rgba(&src.rgba, &px)?))
                });
                Some(track(&name, r))
            };
            let mut picker = Picker::new(e.size, floor);
            // PNG 多是截圖、介面、文字：無損比原圖小就用無損，不拿有損去換更小的體積
            if let Some(t) = plan.lossless.clone() {
                match run(t) {
                    None => break 'webp Selection::Canceled,
                    Some(Ok(c)) if (c.data.len() as u64) < e.size && c.tier == 40 => {
                        break 'webp Selection::Smaller(c);
                    }
                    Some(r) => picker.take(r),
                }
            }
            if bisect_into(&mut picker, &plan.lossy, |q, _| run(webp::lossy_trial(q))).is_none() {
                break 'webp Selection::Canceled;
            }
            // 有損到不了 40 dB（例如 4:4:4 JPG 的彩色細字）或比原圖大時，先試近無損再考慮無損
            if plan.near_always || !picker.has_smaller() {
                if !plan.near_always {
                    total.set(total.get() + plan.near_steps());
                }
                if bisect_into(&mut picker, &plan.near, |l, _| run(webp::near_trial(l))).is_none() {
                    break 'webp Selection::Canceled;
                }
            }
            picker.finish()
        }
        Format::Avif => {
            let params = avif::script_params(is_png);
            let jpeg = if is_png {
                None
            } else {
                std::fs::read(&e.abs_path).ok()
            };
            let yuv = avif::resolve_yuv(params.yuv, src, jpeg.as_deref());
            let encode = |p: avif::AvifParams| {
                let name = p.name(yuv);
                let r = avif::encode(src, p, yuv, ctx.avif_threads).and_then(|data| {
                    let (_, _, px) = avif::decode_rgba(&data)?;
                    Ok(Candidate::new(
                        name.clone(),
                        data,
                        psnr_rgba(&src.rgba, &px)?,
                    ))
                });
                track(&name, r)
            };
            match ctx.opts.avif_strategy {
                avif::AvifStrategy::Fixed => select(e.size, floor, [params], |p| {
                    if ctx.canceled() {
                        return None;
                    }
                    started(1, 1, &p.name(yuv));
                    Some(encode(p))
                }),
                avif::AvifStrategy::Search {
                    min_quality,
                    max_quality,
                } => {
                    // 範圍已在 normalized_formats 驗證過
                    let levels = avif::search_levels(min_quality, max_quality).unwrap_or_default();
                    let total = bisect_steps(levels.len());
                    bisect(e.size, floor, &levels, |quality, step| {
                        if ctx.canceled() {
                            return None;
                        }
                        let p = avif::AvifParams { quality, ..params };
                        started(step, total, &p.name(yuv));
                        Some(encode(p))
                    })
                }
            }
        }
    };
    if matches!(selection, Selection::Canceled) {
        return None;
    }
    if !(matches!(selection, Selection::BelowFloor(_))
        && ctx.opts.below_floor == BelowFloor::Lossless)
    {
        return Some((selection, log.into_inner()));
    }

    // 沒有結果達到 40 dB：改用數學無損再編一次
    if ctx.canceled() {
        return None;
    }
    let (name, encoded) = match format {
        Format::Webp => {
            let n = log.borrow().len() + 1;
            let name = ctx.opts.webp_lossless.name();
            started(n, n, &name);
            let data = webp::encode(src, ctx.opts.webp_lossless.params());
            (
                name,
                data.and_then(|d| webp::decode_rgba(&d).map(|px| (d, px.2))),
            )
        }
        Format::Avif => {
            let speed = avif::script_params(is_png).speed;
            let name = avif::lossless_name(speed);
            started(1, 1, &name);
            let data = avif::encode_lossless(src, speed, ctx.avif_threads);
            (
                name,
                data.and_then(|d| avif::decode_rgba(&d).map(|px| (d, px.2))),
            )
        }
    };
    let cand = encoded.and_then(|(data, px)| {
        Ok(Candidate::new(
            name.clone(),
            data,
            psnr_rgba(&src.rgba, &px)?,
        ))
    });
    let cand = track(&name, cand);
    let selection = match cand {
        Err(err) => Selection::Failed(err),
        Ok(c) if (c.data.len() as u64) < e.size => Selection::Smaller(c),
        Ok(c) => Selection::Larger(c),
    };
    Some((selection, log.into_inner()))
}

/// 依挑選結果填報告並寫檔。
fn finish_format(
    ctx: &Ctx,
    mut result: FileResult,
    selection: Selection,
    dest: &Path,
) -> FileResult {
    let (cand, status) = match selection {
        Selection::Canceled => unreachable!("取消已在 select_format 處理"),
        Selection::Failed(err) => {
            result.error = Some(err);
            return result;
        }
        Selection::Smaller(c) => (c, Status::Ok),
        Selection::Larger(c) => (c, Status::Larger),
        // 只有「保留原圖」會走到這裡（「改用無損」已在 select_format 換成無損結果）
        Selection::BelowFloor(c) => (c, Status::BelowFloor),
    };
    result.status = status;
    result.out_bytes = Some(cand.data.len() as u64);
    result.psnr = Some(cand.psnr);
    result.tier = Some(cand.tier);
    result.trial = Some(cand.trial.clone());

    if status == Status::BelowFloor
        || (status == Status::Larger && ctx.opts.when_larger == WhenLarger::KeepOriginal)
    {
        return result;
    }
    if let Err(err) = write_atomic(dest, &cand.data) {
        result.status = Status::Failed;
        result.error = Some(err);
        return result;
    }
    result.written = true;
    result.output_path = Some(dest.to_string_lossy().into_owned());
    result
}

/// 先寫到同資料夾的隱藏暫存檔再 rename，中途失敗不會留下半個檔。
fn write_atomic(dest: &Path, data: &[u8]) -> Result<(), String> {
    let parent = dest.parent().ok_or("輸出路徑沒有上層資料夾")?;
    std::fs::create_dir_all(parent).map_err(|e| format!("無法建立 {}：{e}", parent.display()))?;
    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".{name}.cpwebp-{}-{seq}.tmp", std::process::id()));
    std::fs::write(&tmp, data).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("寫入失敗：{e}")
    })?;
    std::fs::rename(&tmp, dest).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("寫入失敗：{e}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("cpwebp-job-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn write_png(path: &Path, w: u32, h: u32) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let img = image::RgbaImage::from_fn(w, h, |x, y| {
            image::Rgba([(x * 7) as u8, (y * 3) as u8, ((x ^ y) * 5) as u8, 255])
        });
        img.save(path).unwrap();
    }

    fn opts(src: &Path, target: Option<&Path>, mode: Mode) -> JobOptions {
        JobOptions {
            sources: vec![src.to_string_lossy().into()],
            target: target.map(|t| t.to_string_lossy().into()),
            mode,
            concurrency: 4,
            delete_original: false,
            output_layout: Layout::SideBySide,
            when_larger: WhenLarger::ForceOutput,
            below_floor: BelowFloor::default(),
            output_formats: vec![Format::Webp],
            avif_strategy: avif::AvifStrategy::Fixed,
            webp_lossless: webp::LosslessEffort::Balanced,
            skip_converted: true,
        }
    }

    /// 高熵雜訊 PNG：AVIF 品質鎖在 0 到 5 時一定到不了 40 dB。
    fn floor_case(name: &str, below: BelowFloor, delete: bool) -> (PathBuf, Vec<FileResult>) {
        let root = tmpdir(name);
        let mut seed = 7u32;
        let noise = image::RgbaImage::from_fn(48, 48, |_, _| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let v = (seed >> 16) as u8;
            image::Rgba([v, v.wrapping_mul(5), v.wrapping_mul(11), 255])
        });
        noise.save(root.join("n.png")).unwrap();
        let mut o = opts(&root, None, Mode::InPlace);
        o.output_formats = vec![Format::Avif];
        o.avif_strategy = avif::AvifStrategy::Search {
            min_quality: 0,
            max_quality: 5,
        };
        o.below_floor = below;
        o.delete_original = delete;
        let res = results(&collect(&o, &AtomicBool::new(false)));
        (root, res)
    }

    /// 帶雜訊的 JPG：WebP、AVIF 固定參數下，寫出的檔案一定 ≥ 40 dB（不透明圖只算 RGB）。
    #[test]
    fn written_jpg_outputs_are_at_least_40_db() {
        let root = tmpdir("jpg-floor");
        let mut seed = 7u32;
        let noise = image::RgbImage::from_fn(64, 64, |x, y| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let v = (seed >> 24) as u8 / 4;
            image::Rgb([(x * 3) as u8 + v, (y * 3) as u8 + v, 128 + v])
        });
        noise.save(root.join("n.jpg")).unwrap();
        for below in [BelowFloor::Lossless, BelowFloor::KeepOriginal] {
            let mut o = opts(&root, None, Mode::InPlace);
            o.skip_converted = false;
            o.output_formats = vec![Format::Webp, Format::Avif];
            o.below_floor = below;
            let res = results(&collect(&o, &AtomicBool::new(false)));
            assert_eq!(res.len(), 2);
            for r in res.iter().filter(|r| r.written) {
                assert_eq!(r.tier, Some(40), "{below:?} {r:?}");
                assert!(
                    r.psnr.is_some_and(|p| match p {
                        Psnr::Inf => true,
                        Psnr::Db(v) => v >= 40.0,
                    }),
                    "{below:?} {r:?}"
                );
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn below_floor_keep_original_writes_nothing() {
        let (root, res) = floor_case("floor-keep", BelowFloor::KeepOriginal, false);
        let r = &res[0];
        assert_eq!(r.status, Status::BelowFloor, "{r:?}");
        assert!(!r.written && r.output_path.is_none());
        assert!(
            r.tier.unwrap() < 40 && r.psnr.is_some(),
            "報告附上最好的那份分數"
        );
        assert!(!root.join("n.avif").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn below_floor_lossless_outputs_exact_copy() {
        let (root, res) = floor_case("floor-lossless", BelowFloor::Lossless, false);
        let r = &res[0];
        assert!(r.written, "{r:?}");
        assert_eq!(r.psnr, Some(Psnr::Inf));
        assert_eq!(r.trial.as_deref(), Some("avif_lossless_s3"));
        assert!(root.join("n.avif").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn below_floor_allow_outputs_best_below_40_db() {
        let (root, res) = floor_case("floor-allow", BelowFloor::Allow, false);
        let r = &res[0];
        assert!(r.written, "{r:?}");
        assert_ne!(r.status, Status::BelowFloor);
        assert!(r.tier.unwrap() < 40, "不設下限時應直接輸出未達 40 dB 的最佳結果：{r:?}");
        assert!(
            r.trial.as_deref().is_some_and(|t| t.starts_with("avif_q")),
            "不應改用無損：{r:?}"
        );
        assert!(root.join("n.avif").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn png_lossless_follows_effort_setting() {
        for (effort, name) in [
            (webp::LosslessEffort::Balanced, "lossless_z6"),
            (webp::LosslessEffort::Smallest, "lossless_z9"),
        ] {
            let root = tmpdir(name);
            write_png(&root.join("a.png"), 40, 30);
            let o = JobOptions {
                webp_lossless: effort,
                ..opts(&root, None, Mode::InPlace)
            };
            let res = results(&collect(&o, &AtomicBool::new(false)));
            assert_eq!(res[0].trials[0].name, name);
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    /// 4:4:4 JPG 上每像素交錯的彩色細線（同 footer_bg.jpg 的金、紅細字）：WebP 有損固定 4:2:0，
    /// q100 也到不了 40 dB。以前直接改用無損、比原圖大；現在先在近無損等級上找，比原圖小且 ≥ 40 dB。
    #[test]
    fn jpg_below_floor_tries_near_lossless_before_lossless() {
        let root = tmpdir("jpg-near");
        // 深色平滑底，每 8 列一條 1 像素寬的紅色橫線、每 6 行一條金色直線
        let img = image::RgbImage::from_fn(192, 128, |x, y| {
            if y % 8 == 3 {
                [230, 30, 40].into()
            } else if x % 6 == 2 {
                [240, 200, 60].into()
            } else {
                [20 + (x / 16) as u8, 20, 24 + (y / 16) as u8].into()
            }
        });
        let mut buf = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 90)
            .encode_image(&img)
            .unwrap();
        std::fs::write(root.join("a.jpg"), &buf).unwrap();

        let mut o = opts(&root, None, Mode::InPlace);
        o.below_floor = BelowFloor::Lossless;
        let ev = collect(&o, &AtomicBool::new(false));
        let r = &results(&ev)[0];
        let names: Vec<_> = r.trials.iter().map(|t| t.name.as_str()).collect();
        let lossy: Vec<_> = r.trials.iter().filter(|t| t.name.starts_with("lossy_")).collect();
        assert!(!lossy.is_empty() && lossy.iter().all(|t| t.tier < Some(40)), "{names:?}");
        assert!(names.iter().any(|n| n.starts_with("near_")), "{names:?}");
        assert!(r.trial.as_deref().is_some_and(|t| t.starts_with("near_")), "{r:?}");
        assert_eq!((r.status, r.tier, r.written), (Status::Ok, Some(40), true), "{r:?}");
        assert!(r.out_bytes.unwrap() < buf.len() as u64);

        // 進度：補跑近無損後總數跟著加，index 連號且不超過 total
        let steps: Vec<_> = ev
            .iter()
            .filter_map(|e| match e {
                ProgressEvent::TrialStarted { index, total, .. } => Some((*index, *total)),
                _ => None,
            })
            .collect();
        assert_eq!(steps.len(), names.len());
        assert!(steps.iter().enumerate().all(|(i, &(n, t))| n == i + 1 && n <= t), "{steps:?}");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn every_trial_is_recorded_in_order() {
        // JPG 的 WebP：有損品質二分搜尋的每一步（JPG 不試近無損）；選中的那組在紀錄裡且數值一致
        let root = tmpdir("trial-log");
        image::RgbImage::from_fn(32, 24, |x, y| {
            image::Rgb([(x * 8) as u8, (y * 10) as u8, 90])
        })
        .save(root.join("a.jpg"))
        .unwrap();
        let o = opts(&root, None, Mode::InPlace);
        let res = results(&collect(&o, &AtomicBool::new(false)));
        let r = &res[0];
        let names: Vec<_> = r.trials.iter().map(|t| t.name.as_str()).collect();
        let plan = webp::search_plan(false, o.webp_lossless);
        assert!(
            !names.is_empty() && names.len() <= plan.max_trials(),
            "{names:?}"
        );
        assert!(names.iter().all(|n| n.starts_with("lossy_")), "{names:?}");
        let chosen = r
            .trials
            .iter()
            .find(|t| Some(&t.name) == r.trial.as_ref())
            .unwrap();
        assert_eq!(
            (chosen.bytes, chosen.psnr, chosen.tier),
            (r.out_bytes, r.psnr, r.tier)
        );
        assert!(
            r.trials
                .iter()
                .all(|t| t.bytes.is_some() && t.error.is_none())
        );
        std::fs::remove_dir_all(root).unwrap();

        // AVIF 品質搜尋都未達標：搜尋的每一步之後接著改用無損的那次
        let (root, res) = floor_case("trial-log-floor", BelowFloor::Lossless, false);
        let names: Vec<_> = res[0].trials.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names.last(), Some(&"avif_lossless_s3"), "{names:?}");
        assert!(
            names.len() >= 2
                && names[..names.len() - 1]
                    .iter()
                    .all(|n| n.starts_with("avif_q"))
        );
        assert!(
            res[0].trials[..names.len() - 1]
                .iter()
                .all(|t| t.tier < Some(40))
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn below_floor_keep_original_blocks_delete() {
        let (root, res) = floor_case("floor-delete", BelowFloor::KeepOriginal, true);
        assert!(!res[0].source_deleted);
        assert!(root.join("n.png").exists(), "沒有輸出就不能刪原圖");
        std::fs::remove_dir_all(root).unwrap();
    }

    fn collect(o: &JobOptions, cancel: &AtomicBool) -> Vec<ProgressEvent> {
        let events = Mutex::new(Vec::new());
        run(o, cancel, &|ev| events.lock().unwrap().push(ev));
        events.into_inner().unwrap()
    }

    fn results(ev: &[ProgressEvent]) -> Vec<FileResult> {
        ev.iter()
            .filter_map(|e| {
                if let ProgressEvent::FileDone { results, .. } = e {
                    Some(results.clone())
                } else {
                    None
                }
            })
            .flatten()
            .collect()
    }

    fn leftover_tmp(dir: &Path) -> Vec<PathBuf> {
        walkdir::WalkDir::new(dir)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .map(|e| e.into_path())
            .collect()
    }

    #[test]
    fn copy_mode_same_names_in_subfolders_do_not_collide() {
        // 已知問題 1：a/logo.png 與 b/logo.png 並行時暫存檔互相覆寫
        let root = tmpdir("copy");
        let (src, dst) = (root.join("src"), root.join("dst"));
        write_png(&src.join("a/logo.png"), 40, 30);
        write_png(&src.join("b/logo.png"), 50, 20);
        write_png(&src.join("icons/close.png"), 16, 16);
        image::RgbImage::from_pixel(16, 16, image::Rgb([200, 10, 10]))
            .save(src.join("icons/close.jpg"))
            .unwrap();
        std::fs::write(src.join("logo.svg"), "<svg/>").unwrap();

        let ev = collect(&opts(&src, Some(&dst), Mode::Copy), &AtomicBool::new(false));
        let res = results(&ev);
        assert_eq!(res.len(), 4);
        assert!(res.iter().all(|r| r.status != Status::Failed), "{res:?}");
        for f in [
            "a/logo.webp",
            "b/logo.webp",
            "icons/close.webp",
            "icons/close.png.webp",
            "logo.svg",
            "a/logo.png",
        ] {
            assert!(dst.join(f).exists(), "缺少 {f}");
        }
        // 兩張 logo 尺寸不同，輸出解碼後尺寸應各自對應原圖
        let (w, _, _) =
            webp::decode_rgba(&std::fs::read(dst.join("a/logo.webp")).unwrap()).unwrap();
        let (w2, _, _) =
            webp::decode_rgba(&std::fs::read(dst.join("b/logo.webp")).unwrap()).unwrap();
        assert_eq!((w, w2), (40, 50));
        assert!(leftover_tmp(&root).is_empty());
        assert!(matches!(
            ev.last(),
            Some(ProgressEvent::JobDone {
                canceled: false,
                error: None,
                ..
            })
        ));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn in_place_keeps_original_unless_asked() {
        let root = tmpdir("inplace");
        write_png(&root.join("x.png"), 20, 20);
        let mut o = opts(&root, None, Mode::InPlace);
        collect(&o, &AtomicBool::new(false));
        assert!(root.join("x.png").exists() && root.join("x.webp").exists());

        o.delete_original = true;
        o.skip_converted = false; // 上一輪已產生 x.webp
        collect(&o, &AtomicBool::new(false));
        assert!(!root.join("x.png").exists() && root.join("x.webp").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn failed_decode_is_reported() {
        // 已知問題 4：失敗要回報
        let root = tmpdir("fail");
        std::fs::write(root.join("broken.jpg"), b"not a jpeg").unwrap();
        let res = results(&collect(
            &opts(&root, None, Mode::InPlace),
            &AtomicBool::new(false),
        ));
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].status, Status::Failed);
        assert!(res[0].error.is_some());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn larger_can_keep_original() {
        let root = tmpdir("larger");
        // 雜訊圖存成 q5 JPG：原檔極小，WebP 用 q80 以上重壓只會更大
        let mut seed = 1u32;
        let noise = image::RgbImage::from_fn(64, 64, |_, _| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let v = (seed >> 16) as u8;
            image::Rgb([v, v.wrapping_mul(3), v.wrapping_mul(7)])
        });
        let file = std::fs::File::create(root.join("dot.jpg")).unwrap();
        image::codecs::jpeg::JpegEncoder::new_with_quality(file, 5)
            .encode_image(&noise)
            .unwrap();
        let mut o = opts(&root, None, Mode::InPlace);
        o.when_larger = WhenLarger::KeepOriginal;
        let res = results(&collect(&o, &AtomicBool::new(false)));
        assert_eq!(res[0].status, Status::Larger, "{:?}", res[0]);
        assert!(!res[0].written && !root.join("dot.webp").exists());
        assert!(res[0].out_bytes.unwrap() >= res[0].orig_bytes);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cancel_before_start_writes_nothing() {
        let root = tmpdir("cancel");
        write_png(&root.join("x.png"), 20, 20);
        let ev = collect(&opts(&root, None, Mode::InPlace), &AtomicBool::new(true));
        assert!(results(&ev).is_empty());
        assert!(!root.join("x.webp").exists());
        assert!(matches!(
            ev.last(),
            Some(ProgressEvent::JobDone { canceled: true, .. })
        ));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn both_formats_side_by_side_share_one_decode() {
        let root = tmpdir("both");
        let (src, dst) = (root.join("src"), root.join("dst"));
        write_png(&src.join("img/a.png"), 24, 16);
        image::RgbImage::from_pixel(16, 16, image::Rgb([30, 120, 200]))
            .save(src.join("img/b.jpg"))
            .unwrap();
        let mut o = opts(&src, Some(&dst), Mode::Copy);
        o.output_formats = vec![Format::Avif, Format::Webp, Format::Avif]; // 順序、重複都不影響
        let ev = collect(&o, &AtomicBool::new(false));

        let done: Vec<_> = ev
            .iter()
            .filter(|e| matches!(e, ProgressEvent::FileDone { .. }))
            .collect();
        assert_eq!(done.len(), 2, "每張圖一個 FileDone");
        let res = results(&ev);
        assert_eq!(res.len(), 4);
        assert!(res.iter().all(|r| r.status != Status::Failed), "{res:?}");
        for f in ["img/a.webp", "img/a.avif", "img/b.webp", "img/b.avif"] {
            assert!(dst.join(f).exists(), "缺少 {f}");
        }
        let (w, h, _) = avif::decode_rgba(&std::fs::read(dst.join("img/a.avif")).unwrap()).unwrap();
        assert_eq!((w, h), (24, 16));
        // 看試轉事件而非最終結果：合成圖到不了 40 dB 時會改用無損
        let tried = |path: &str| {
            ev.iter()
                .filter_map(|e| match e {
                    ProgressEvent::TrialStarted {
                        path: p,
                        format: Format::Avif,
                        name,
                        ..
                    } if p == path => Some(name.clone()),
                    _ => None,
                })
                .next()
        };
        assert_eq!(tried("img/a.png").as_deref(), Some("avif_q80_s3_444"));
        assert_eq!(
            tried("img/b.jpg").as_deref(),
            Some("avif_q75_s4_444"),
            "image crate 的 JPG 為 4:4:4"
        );
        // 同一張圖：WebP 的事件都在 AVIF 之前
        let fmts: Vec<_> = ev
            .iter()
            .filter_map(|e| match e {
                ProgressEvent::TrialStarted { path, format, .. } if path == "img/a.png" => {
                    Some(*format)
                }
                _ => None,
            })
            .collect();
        assert_eq!(fmts.first(), Some(&Format::Webp));
        assert_eq!(fmts.last(), Some(&Format::Avif));
        assert!(leftover_tmp(&root).is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn avif_quality_search_reports_steps_and_choice() {
        let root = tmpdir("avif-search");
        write_png(&root.join("a.png"), 48, 32);
        let mut o = opts(&root, None, Mode::InPlace);
        o.output_formats = vec![Format::Avif];
        o.avif_strategy = avif::AvifStrategy::Search {
            min_quality: 50,
            max_quality: 95,
        };
        let ev = collect(&o, &AtomicBool::new(false));
        let steps: Vec<(usize, usize, String)> = ev
            .iter()
            .filter_map(|e| match e {
                ProgressEvent::TrialStarted {
                    index, total, name, ..
                } => Some((*index, *total, name.clone())),
                _ => None,
            })
            .collect();
        assert!(!steps.is_empty() && steps.len() <= 6, "{steps:?}");
        assert!(steps.iter().all(|s| s.1 == 6), "46 級最多 6 次：{steps:?}");
        assert_eq!(steps[0].2, "avif_q73_s3_444", "第一次試中間那級");
        let r = &results(&ev)[0];
        assert_ne!(r.status, Status::Failed, "{r:?}");
        let trial = r.trial.as_deref().unwrap();
        assert!(steps.iter().any(|s| s.2 == trial), "採用的是試過的其中一組");
        assert!(root.join("a.avif").exists());

        // 不合法的範圍：整個工作直接回報錯誤，不寫任何檔
        o.avif_strategy = avif::AvifStrategy::Search {
            min_quality: 90,
            max_quality: 50,
        };
        assert!(preflight(&o).is_err());
        let ev = collect(&o, &AtomicBool::new(false));
        assert!(matches!(
            ev.last(),
            Some(ProgressEvent::JobDone { error: Some(_), .. })
        ));
        assert!(results(&ev).is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn in_place_with_files_outputs_next_to_each_original() {
        let root = tmpdir("files-dup");
        write_png(&root.join("a/logo.png"), 8, 8);
        write_png(&root.join("b/logo.png"), 8, 6);
        let mut o = opts(&root.join("a/logo.png"), None, Mode::InPlace);
        // 圖片來源不支援分格式資料夾：仍輸出到原圖旁
        o.output_layout = Layout::PerFormatFolder;
        o.sources
            .push(root.join("b/logo.png").to_string_lossy().into());
        let res = results(&collect(&o, &AtomicBool::new(false)));
        let mut paths: Vec<_> = res.iter().map(|r| r.path.as_str()).collect();
        paths.sort();
        assert_eq!(paths, ["a/logo.png", "b/logo.png"]);
        assert!(root.join("a/logo.webp").exists() && root.join("b/logo.webp").exists());
        assert!(!root.join("a/a").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn copy_mode_with_files_writes_outputs_to_target_only() {
        let root = tmpdir("files-copy");
        let target = root.join("out");
        write_png(&root.join("src/a/logo.png"), 8, 8);
        write_png(&root.join("src/b/logo.png"), 8, 6);
        let mut o = opts(&root.join("src/a/logo.png"), Some(&target), Mode::Copy);
        o.sources
            .push(root.join("src/b/logo.png").to_string_lossy().into());
        let ev = collect(&o, &AtomicBool::new(false));
        assert!(matches!(
            ev.first(),
            Some(ProgressEvent::JobStarted { copy_total: 0, .. })
        ));
        assert_eq!(results(&ev).len(), 2);
        // 不同資料夾的同名圖保留相對結構，不會互蓋；原圖不複製、來源旁也不產生輸出
        assert!(target.join("a/logo.webp").exists() && target.join("b/logo.webp").exists());
        assert!(!target.join("a/logo.png").exists());
        assert!(!root.join("src/a/logo.webp").exists());

        o.skip_converted = false;
        let pf = preflight(&o).unwrap();
        assert_eq!(pf.copy_count, 0);
        assert_eq!(
            pf.output_root.as_deref(),
            Some(target.to_string_lossy().as_ref())
        );
        assert_eq!(pf.overwrite_count, 2);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn copy_mode_with_files_needs_target() {
        let root = tmpdir("files-copy-err");
        write_png(&root.join("x.png"), 8, 8);
        let o = opts(&root.join("x.png"), None, Mode::Copy);
        assert_eq!(preflight(&o).unwrap_err(), "請選擇目標資料夾");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn in_place_with_files_can_delete_original() {
        let root = tmpdir("files-delete");
        write_png(&root.join("x.png"), 8, 8);
        let mut o = opts(&root.join("x.png"), None, Mode::InPlace);
        o.delete_original = true;
        let pf = preflight(&o).unwrap();
        assert_eq!(pf.delete_count, 1);
        assert_eq!(pf.output_root, None);
        let res = results(&collect(&o, &AtomicBool::new(false)));
        assert!(
            res.iter()
                .all(|r| r.written && r.error.is_none() && r.source_deleted)
        );
        assert!(
            res.iter()
                .all(|r| Path::new(&r.source_path) == root.join("x.png"))
        );
        assert!(root.join("x.webp").exists() && !root.join("x.png").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn per_format_folder_layout() {
        let root = tmpdir("perfmt");
        write_png(&root.join("sub/x.png"), 8, 8);
        let mut o = opts(&root, None, Mode::InPlace);
        o.output_layout = Layout::PerFormatFolder;
        o.output_formats = vec![Format::Webp, Format::Avif];
        collect(&o, &AtomicBool::new(false));
        assert!(root.join("webp/sub/x.webp").exists());
        assert!(root.join("avif/sub/x.avif").exists());
        assert!(!root.join("sub/x.webp").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn delete_original_waits_for_every_format() {
        let root = tmpdir("delete-both");
        write_png(&root.join("x.png"), 20, 20);
        let mut o = opts(&root, None, Mode::InPlace);
        o.delete_original = true;
        o.output_formats = vec![Format::Webp, Format::Avif];
        let res = results(&collect(&o, &AtomicBool::new(false)));
        assert!(res.iter().all(|r| r.written && r.source_deleted), "{res:?}");
        assert!(!root.join("x.png").exists());
        assert!(root.join("x.webp").exists() && root.join("x.avif").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn decode_failure_reports_every_format() {
        let root = tmpdir("fail-both");
        std::fs::write(root.join("broken.png"), b"nope").unwrap();
        let mut o = opts(&root, None, Mode::InPlace);
        o.output_formats = vec![Format::Webp, Format::Avif];
        let res = results(&collect(&o, &AtomicBool::new(false)));
        assert_eq!(res.len(), 2);
        assert!(
            res.iter()
                .all(|r| r.status == Status::Failed && r.error.is_some())
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn no_format_is_rejected() {
        let root = tmpdir("nofmt");
        write_png(&root.join("x.png"), 4, 4);
        let mut o = opts(&root, None, Mode::InPlace);
        o.output_formats.clear();
        let ev = collect(&o, &AtomicBool::new(false));
        assert!(matches!(
            ev.last(),
            Some(ProgressEvent::JobDone { error: Some(_), .. })
        ));
        assert!(!root.join("x.webp").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn target_inside_source_is_rejected() {
        let root = tmpdir("nested");
        write_png(&root.join("x.png"), 4, 4);
        let ev = collect(
            &opts(&root, Some(&root.join("out")), Mode::Copy),
            &AtomicBool::new(false),
        );
        assert!(matches!(
            ev.last(),
            Some(ProgressEvent::JobDone { error: Some(_), .. })
        ));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejected_target_is_not_created() {
        let root = tmpdir("nested-nocreate");
        write_png(&root.join("x.png"), 4, 4);
        let o = opts(&root, Some(&root.join("out")), Mode::Copy);
        assert!(preflight(&o).is_err());
        collect(&o, &AtomicBool::new(false));
        assert!(!root.join("out").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn preflight_counts_without_writing() {
        let root = tmpdir("pre-count");
        let (src, dst) = (root.join("src"), root.join("dst"));
        write_png(&src.join("a.png"), 8, 8);
        write_png(&src.join("sub/b.png"), 8, 8);
        std::fs::write(src.join("logo.svg"), b"<svg/>").unwrap();
        let mut o = opts(&src, Some(&dst), Mode::Copy);
        o.output_formats = vec![Format::Avif, Format::Webp, Format::Webp];
        let p = preflight(&o).unwrap();
        assert_eq!((p.convert_count, p.copy_count, p.output_count), (2, 3, 4));
        assert_eq!(p.formats, vec![Format::Webp, Format::Avif]);
        assert!(!p.target_exists && p.overwrite_count == 0 && p.delete_count == 0);
        assert!(!dst.exists(), "預檢不能建立目標資料夾");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn preflight_lists_files_that_would_be_overwritten() {
        let root = tmpdir("pre-overwrite");
        let (src, dst) = (root.join("src"), root.join("dst"));
        write_png(&src.join("sub/a.png"), 8, 8);
        let mut o = opts(&src, Some(&dst), Mode::Copy);
        collect(&o, &AtomicBool::new(false));
        o.skip_converted = false;
        let p = preflight(&o).unwrap();
        assert!(p.target_exists);
        // 複製過去的原圖與上次的輸出都在
        assert_eq!(p.overwrite_count, 2);
        assert!(
            p.overwrite_samples.contains(&"sub/a.webp".to_string()),
            "{p:?}"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn preflight_warns_when_output_replaces_a_copied_file() {
        // 來源本身就有 webp/a.webp：依格式分資料夾時，a.png 的輸出也是 目標/webp/a.webp
        let root = tmpdir("pre-copy-clash");
        let (src, dst) = (root.join("src"), root.join("dst"));
        write_png(&src.join("a.png"), 8, 8);
        std::fs::create_dir_all(src.join("webp")).unwrap();
        std::fs::write(src.join("webp/a.webp"), b"x").unwrap();
        let mut o = opts(&src, Some(&dst), Mode::Copy);
        o.output_layout = Layout::PerFormatFolder;
        o.skip_converted = false;
        let p = preflight(&o).unwrap();
        assert_eq!(p.overwrite_count, 1, "{p:?}");
        assert_eq!(p.overwrite_samples, ["webp/a.webp"]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn preflight_counts_originals_to_delete() {
        let root = tmpdir("pre-delete");
        write_png(&root.join("a.png"), 8, 8);
        write_png(&root.join("b.png"), 8, 8);
        let mut o = opts(&root, None, Mode::InPlace);
        assert_eq!(preflight(&o).unwrap().delete_count, 0);
        o.delete_original = true;
        let p = preflight(&o).unwrap();
        assert_eq!(p.delete_count, 2);
        assert_eq!(p.copy_count, 0);
        assert!(root.join("a.png").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    fn started(ev: &[ProgressEvent]) -> (usize, usize) {
        match ev.first() {
            Some(ProgressEvent::JobStarted { total, skipped, .. }) => (*total, *skipped),
            other => panic!("第一個事件不是 JobStarted：{other:?}"),
        }
    }

    #[test]
    fn second_run_skips_converted_images() {
        let root = tmpdir("skip-again");
        write_png(&root.join("a.png"), 8, 8);
        write_png(&root.join("sub/b.png"), 8, 8);
        let o = opts(&root, None, Mode::InPlace);
        assert_eq!(started(&collect(&o, &AtomicBool::new(false))), (2, 0));

        write_png(&root.join("c.png"), 8, 8);
        let ev = collect(&o, &AtomicBool::new(false));
        assert_eq!(started(&ev), (1, 2), "只轉新加入的 c.png");
        let res = results(&ev);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].path, "c.png");
        let p = preflight(&o).unwrap_err();
        assert!(p.contains("3 張圖片都已轉過"), "{p}");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn skip_only_formats_already_converted() {
        // a.webp 已在，選 WebP + AVIF 時只補 AVIF
        let root = tmpdir("skip-partial");
        write_png(&root.join("a.png"), 8, 8);
        std::fs::write(root.join("a.webp"), b"old").unwrap();
        let mut o = opts(&root, None, Mode::InPlace);
        o.output_formats = vec![Format::Webp, Format::Avif];
        let p = preflight(&o).unwrap();
        assert_eq!(
            (p.convert_count, p.skipped_count, p.output_count),
            (1, 0, 1)
        );
        assert_eq!(p.overwrite_count, 0);
        let res = results(&collect(&o, &AtomicBool::new(false)));
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].format, Format::Avif);
        assert_eq!(
            std::fs::read(root.join("a.webp")).unwrap(),
            b"old",
            "不覆寫既有輸出"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn copy_mode_skips_images_with_output_in_source_or_target() {
        let root = tmpdir("skip-copy");
        let (src, dst) = (root.join("src"), root.join("dst"));
        write_png(&src.join("a.png"), 8, 8); // 來源旁已有 a.webp，複製後也在目標
        std::fs::write(src.join("a.webp"), b"old").unwrap();
        write_png(&src.join("b.png"), 8, 8); // 目標已有上次的輸出
        std::fs::create_dir_all(&dst).unwrap();
        std::fs::write(dst.join("b.webp"), b"prev").unwrap();
        write_png(&src.join("c.png"), 8, 8);
        let o = opts(&src, Some(&dst), Mode::Copy);
        let ev = collect(&o, &AtomicBool::new(false));
        assert_eq!(started(&ev), (1, 2));
        assert_eq!(results(&ev)[0].path, "c.png");
        assert_eq!(std::fs::read(dst.join("a.webp")).unwrap(), b"old");
        assert_eq!(std::fs::read(dst.join("b.webp")).unwrap(), b"prev");
        assert!(dst.join("a.png").exists() && dst.join("c.webp").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn skip_can_be_turned_off() {
        let root = tmpdir("skip-off");
        write_png(&root.join("a.png"), 8, 8);
        std::fs::write(root.join("a.webp"), b"old").unwrap();
        let mut o = opts(&root, None, Mode::InPlace);
        o.skip_converted = false;
        let p = preflight(&o).unwrap();
        assert_eq!(
            (p.convert_count, p.skipped_count, p.overwrite_count),
            (1, 0, 1)
        );
        let ev = collect(&o, &AtomicBool::new(false));
        assert_eq!(started(&ev), (1, 0));
        assert_ne!(std::fs::read(root.join("a.webp")).unwrap(), b"old");
        std::fs::remove_dir_all(root).unwrap();
    }
}
