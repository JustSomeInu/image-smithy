//! Tauri IPC commands. Errors reach the frontend as `{ message, code? }`.
//!
//! Heavy work never runs on the async runtime: decoding and encoding happen in
//! `spawn_blocking` on the app's own rayon pool.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use rayon::prelude::*;
use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;

use crate::clipboard::{self, Clip, PastedDir};
use crate::config;
use crate::error::{ApiError, ApiResult};
use crate::imaging::duplicates::{self, Sensitivity};
use crate::imaging::edit::Edit;
use crate::imaging::pipeline::{self, BatchItem, BatchRequest, BatchSummary, PreviewResult};
use crate::imaging::probe::{self, Source};
use crate::imaging::watermark;
use crate::imaging::EncodeSettings;
use crate::ocr;
use crate::paths;
use crate::suite;
use crate::watch::Watch;

pub const PROBE_EVENT: &str = "probe://result";
pub const TEXT_EVENT: &str = "text://progress";
pub const DUPLICATES_EVENT: &str = "duplicates://progress";

struct PreviewCache {
    path: PathBuf,
    source: Arc<Source>,
    before: Arc<String>,
}

pub struct AppState {
    pool: Arc<rayon::ThreadPool>,
    abort: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
    preview: Arc<Mutex<Option<PreviewCache>>>,
    preview_seq: Arc<AtomicU64>,
    /// Working copies of pasted pictures; created by the first paste.
    pasted: Arc<Mutex<Option<PastedDir>>>,
    /// Hands out copied text.
    copied: Arc<Mutex<Option<arboard::Clipboard>>>,
    duplicates: Arc<duplicates::Cache>,
    /// The scan that may go on; any other one stops.
    duplicates_seq: Arc<AtomicU64>,
    /// Files converted since the start, the only ones that are sent to other apps.
    made: Mutex<HashSet<PathBuf>>,
}

impl AppState {
    /// Delete the working copies of pasted pictures, when the app closes.
    pub fn discard_pasted(&self) {
        self.pasted.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
}

impl Default for AppState {
    fn default() -> Self {
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|i| format!("img-forge-worker-{i}"))
            .build()
            .expect("failed to build the worker pool");
        Self {
            pool: Arc::new(pool),
            abort: Arc::new(AtomicBool::new(false)),
            running: Arc::new(AtomicBool::new(false)),
            preview: Arc::new(Mutex::new(None)),
            preview_seq: Arc::new(AtomicU64::new(0)),
            pasted: Arc::new(Mutex::new(None)),
            copied: Default::default(),
            duplicates: Default::default(),
            duplicates_seq: Arc::new(AtomicU64::new(0)),
            made: Default::default(),
        }
    }
}

fn join_error(e: tokio::task::JoinError) -> ApiError {
    ApiError::new(format!("worker failed: {e}"))
}

// ---------------------------------------------------------------- ingestion

/// Expand dropped/picked files and folders into supported image paths.
#[tauri::command]
pub async fn expand_paths(paths: Vec<String>) -> ApiResult<Vec<String>> {
    tokio::task::spawn_blocking(move || probe::expand_paths(&paths)).await.map_err(join_error)
}

#[derive(Serialize)]
pub struct Pasted {
    paths: Vec<String>,
    /// Set for a pasted picture, whose file is only a working copy: where its
    /// output goes when no output folder is chosen.
    out_dir: Option<String>,
}

/// Supported images on the clipboard: copied files and folders, or a picture,
/// saved as a working copy named after `stamp` (the local time). Fails with
/// code `empty` when there is none.
#[tauri::command]
pub async fn paste_images(state: State<'_, AppState>, stamp: String) -> ApiResult<Pasted> {
    let pasted = state.pasted.clone();
    tokio::task::spawn_blocking(move || match clipboard::read()? {
        Clip::Files(files) => {
            let files: Vec<String> = files.iter().map(|p| p.to_string_lossy().into_owned()).collect();
            let paths = probe::expand_paths(&files);
            if paths.is_empty() {
                return Err(ApiError::with_code("The copied files are not images this app can read.", "empty"));
            }
            Ok(Pasted { paths, out_dir: None })
        }
        Clip::Picture(image) => {
            let mut dir = pasted.lock().unwrap_or_else(|e| e.into_inner());
            if dir.is_none() {
                *dir = Some(PastedDir::create(&paths::pasted_root()).map_err(|e| format!("cannot save the pasted picture: {e}"))?);
            }
            let path = dir.as_ref().expect("created above").save(&image, &stamp)?;
            Ok(Pasted {
                paths: vec![path.to_string_lossy().into_owned()],
                out_dir: Some(paths::pasted_out_dir().to_string_lossy().into_owned()),
            })
        }
    })
    .await
    .map_err(join_error)?
}

#[derive(Serialize)]
struct ProbeResult {
    id: String,
    #[serde(flatten)]
    info: probe::ProbeInfo,
}

/// Probe files in parallel, streaming `probe://result` batches (max every
/// 80 ms) so thousands of rows fill in progressively. Resolves when all are done.
#[tauri::command]
pub async fn probe_files(app: AppHandle, state: State<'_, AppState>, items: Vec<BatchItem>) -> ApiResult<usize> {
    let pool = state.pool.clone();
    let count = items.len();
    tokio::task::spawn_blocking(move || {
        let (tx, rx) = mpsc::channel::<ProbeResult>();
        let emitter = std::thread::spawn(move || {
            let mut pending = Vec::new();
            let mut last = Instant::now();
            loop {
                match rx.recv_timeout(Duration::from_millis(80)) {
                    Ok(r) => pending.push(r),
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
                if !pending.is_empty() && last.elapsed() >= Duration::from_millis(80) {
                    let _ = app.emit(PROBE_EVENT, json!({ "results": std::mem::take(&mut pending) }));
                    last = Instant::now();
                }
            }
            if !pending.is_empty() {
                let _ = app.emit(PROBE_EVENT, json!({ "results": pending }));
            }
        });
        pool.install(|| {
            items.par_iter().for_each_with(tx, |tx, item| {
                let _ = tx.send(ProbeResult { id: item.id.clone(), info: probe::probe(&item.path) });
            })
        });
        let _ = emitter.join();
    })
    .await
    .map_err(join_error)?;
    Ok(count)
}

// ------------------------------------------------------------------ preview

fn cached_source(cache: &Mutex<Option<PreviewCache>>, path: &Path) -> ApiResult<(Arc<Source>, Arc<String>)> {
    if let Some(c) = cache.lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|c| c.path == path) {
        return Ok((c.source.clone(), c.before.clone()));
    }
    let source = Arc::new(probe::load(path)?);
    let before = Arc::new(pipeline::preview_before(&source));
    *cache.lock().unwrap_or_else(|e| e.into_inner()) =
        Some(PreviewCache { path: path.to_path_buf(), source: source.clone(), before: before.clone() });
    Ok((source, before))
}

#[derive(Serialize)]
pub struct PreviewSource {
    before: String,
    width: u32,
    height: u32,
    bytes: u64,
}

/// Decode (and cache) the selected image for the split viewer's left side.
#[tauri::command]
pub async fn preview_source(state: State<'_, AppState>, path: String) -> ApiResult<PreviewSource> {
    let cache = state.preview.clone();
    tokio::task::spawn_blocking(move || {
        let (src, before) = cached_source(&cache, Path::new(&path))?;
        use image::GenericImageView;
        let (width, height) = src.image.dimensions();
        Ok(PreviewSource { before: (*before).clone(), width, height, bytes: src.bytes.len() as u64 })
    })
    .await
    .map_err(join_error)?
}

/// Encode one image in memory with `edit` and `settings` (and the watermark's
/// text, drawn as a PNG data URL) and return the encoded data,
/// its exact byte count and the encode time. Requests superseded by a newer
/// `seq` before encoding starts fail fast with code `stale`.
#[tauri::command]
pub async fn preview_encode(
    state: State<'_, AppState>,
    path: String,
    edit: Option<Edit>,
    settings: EncodeSettings,
    watermark_text: Option<String>,
    seq: Option<u64>,
) -> ApiResult<PreviewResult> {
    let seq = seq.unwrap_or(0);
    state.preview_seq.fetch_max(seq, Ordering::SeqCst);
    let (cache, latest, pool) = (state.preview.clone(), state.preview_seq.clone(), state.pool.clone());
    tokio::task::spawn_blocking(move || {
        let (src, _) = cached_source(&cache, Path::new(&path))?;
        if latest.load(Ordering::SeqCst) > seq {
            return Err(ApiError::with_code("superseded by a newer preview", "stale"));
        }
        let superseded = || latest.load(Ordering::SeqCst) > seq;
        let settings = settings.clamped();
        let mark = watermark::load(&settings.watermark, watermark_text.as_deref())?;
        pool.install(|| pipeline::preview_encode(&src, &edit.unwrap_or_default(), &settings, mark.as_ref(), &superseded)).map_err(|e| {
            if superseded() { ApiError::with_code("superseded by a newer preview", "stale") } else { ApiError::from(e) }
        })
    })
    .await
    .map_err(join_error)?
}

// --------------------------------------------------------------------- text

/// Copy the text in an image, with `edit` applied, and return the number of lines (0: there is
/// none, and the clipboard is left alone). What reads it is downloaded the first time: without
/// `download` this fails with code `download`, with it `text://progress` tells the percentage.
#[tauri::command]
pub async fn copy_text(app: AppHandle, state: State<'_, AppState>, path: String, edit: Option<Edit>, download: bool) -> ApiResult<usize> {
    let (cache, copied) = (state.preview.clone(), state.copied.clone());
    tokio::task::spawn_blocking(move || {
        let failed = |e: std::io::Error| ApiError::new(e.to_string());
        if !ocr::ready() {
            if !download {
                return Err(ApiError::with_code("The text recognition is not downloaded yet", "download"));
            }
            let mut shown = None;
            ocr::download(|done, all| {
                let percent = done * 100 / all.max(1);
                if shown.replace(percent) != Some(percent) {
                    let _ = app.emit(TEXT_EVENT, percent);
                }
            })
            .map_err(failed)?;
        }
        let (src, _) = cached_source(&cache, Path::new(&path))?;
        let text = ocr::read(&edit.unwrap_or_default().apply(&src.image)).map_err(failed)?;
        let lines = text.lines().count();
        if lines > 0 {
            clipboard::write_text(&mut copied.lock().unwrap_or_else(|e| e.into_inner()), text)?;
        }
        Ok(lines)
    })
    .await
    .map_err(join_error)?
}

// --------------------------------------------------------------- duplicates

/// Group the images that are copies of one another. Reads files, changes
/// nothing. Progress arrives as `duplicates://progress` (max every 80 ms).
/// Fails with code `cancelled` when another scan starts or this one is stopped.
#[tauri::command]
pub async fn find_duplicates(
    app: AppHandle,
    state: State<'_, AppState>,
    items: Vec<BatchItem>,
    sensitivity: Sensitivity,
    seq: u64,
) -> ApiResult<duplicates::Report> {
    let (cache, current, pool) = (state.duplicates.clone(), state.duplicates_seq.clone(), state.pool.clone());
    current.store(seq, Ordering::SeqCst);
    tokio::task::spawn_blocking(move || {
        let total = items.len();
        let last = Mutex::new(Instant::now());
        let progress = |done: usize| {
            let Ok(mut last) = last.try_lock() else { return };
            if last.elapsed() >= Duration::from_millis(80) {
                *last = Instant::now();
                let _ = app.emit(DUPLICATES_EVENT, json!({ "seq": seq, "done": done, "total": total }));
            }
        };
        let cancelled = || current.load(Ordering::SeqCst) != seq;
        pool.install(|| duplicates::scan(&items, sensitivity, &cache, &progress, &cancelled))
            .ok_or_else(|| ApiError::with_code("the search was cancelled", "cancelled"))
    })
    .await
    .map_err(join_error)?
}

/// Stop search `seq` if it is still running. With `forget`, also free what was
/// kept in memory for searching again at another sensitivity.
#[tauri::command]
pub fn cancel_duplicates(state: State<'_, AppState>, seq: u64, forget: bool) {
    let _ = state.duplicates_seq.compare_exchange(seq, 0, Ordering::SeqCst, Ordering::SeqCst);
    if forget {
        state.duplicates.clear();
    }
}

// -------------------------------------------------------------------- batch

/// Run a batch. Progress arrives as `batch://progress`, completion as
/// `batch://done`; the summary is also the command's result.
#[tauri::command]
pub async fn start_batch(app: AppHandle, state: State<'_, AppState>, request: BatchRequest) -> ApiResult<BatchSummary> {
    if request.items.is_empty() {
        return Err(ApiError::new("the queue is empty"));
    }
    if state.running.swap(true, Ordering::SeqCst) {
        return Err(ApiError::with_code("a batch is already running", "busy"));
    }
    state.abort.store(false, Ordering::SeqCst);
    let (abort, running, pool) = (state.abort.clone(), state.running.clone(), state.pool.clone());
    let emit: pipeline::Emit = Arc::new(move |event: &str, payload: Value| {
        if event == pipeline::PROGRESS_EVENT {
            note_outputs(&app.state::<Watch>(), &app.state::<AppState>().made, &payload);
        }
        let _ = app.emit(event, payload);
    });
    let result = tokio::task::spawn_blocking(move || pipeline::run_batch(request, abort, &pool, emit)).await;
    running.store(false, Ordering::SeqCst);
    Ok(result.map_err(join_error)??)
}

/// Files written into a watched folder are not new pictures, and can be sent on.
fn note_outputs(watch: &Watch, made: &Mutex<HashSet<PathBuf>>, progress: &Value) {
    for update in progress["updates"].as_array().into_iter().flatten() {
        if let (Some(path), Some(size)) = (update["out_path"].as_str(), update["out_bytes"].as_u64()) {
            watch.wrote(Path::new(path), size);
            made.lock().unwrap_or_else(|e| e.into_inner()).insert(path.into());
        }
    }
}

/// Ask the running batch to stop: items not yet started are cancelled and
/// in-flight encodes are discarded before anything is written.
#[tauri::command]
pub fn cancel_batch(state: State<'_, AppState>) -> bool {
    state.abort.store(true, Ordering::SeqCst);
    state.running.load(Ordering::SeqCst)
}

// ------------------------------------------------------------- config & misc

#[tauri::command]
pub fn get_config() -> Value {
    config::load_config()
}

#[tauri::command]
pub fn put_config(config: Value) -> ApiResult<()> {
    config::save_config(&config)
}

/// Open a folder in the system file manager, creating it first if needed.
#[tauri::command]
pub fn open_folder(app: AppHandle, path: String) -> ApiResult<()> {
    let dir = PathBuf::from(&path);
    if !dir.is_dir() {
        std::fs::create_dir_all(&dir).map_err(|e| ApiError::new(format!("cannot create {path}: {e}")))?;
    }
    app.opener()
        .open_path(dir.to_string_lossy(), None::<&str>)
        .map_err(|e| ApiError::new(format!("cannot open {path}: {e}")))
}

/// The folder name used next to sources when no output directory is chosen.
#[tauri::command]
pub fn default_out_dir_name() -> &'static str {
    pipeline::DEFAULT_OUT_DIR
}

/// Put the computer to sleep. The countdown before it is the frontend's.
#[tauri::command]
pub async fn sleep_now() -> ApiResult<()> {
    let slept = tokio::task::spawn_blocking(crate::suite::sleep_now).await.map_err(join_error)?;
    slept.map_err(|e| ApiError::new(e.to_string()))
}

/// The text for "Copy error report". `files` are paths the error may name.
#[tauri::command]
pub async fn error_report(error: String, files: Vec<String>, context: std::collections::BTreeMap<String, String>) -> ApiResult<String> {
    tokio::task::spawn_blocking(move || crate::report::build(&error, &files, &context)).await.map_err(join_error)
}

// ------------------------------------------------------- send to another app

pub const APP_ID: &str = "img-forge";
/// PDF Smithy, which makes pages of pictures.
const SEND_TO: &str = "pdf-anvil";

/// Longest list of file names one program can be started with; Windows allows 32,767 characters.
const MAX_NAMES: usize = if cfg!(windows) { 30_000 } else { 200_000 };

fn too_many(files: &[PathBuf]) -> bool {
    files.iter().map(|f| f.as_os_str().len() + 3).sum::<usize>() > MAX_NAMES
}

#[derive(Serialize)]
pub struct Target {
    id: String,
    name: String,
}

fn targets_in(dir: &Path, files: &[PathBuf]) -> Vec<Target> {
    let found = suite::targets(dir, APP_ID, files).into_iter();
    found.filter(|e| e.id == SEND_TO).map(|e| Target { id: e.id, name: e.name }).collect()
}

/// `files` as paths, if this app converted all of them.
fn made(state: &AppState, files: &[String]) -> Option<Vec<PathBuf>> {
    let made = state.made.lock().unwrap_or_else(|e| e.into_inner());
    let files: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
    files.iter().all(|f| made.contains(f)).then_some(files)
}

/// The installed apps that converted pictures can be sent to.
#[tauri::command]
pub fn send_targets(state: State<'_, AppState>, files: Vec<String>) -> Vec<Target> {
    match (suite_dir(), made(&state, &files)) {
        (Some(dir), Some(files)) => targets_in(&dir, &files),
        _ => Vec::new(),
    }
}

#[tauri::command]
pub fn send_to(state: State<'_, AppState>, target: String, files: Vec<String>) -> ApiResult<()> {
    let files = made(&state, &files).ok_or_else(|| ApiError::new("Only converted pictures can be sent"))?;
    let dir = suite_dir().filter(|d| targets_in(d, &files).iter().any(|t| t.id == target));
    let dir = dir.ok_or_else(|| ApiError::new("That app was not found. Open it once, then try again."))?;
    if too_many(&files) {
        return Err(ApiError::new("These are too many pictures to send at once"));
    }
    suite::send(&dir, APP_ID, &target, &files).map_err(|e| ApiError::new(e.to_string()))
}

/// Where the apps leave notes for each other.
pub fn suite_dir() -> Option<std::path::PathBuf> {
    dirs::config_dir().map(|d| d.join(suite::DIR))
}

/// The newest release, if it is newer than this app.
#[tauri::command]
pub async fn newer_version(app: tauri::AppHandle) -> Option<String> {
    let current = app.package_info().version.to_string();
    tauri::async_runtime::spawn_blocking(move || crate::update::check("image-smithy", &current)).await.ok().flatten()
}

#[tauri::command]
pub fn open_download_page() {
    crate::update::open_page("image-smithy", suite_dir());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_go_to_pdf_smithy_if_it_opens_all_of_them() {
        let tmp = tempfile::tempdir().unwrap();
        for id in [APP_ID, SEND_TO, "cut-forge"] {
            suite::register(tmp.path(), id, id, "1.0.0", &["jpg", "png"]).unwrap();
        }
        let ids = |files: &[&str]| {
            let files: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
            targets_in(tmp.path(), &files).into_iter().map(|t| t.id).collect::<Vec<_>>()
        };
        assert_eq!(ids(&["/p/a.jpg", "/p/b.PNG"]), [SEND_TO]);
        assert!(ids(&["/p/a.jpg", "/p/b.webp"]).is_empty());
        assert!(ids(&[]).is_empty());
        assert!(!too_many(&["/p/a.jpg".into()]));
        assert!(too_many(&vec![PathBuf::from("/p/a.jpg"); 20_000]));
    }

    #[test]
    fn everything_a_batch_writes_is_known_to_the_watch_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("a.png");
        image::RgbImage::new(8, 8).save(&source).unwrap();
        let request: BatchRequest = serde_json::from_value(json!({
            "items": [{ "id": "1", "path": source }],
            "settings": { "format": "jpeg" },
            "output_dir": tmp.path(),
        }))
        .unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        let emit: pipeline::Emit = Arc::new(move |event: &str, payload: Value| {
            if event == pipeline::PROGRESS_EVENT {
                sink.lock().unwrap().push(payload);
            }
        });
        let pool = rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap();
        pipeline::run_batch(request, Arc::new(AtomicBool::new(false)), &pool, emit).unwrap();
        let watch = Watch::default();
        let state = AppState::default();
        events.lock().unwrap().iter().for_each(|p| note_outputs(&watch, &state.made, p));
        let name = |f: &str| tmp.path().join(f).to_string_lossy().into_owned();
        assert!(made(&state, &[name("a.jpg")]).is_some());
        assert!(made(&state, &[name("a.jpg"), name("a.png")]).is_none(), "only what it wrote is sent on");
        assert!(watch.is_own(&tmp.path().join("a.jpg"), &crate::watch::sig(&tmp.path().join("a.jpg")).unwrap()));
        assert!(!watch.is_own(&source, &crate::watch::sig(&source).unwrap()));
    }
}
