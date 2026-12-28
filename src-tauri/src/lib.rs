//! Image Smithy: offline batch image converter, compressor, resizer and
//! metadata stripper. Tauri v2 backend with a pure-Rust imaging engine.

mod clipboard;
mod commands;
mod config;
mod desktop;
mod error;
pub mod imaging;
mod ocr;
mod paths;
mod report;
#[allow(dead_code)]
mod suite;
mod update;
mod watch;

use std::path::Path;

use tauri::Manager;

use imaging::SUPPORTED_EXTENSIONS;

/// Smallest window, as in tauri.conf.json.
const MIN_SIZE: (f64, f64) = (960.0, 600.0);

pub fn run() {
    tauri::Builder::default()
        // First, so a second copy hands over its files and ends before it does anything else.
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            desktop::to_front(app);
            desktop::open_files(app, suite::files_from_args(args.iter().skip(1), Path::new(&cwd), SUPPORTED_EXTENSIONS));
        }))
        .plugin(tauri_plugin_window_state::Builder::new().with_state_flags(desktop::remembered()).build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri::plugin::Builder::<tauri::Wry>::new("language").js_init_script(suite::language_script(commands::suite_dir())).build())
        .plugin(tauri_plugin_opener::init())
        .manage(commands::AppState::default())
        .manage(desktop::Opened::default())
        .manage(watch::Watch::default())
        .setup(|app| {
            std::thread::spawn(|| clipboard::remove_stale(&paths::pasted_root()));
            if let Some(dir) = commands::suite_dir().filter(|_| !cfg!(debug_assertions)) {
                let _ = suite::register(&dir, commands::APP_ID, "Image Smithy", env!("CARGO_PKG_VERSION"), SUPPORTED_EXTENSIONS); // so that Smithy Hub finds it
            }
            let cwd = std::env::current_dir().unwrap_or_default();
            desktop::open_files(app.handle(), suite::files_from_args(std::env::args_os().skip(1), &cwd, SUPPORTED_EXTENSIONS));
            if let Some(window) = app.get_webview_window("main") {
                desktop::show_window(&window, MIN_SIZE);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::newer_version,
            commands::open_download_page,
            commands::expand_paths,
            commands::paste_images,
            commands::copy_text,
            commands::probe_files,
            commands::preview_source,
            commands::preview_encode,
            commands::find_duplicates,
            commands::cancel_duplicates,
            commands::start_batch,
            commands::cancel_batch,
            commands::get_config,
            commands::put_config,
            commands::open_folder,
            commands::send_targets,
            commands::send_to,
            commands::default_out_dir_name,
            commands::sleep_now,
            commands::error_report,
            desktop::take_opened,
            watch::watch_folder,
        ])
        .build(tauri::generate_context!())
        .expect("error while running img-forge")
        .run(|app, event| match event {
            tauri::RunEvent::Exit => app.state::<commands::AppState>().discard_pasted(),
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Opened { urls } => {
                let files = urls.iter().filter_map(|u| u.to_file_path().ok()).collect::<Vec<_>>();
                desktop::open_files(app, suite::files_from_args(files, Path::new("/"), SUPPORTED_EXTENSIONS));
            }
            _ => {}
        });
}
