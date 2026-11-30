pub mod commands;
pub mod encoders;
pub mod job;
pub mod metrics;
pub mod preview;
pub mod scanner;
pub mod select;
pub mod source;

use std::sync::Arc;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(Arc::new(commands::Jobs::default()))
        .invoke_handler(tauri::generate_handler![
            commands::cpu_count,
            commands::scan_sources,
            commands::preflight,
            commands::start_job,
            commands::cancel_job,
            commands::save_csv,
            commands::preview_image,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
