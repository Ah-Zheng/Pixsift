//! 轉檔工作：複製、並行試轉、取消、原子寫入、進度事件。不依賴 Tauri，方便測試。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::encoders::{avif, webp};
use crate::metrics::{Psnr, psnr_rgba};
use crate::scanner::{self, Action, Entry, ScanResult, SourceKind};
use crate::select::{Candidate, Selection, select};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    Copy,
    InPlace,
    Files,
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
    /// 要輸出的格式，至少一種；同一張圖依 WebP、AVIF 的順序處理，原圖只解碼一次。
    #[serde(default = "default_formats")]
    pub output_formats: Vec<Format>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Ok,
    Larger,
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
    pub error: Option<String>,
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
    let mut formats = opts.output_formats.clone();
    formats.sort();
    formats.dedup();
    if formats.is_empty() {
        return Err("請至少選擇一種輸出格式".into());
    }
    let sources: Vec<PathBuf> = opts.sources.iter().map(PathBuf::from).collect();
    let scan = scanner::scan(&sources)?;
    let out_root = plan_output_root(opts, &scan)?;

    let converts: Vec<&Entry> = scan
        .entries
        .iter()
        .filter(|e| e.action == Action::Convert)
        .collect();
    let copies: Vec<&Entry> = if opts.mode == Mode::Copy {
        scan.entries.iter().collect()
    } else {
        Vec::new()
    };
    let concurrency = opts.concurrency.clamp(1, 64);
    // 工作池已經同時處理多張圖，每張 AVIF 分到的執行緒要壓低，否則總數會變成 N × 核心數
    let cpus = std::thread::available_parallelism().map_or(4, |n| n.get());
    let ctx = Ctx {
        opts,
        formats: &formats,
        avif_threads: (cpus / concurrency).max(1),
        cancel,
        emit,
    };
    emit(ProgressEvent::JobStarted {
        total: converts.len(),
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
        converts.par_iter().for_each(|e| {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            emit(ProgressEvent::FileStarted {
                path: e.rel_path.clone(),
            });
            let results = convert_one(&ctx, &scan, out_root.as_deref(), e);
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

/// 輸出根目錄：複製模式為目標、原地模式為來源、單一檔案模式為 None（各自輸出到原圖旁）。
fn plan_output_root(opts: &JobOptions, scan: &ScanResult) -> Result<Option<PathBuf>, String> {
    match (opts.mode, scan.kind) {
        (Mode::Files, SourceKind::Files) => Ok(None),
        (Mode::Files, SourceKind::Folder) => Err("單一檔案模式請拖入圖片，而不是資料夾".into()),
        (_, SourceKind::Files) => Err("拖入的是圖片，請使用單一檔案模式".into()),
        (Mode::InPlace, SourceKind::Folder) => Ok(scan.root.as_ref().map(PathBuf::from)),
        (Mode::Copy, SourceKind::Folder) => {
            let src = PathBuf::from(scan.root.as_deref().unwrap_or_default());
            let target = opts
                .target
                .as_deref()
                .filter(|t| !t.trim().is_empty())
                .ok_or("請選擇目標資料夾")?;
            let target = PathBuf::from(target);
            std::fs::create_dir_all(&target).map_err(|e| format!("無法建立目標資料夾：{e}"))?;
            let (s, t) = (canon(&src), canon(&target));
            if s == t {
                return Err("目標與來源相同，請改用原地處理".into());
            }
            if t.starts_with(&s) {
                return Err("目標資料夾不能放在來源資料夾裡面".into());
            }
            Ok(Some(target))
        }
    }
}

fn canon(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}

fn output_path(
    opts: &JobOptions,
    scan: &ScanResult,
    root: Option<&Path>,
    e: &Entry,
    format: Format,
) -> PathBuf {
    let rel = format!(
        "{}.{}",
        e.output_base.as_deref().unwrap_or_default(),
        format.ext()
    );
    match (scan.kind, root) {
        (SourceKind::Folder, Some(root)) => {
            let base = if opts.output_layout == Layout::PerFormatFolder {
                root.join(format.ext())
            } else {
                root.to_path_buf()
            };
            base.join(rel)
        }
        _ => e.abs_path.with_file_name(rel),
    }
}

/// 單次工作內不變的參數，傳給每張圖的處理函式。
struct Ctx<'a> {
    opts: &'a JobOptions,
    formats: &'a [Format],
    avif_threads: usize,
    cancel: &'a AtomicBool,
    emit: &'a (dyn Fn(ProgressEvent) + Sync),
}

impl Ctx<'_> {
    fn canceled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

/// 處理一張圖的所有格式。取消時只回傳已完成的格式（可能為空，空的不算進報告）。
fn convert_one(ctx: &Ctx, scan: &ScanResult, root: Option<&Path>, e: &Entry) -> Vec<FileResult> {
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
        error: None,
    };
    let src = match source::load(&e.abs_path) {
        Ok(s) => s,
        Err(err) => {
            return ctx
                .formats
                .iter()
                .map(|&f| FileResult {
                    error: Some(err.clone()),
                    ..blank(f)
                })
                .collect();
        }
    };

    let mut results = Vec::new();
    for &format in ctx.formats {
        let Some(selection) = select_format(ctx, e, &src, format) else {
            return results; // 取消
        };
        let dest = output_path(ctx.opts, scan, root, e, format);
        results.push(finish_format(ctx, blank(format), selection, &dest));
    }

    if ctx.opts.mode == Mode::InPlace
        && ctx.opts.delete_original
        // 每種格式都真的寫出，才刪原圖（「比原圖大時保留原圖」的格式還要靠它）
        && results.iter().all(|r| r.written)
        && results
            .iter()
            .filter_map(|r| r.output_path.as_deref())
            .all(|p| canon(Path::new(p)) != canon(&e.abs_path))
        && let Err(err) = std::fs::remove_file(&e.abs_path)
    {
        for r in &mut results {
            r.error = Some(format!("已輸出，但刪除原圖失敗：{err}"));
        }
    }
    results
}

/// 跑某格式的試轉並挑選；取消時回傳 None。
fn select_format(ctx: &Ctx, e: &Entry, src: &SourceImage, format: Format) -> Option<Selection> {
    let is_png = e.ext == "png";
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
        Format::Webp => {
            let trials = webp::script_trials(is_png);
            let total = trials.len();
            select(e.size, trials.into_iter().enumerate(), |(i, t)| {
                if ctx.canceled() {
                    return None;
                }
                started(i + 1, total, &t.name);
                Some(webp::encode(src, t.params).and_then(|data| {
                    let (_, _, px) = webp::decode_rgba(&data)?;
                    Ok(Candidate::new(t.name, data, psnr_rgba(&src.rgba, &px)?))
                }))
            })
        }
        Format::Avif => {
            let params = avif::script_params(is_png);
            let jpeg = if is_png {
                None
            } else {
                std::fs::read(&e.abs_path).ok()
            };
            let yuv = avif::resolve_yuv(params.yuv, src, jpeg.as_deref());
            let name = params.name(yuv);
            select(e.size, [name], |name| {
                if ctx.canceled() {
                    return None;
                }
                started(1, 1, &name);
                Some(
                    avif::encode(src, params, yuv, ctx.avif_threads).and_then(|data| {
                        let (_, _, px) = avif::decode_rgba(&data)?;
                        Ok(Candidate::new(name, data, psnr_rgba(&src.rgba, &px)?))
                    }),
                )
            })
        }
    };
    (!matches!(selection, Selection::Canceled)).then_some(selection)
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
    };
    result.status = status;
    result.out_bytes = Some(cand.data.len() as u64);
    result.psnr = Some(cand.psnr);
    result.tier = Some(cand.tier);
    result.trial = Some(cand.trial.clone());

    if status == Status::Larger && ctx.opts.when_larger == WhenLarger::KeepOriginal {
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
            output_formats: vec![Format::Webp],
        }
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
        let a = res
            .iter()
            .find(|r| r.path == "img/a.png" && r.format == Format::Avif)
            .unwrap();
        assert_eq!(a.trial.as_deref(), Some("avif_q80_s3_444"));
        let b = res
            .iter()
            .find(|r| r.path == "img/b.jpg" && r.format == Format::Avif)
            .unwrap();
        assert_eq!(
            b.trial.as_deref(),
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
        assert!(res.iter().all(|r| r.written), "{res:?}");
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
}
