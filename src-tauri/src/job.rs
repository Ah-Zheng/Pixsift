//! 轉檔工作：複製、並行試轉、取消、原子寫入、進度事件。不依賴 Tauri，方便測試。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::encoders::webp::{decode_rgba, encode, script_trials};
use crate::metrics::{Psnr, psnr_rgba};
use crate::scanner::{self, Action, Entry, ScanResult, SourceKind};
use crate::select::{Candidate, Selection, select};
use crate::source;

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
    pub format: &'static str,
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
    TrialStarted {
        path: String,
        index: usize,
        total: usize,
        name: String,
    },
    FileDone {
        result: FileResult,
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
            let dest = output_path(opts, &scan, out_root.as_deref(), e);
            if let Some(result) = convert_one(opts, e, &dest, cancel, emit) {
                emit(ProgressEvent::FileDone { result });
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

fn output_path(opts: &JobOptions, scan: &ScanResult, root: Option<&Path>, e: &Entry) -> PathBuf {
    let rel = e.output_rel.as_deref().unwrap_or_default();
    match (scan.kind, root) {
        (SourceKind::Folder, Some(root)) => {
            let base = if opts.output_layout == Layout::PerFormatFolder {
                root.join("webp")
            } else {
                root.to_path_buf()
            };
            base.join(rel)
        }
        _ => e.abs_path.with_file_name(rel),
    }
}

/// 處理一張圖；取消時回傳 None（不算進報告）。
fn convert_one(
    opts: &JobOptions,
    e: &Entry,
    dest: &Path,
    cancel: &AtomicBool,
    emit: &(dyn Fn(ProgressEvent) + Sync),
) -> Option<FileResult> {
    let mut result = FileResult {
        path: e.rel_path.clone(),
        format: "webp",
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
            result.error = Some(err);
            return Some(result);
        }
    };
    let trials = script_trials(e.ext == "png");
    let total = trials.len();
    let selection = select(e.size, trials.into_iter().enumerate(), |(i, t)| {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        emit(ProgressEvent::TrialStarted {
            path: e.rel_path.clone(),
            index: i + 1,
            total,
            name: t.name.clone(),
        });
        Some(encode(&src, t.params).and_then(|data| {
            let (_, _, px) = decode_rgba(&data)?;
            Ok(Candidate::new(t.name, data, psnr_rgba(&src.rgba, &px)?))
        }))
    });

    let (cand, status) = match selection {
        Selection::Canceled => return None,
        Selection::Failed(err) => {
            result.error = Some(err);
            return Some(result);
        }
        Selection::Smaller(c) => (c, Status::Ok),
        Selection::Larger(c) => (c, Status::Larger),
    };
    result.status = status;
    result.out_bytes = Some(cand.data.len() as u64);
    result.psnr = Some(cand.psnr);
    result.tier = Some(cand.tier);
    result.trial = Some(cand.trial.clone());

    if status == Status::Larger && opts.when_larger == WhenLarger::KeepOriginal {
        return Some(result);
    }
    if let Err(err) = write_atomic(dest, &cand.data) {
        result.status = Status::Failed;
        result.error = Some(err);
        return Some(result);
    }
    result.written = true;
    result.output_path = Some(dest.to_string_lossy().into_owned());

    if opts.mode == Mode::InPlace
        && opts.delete_original
        && canon(dest) != canon(&e.abs_path)
        && let Err(err) = std::fs::remove_file(&e.abs_path)
    {
        result.error = Some(format!("已輸出，但刪除原圖失敗：{err}"));
    }
    Some(result)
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
                if let ProgressEvent::FileDone { result } = e {
                    Some(result.clone())
                } else {
                    None
                }
            })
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
        let (w, _, _) = decode_rgba(&std::fs::read(dst.join("a/logo.webp")).unwrap()).unwrap();
        let (w2, _, _) = decode_rgba(&std::fs::read(dst.join("b/logo.webp")).unwrap()).unwrap();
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
