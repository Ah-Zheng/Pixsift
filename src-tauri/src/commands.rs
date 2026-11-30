//! Tauri commands：前端只透過這裡呼叫後端。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use tauri::State;
use tauri::ipc::{Channel, Response};

use crate::job::{self, JobOptions, Preflight, ProgressEvent};
use crate::preview;
use crate::scanner::{self, ScanResult};

#[derive(Default)]
pub struct Jobs {
    next: AtomicU64,
    running: Mutex<HashMap<u64, Arc<AtomicBool>>>,
}

#[tauri::command]
pub fn cpu_count() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
}

/// 掃描一個資料夾，或多張圖片。
#[tauri::command]
pub async fn scan_sources(paths: Vec<String>) -> Result<ScanResult, String> {
    let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    tauri::async_runtime::spawn_blocking(move || scanner::scan(&paths))
        .await
        .map_err(|e| e.to_string())?
}

/// 開始前的預檢：算出會轉幾張、寫出幾個檔、哪些既有檔案會被覆寫，不寫入任何東西。
#[tauri::command]
pub async fn preflight(options: JobOptions) -> Result<Preflight, String> {
    tauri::async_runtime::spawn_blocking(move || job::preflight(&options))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn start_job(
    options: JobOptions,
    on_event: Channel<ProgressEvent>,
    jobs: State<'_, Arc<Jobs>>,
) -> u64 {
    let jobs = Arc::clone(&jobs);
    let id = jobs.next.fetch_add(1, Ordering::Relaxed) + 1;
    let cancel = Arc::new(AtomicBool::new(false));
    jobs.running.lock().unwrap().insert(id, Arc::clone(&cancel));
    std::thread::spawn(move || {
        job::run(&options, &cancel, &|ev| {
            let _ = on_event.send(ev);
        });
        jobs.running.lock().unwrap().remove(&id);
    });
    id
}

#[tauri::command]
pub fn cancel_job(id: u64, jobs: State<'_, Arc<Jobs>>) {
    if let Some(flag) = jobs.running.lock().unwrap().get(&id) {
        flag.store(true, Ordering::Relaxed);
    }
}

/// 寫出報告 CSV。路徑來自前端的儲存對話框，只接受 .csv。
#[tauri::command]
pub fn save_csv(path: String, content: String) -> Result<(), String> {
    let path = PathBuf::from(path);
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("csv"))
    {
        return Err("只能儲存為 .csv".into());
    }
    // 加 BOM，讓 Excel 正確辨識 UTF-8 中文
    let mut bytes = "\u{feff}".as_bytes().to_vec();
    bytes.extend_from_slice(content.as_bytes());
    std::fs::write(&path, bytes).map_err(|e| format!("儲存失敗：{e}"))
}

/// 報告比對用的預覽圖（PNG 位元組，不經 JSON）。原圖與 WebP、AVIF 輸出都轉成 PNG，
/// 舊版 macOS 的 WebView 不支援 WebP／AVIF 也能看。
#[tauri::command]
pub async fn preview_image(path: String) -> Result<Response, String> {
    tauri::async_runtime::spawn_blocking(move || preview::render(&PathBuf::from(path)))
        .await
        .map_err(|e| e.to_string())?
        .map(Response::new)
}
