//! The conversion pipeline shared by the live preview and the batch runner:
//! decode → bake orientation → hide → straighten → crop / rotate → resize → adjust → watermark →
//! encode → re-embed allowed metadata.
//!
//! Batches run on a dedicated rayon pool (called from `spawn_blocking`), can
//! be cancelled through an `AtomicBool`, and report progress as
//! `batch://progress` events coalesced to at most one every 80 ms.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use image::{DynamicImage, GenericImageView};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::edit::Edit;
use super::encoder::{self, resolve_codec};
use super::jxl;
use super::metadata::{self, embed, exif_for_output};
use super::probe::{self, Source};
use super::watermark::{self, Watermark};
use super::{Codec, Collision, EncodeSettings, MetadataPolicy, OutputFormat, ResizeMode, ResizeSettings};

/// Sibling folder used when no output directory is chosen.
pub const DEFAULT_OUT_DIR: &str = "img-forge-out";
pub const PROGRESS_EVENT: &str = "batch://progress";
pub const DONE_EVENT: &str = "batch://done";
const PROGRESS_INTERVAL: Duration = Duration::from_millis(80);

pub type Emit = Arc<dyn Fn(&str, serde_json::Value) + Send + Sync>;

// ---------------------------------------------------------------------------
// Resize
// ---------------------------------------------------------------------------

/// Output dimensions for a `w`×`h` source, aspect ratio always preserved.
pub fn target_dimensions(w: u32, h: u32, r: &ResizeSettings) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (w, h);
    }
    let scale = match r.mode {
        ResizeMode::Original => 1.0,
        ResizeMode::MaxEdge => r.max_edge as f64 / w.max(h) as f64,
        ResizeMode::Scale => r.scale_pct as f64 / 100.0,
        ResizeMode::Exact => match (r.width, r.height) {
            (0, 0) => 1.0,
            (bw, 0) => bw as f64 / w as f64,
            (0, bh) => bh as f64 / h as f64,
            (bw, bh) => (bw as f64 / w as f64).min(bh as f64 / h as f64),
        },
    };
    let scale = if r.allow_upscale { scale } else { scale.min(1.0) };
    if (scale - 1.0).abs() < f64::EPSILON {
        return (w, h);
    }
    let nw = ((w as f64 * scale).round() as u32).max(1);
    let nh = ((h as f64 * scale).round() as u32).max(1);
    (nw, nh)
}

pub fn resize(img: DynamicImage, r: &ResizeSettings) -> DynamicImage {
    let (w, h) = img.dimensions();
    let (nw, nh) = target_dimensions(w, h, r);
    if (nw, nh) == (w, h) {
        img
    } else {
        img.resize_exact(nw, nh, r.filter.into())
    }
}

// ---------------------------------------------------------------------------
// Render one image
// ---------------------------------------------------------------------------

pub struct Rendered {
    pub bytes: Vec<u8>,
    pub codec: Codec,
    pub width: u32,
    pub height: u32,
    /// The quality setting that was used (after any target file size search).
    pub quality: u8,
    /// How the target file size went, when one applied.
    pub fit: Option<Fit>,
    /// The picture differs from the source by more than its size.
    pub edited: bool,
}

/// "Metadata Strip Only" has no quality to follow (its slider is off), so a
/// file it has to re-encode for an edit or watermark loses as little as possible.
const EDITED_PASSTHROUGH_QUALITY: u8 = 95;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fit {
    /// The quality that was used.
    pub quality: u8,
    /// Even the lowest quality tried did not fit.
    pub over: bool,
}

/// The target file size never pushes quality below this (or below the chosen
/// quality, if that is lower still): past it, a smaller image looks better.
const MIN_FIT_QUALITY: u8 = 10;

/// Binary search for the highest quality up to `max` whose output is at most
/// `target` bytes. When nothing fits, returns the lowest quality tried.
fn fit_quality(
    max: u8,
    target: usize,
    cancelled: &dyn Fn() -> bool,
    mut encode: impl FnMut(u8) -> Result<Vec<u8>, String>,
) -> Result<(Vec<u8>, Fit), String> {
    let first = encode(max)?;
    let over = first.len() > target;
    let mut best = (first, Fit { quality: max, over });
    if !over {
        return Ok(best);
    }
    let (mut lo, mut hi) = (MIN_FIT_QUALITY, max.saturating_sub(1));
    while lo <= hi {
        if cancelled() {
            return Err("cancelled".to_string());
        }
        let quality = lo + (hi - lo) / 2;
        let bytes = encode(quality)?;
        if bytes.len() <= target {
            best = (bytes, Fit { quality, over: false });
            lo = quality + 1;
        } else {
            if best.1.over {
                best = (bytes, Fit { quality, over: true });
            }
            hi = quality - 1;
        }
    }
    Ok(best)
}

/// Encode `src` with `edit`, `s` and the loaded watermark applied, embedding
/// only the metadata the policy allows.
/// `cancelled` is polled between the encodes of a target-file-size search.
pub fn render(src: &Source, edit: &Edit, s: &EncodeSettings, mark: Option<&Watermark>, cancelled: &dyn Fn() -> bool) -> Result<Rendered, String> {
    let (w, h) = src.image.dimensions();
    let codec = resolve_codec(s.format, src.codec);
    let passthrough = !s.reencode && s.format == OutputFormat::Original;
    let adjust = edit.adjust.unwrap_or(s.adjust);
    let mut edited = edit.changes(w, h) || mark.is_some();

    // "Metadata Strip Only": rewrite the container, keep the original pixels.
    if passthrough && !edited && target_dimensions(w, h, &s.resize) == (w, h) && adjust.plan(&src.image).is_none() {
        if let Some(bytes) = metadata::strip_in_place(&src.bytes, &src.meta, src.orientation, s.metadata, s.preserve_icc) {
            return Ok(Rendered { bytes, codec, width: w, height: h, quality: s.quality, fit: None, edited });
        }
    }

    let img = resize(edit.apply(&src.image), &s.resize);
    let img = match adjust.plan(&img) {
        Some(plan) => {
            edited = true;
            plan.apply(img)
        }
        None => img,
    };
    let mut s = s.clone();
    // A profile that has to go sits in the pixel stream of a JPEG XL.
    if passthrough && (edited || codec == Codec::Jxl) {
        s.quality = s.quality.max(EDITED_PASSTHROUGH_QUALITY);
        s.lossless |= src.exact;
    }
    let s = &s;

    let img = match mark {
        Some(mark) => mark.stamp(img),
        None => img,
    };
    let (width, height) = img.dimensions();
    // The EXIF block of a TIFF or DNG is the whole file, pixels included, and
    // an EXIF thumbnail would still show the picture before the edit.
    let drop_images = edited || matches!(src.codec, Codec::Tiff | Codec::Dng);
    let exif = exif_for_output(&src.meta, s.metadata, drop_images);
    let icc = if s.preserve_icc { src.meta.icc.clone() } else { None };
    // Tells the PNG encoder whether to stay in the pixels' colour space.
    let has_icc = icc.as_deref().is_some_and(|icc| metadata::icc_matches(icc, !img.color().has_color()));
    let s = &EncodeSettings { preserve_icc: has_icc, ..s.clone() };
    let write = |s: &EncodeSettings| {
        if codec == Codec::Jxl {
            return jxl::encode(&img, s, exif.clone(), icc.clone().filter(|_| has_icc));
        }
        Ok(embed(encoder::encode(&img, codec, s)?, codec, exif.clone(), icc.clone()))
    };
    let check = |bytes: &[u8]| if codec == Codec::Jxl { jxl::verify(bytes, &img, s.lossless) } else { Ok(()) };
    let lossy = !s.lossless && matches!(codec, Codec::Webp | Codec::Avif | Codec::Jpeg | Codec::Jxl);
    if s.target_kb > 0 && lossy {
        let target = s.target_kb as usize * 1024;
        let (bytes, fit) = fit_quality(s.quality, target, cancelled, |quality| {
            // Embedded metadata counts towards the limit.
            write(&EncodeSettings { quality, ..s.clone() })
        })?;
        check(&bytes)?;
        return Ok(Rendered { bytes, codec, width, height, quality: fit.quality, fit: Some(fit), edited });
    }
    let bytes = write(s)?;
    check(&bytes)?;
    Ok(Rendered { bytes, codec, width, height, quality: s.quality, fit: None, edited })
}

/// The source itself with metadata handled per policy, used by
/// "Keep Smaller Only" when re-encoding would grow the file.
fn original_fallback(src: &Source, s: &EncodeSettings) -> Option<Vec<u8>> {
    if s.metadata == MetadataPolicy::Keep && s.preserve_icc {
        return Some(src.bytes.clone());
    }
    metadata::strip_in_place(&src.bytes, &src.meta, src.orientation, s.metadata, s.preserve_icc)
}

// ---------------------------------------------------------------------------
// Live preview
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct PreviewResult {
    /// Encoded output as a data URL (re-rendered as PNG if the webview cannot
    /// show the codec).
    pub after: String,
    pub codec: Codec,
    pub bytes: u64,
    pub input_bytes: u64,
    pub width: u32,
    pub height: u32,
    pub ms: f64,
    /// Quality picked to fit the target file size, when one applied.
    pub quality: Option<u8>,
    pub over_target: bool,
}

/// What the "Original" side of the split viewer shows: the file itself when
/// the webview can display it upright, else a fast PNG of the oriented pixels.
pub fn preview_before(src: &Source) -> String {
    if src.codec.web_displayable() && src.orientation == 1 {
        return probe::data_url(src.codec.mime(), &src.bytes);
    }
    png_data_url(&src.image)
}

fn png_data_url(img: &DynamicImage) -> String {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    let mut out = Vec::new();
    let _ = img.write_with_encoder(PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::NoFilter));
    probe::data_url("image/png", &out)
}

pub fn preview_encode(src: &Source, edit: &Edit, s: &EncodeSettings, mark: Option<&Watermark>, cancelled: &dyn Fn() -> bool) -> Result<PreviewResult, String> {
    let started = Instant::now();
    let out = render(src, edit, s, mark, cancelled)?;
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    let after = if out.codec.web_displayable() {
        probe::data_url(out.codec.mime(), &out.bytes)
    } else if out.codec == Codec::Jxl {
        png_data_url(&jxl::decode(&out.bytes)?.image)
    } else {
        png_data_url(&image::load_from_memory(&out.bytes).map_err(|e| e.to_string())?)
    };
    Ok(PreviewResult {
        after,
        codec: out.codec,
        bytes: out.bytes.len() as u64,
        input_bytes: src.bytes.len() as u64,
        width: out.width,
        height: out.height,
        ms,
        quality: out.fit.map(|f| f.quality),
        over_target: out.fit.is_some_and(|f| f.over),
    })
}

// ---------------------------------------------------------------------------
// Output naming
// ---------------------------------------------------------------------------

pub struct NameContext<'a> {
    pub name: &'a str,
    pub ext: &'a str,
    pub width: u32,
    pub height: u32,
    pub quality: String,
    pub index: usize,
    pub index_width: usize,
}

/// Expand `{name} {ext} {w} {h} {q} {index}` and make the result a safe
/// file stem. The output extension is appended separately.
pub fn render_template(template: &str, ctx: &NameContext) -> String {
    let template = if template.trim().is_empty() { "{name}" } else { template };
    let out = template
        .replace("{name}", ctx.name)
        .replace("{ext}", ctx.ext)
        .replace("{w}", &ctx.width.to_string())
        .replace("{h}", &ctx.height.to_string())
        .replace("{q}", &ctx.quality)
        .replace("{index}", &format!("{:0width$}", ctx.index, width = ctx.index_width));
    let safe: String = out
        .chars()
        .map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() { '_' } else { c })
        .collect();
    let safe = safe.trim().trim_matches('.').to_string();
    if safe.is_empty() { "image".to_string() } else { safe }
}

/// Picks output paths, honoring the collision policy and never handing two
/// items of one batch the same path or overwriting a source file.
struct OutputPlanner {
    template: String,
    output_dir: Option<PathBuf>,
    collision: Collision,
    reserved: Mutex<HashSet<PathBuf>>,
    sources: HashSet<PathBuf>,
}

enum Planned {
    Write(PathBuf),
    Skip(PathBuf),
}

impl OutputPlanner {
    fn dir_for(&self, source: &Path, own_dir: Option<&str>) -> PathBuf {
        match (&self.output_dir, own_dir) {
            (Some(dir), _) => dir.clone(),
            (None, Some(dir)) => PathBuf::from(dir),
            (None, None) => source.parent().unwrap_or(Path::new(".")).join(DEFAULT_OUT_DIR),
        }
    }

    fn plan(&self, source: &Path, own_dir: Option<&str>, stem: &str, ext: &str) -> Planned {
        let dir = self.dir_for(source, own_dir);
        let mut reserved = self.reserved.lock().unwrap_or_else(|e| e.into_inner());
        let candidate = |n: usize| {
            if n == 0 { dir.join(format!("{stem}.{ext}")) } else { dir.join(format!("{stem}_{n}.{ext}")) }
        };
        let first = candidate(0);
        let taken = |p: &PathBuf, reserved: &HashSet<PathBuf>| reserved.contains(p) || self.sources.contains(p);
        if !taken(&first, &reserved) {
            match self.collision {
                Collision::Skip if first.exists() => return Planned::Skip(first),
                Collision::Overwrite => {
                    reserved.insert(first.clone());
                    return Planned::Write(first);
                }
                _ if !first.exists() => {
                    reserved.insert(first.clone());
                    return Planned::Write(first);
                }
                _ => {}
            }
        }
        // Rename: first free `_n` suffix (also used when two items of this
        // batch, or a source file, would collide even under Overwrite/Skip).
        let mut n = 1;
        loop {
            let p = candidate(n);
            if !taken(&p, &reserved) && !p.exists() {
                reserved.insert(p.clone());
                return Planned::Write(p);
            }
            n += 1;
        }
    }
}

/// Write via a temp file + rename so a cancelled or failed write never leaves
/// a truncated image behind.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".img-forge-{}.tmp", uuid::Uuid::new_v4().simple()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

// ---------------------------------------------------------------------------
// Batch
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
pub struct BatchItem {
    pub id: String,
    pub path: String,
    #[serde(default)]
    pub edit: Edit,
    /// Where this image goes when no output directory is chosen, if not next
    /// to its source (pasted pictures have no folder of their own).
    #[serde(default)]
    pub out_dir: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BatchRequest {
    pub items: Vec<BatchItem>,
    pub settings: EncodeSettings,
    /// The watermark's text drawn as a PNG data URL, when it is a text one.
    #[serde(default)]
    pub watermark_text: Option<String>,
    /// `None` → `./img-forge-out/` next to each source.
    pub output_dir: Option<String>,
    #[serde(default)]
    pub template: String,
    #[serde(default)]
    pub collision: Collision,
    #[serde(default)]
    pub keep_smaller_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemStatus {
    Processing,
    /// Written.
    Done,
    /// Re-encoding grew the file, so the original was copied instead.
    Kept,
    /// The output existed and the collision policy is Skip.
    Skipped,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize)]
pub struct ItemUpdate {
    pub id: String,
    pub status: ItemStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub out_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub out_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub out_width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub out_height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Written, but larger than the target file size.
    pub over_target: bool,
}

impl ItemUpdate {
    fn new(id: &str, status: ItemStatus) -> Self {
        Self { id: id.to_string(), status, out_path: None, out_bytes: None, out_width: None, out_height: None, ms: None, message: None, over_target: false }
    }

    fn message(mut self, m: impl Into<String>) -> Self {
        self.message = Some(m.into());
        self
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct BatchSummary {
    pub total: usize,
    pub done: usize,
    pub kept: usize,
    pub skipped: usize,
    pub failed: usize,
    pub cancelled: usize,
    /// Written files that are larger than the target file size.
    pub over_target: usize,
    pub input_bytes: u64,
    pub output_bytes: u64,
    pub ms: f64,
}

/// Coalesces item updates into at most one `batch://progress` event per 80 ms.
fn spawn_progress_thread(rx: mpsc::Receiver<ItemUpdate>, total: usize, emit: Emit, totals: Arc<(AtomicU64, AtomicU64)>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut pending: Vec<ItemUpdate> = Vec::new();
        let mut finished = 0usize;
        let mut last = Instant::now() - PROGRESS_INTERVAL;
        let flush = |pending: &mut Vec<ItemUpdate>, finished: usize| {
            if pending.is_empty() {
                return;
            }
            emit(
                PROGRESS_EVENT,
                json!({
                    "updates": std::mem::take(pending),
                    "finished": finished,
                    "total": total,
                    "input_bytes": totals.0.load(Ordering::Relaxed),
                    "output_bytes": totals.1.load(Ordering::Relaxed),
                }),
            );
        };
        loop {
            let wait = PROGRESS_INTERVAL.saturating_sub(last.elapsed());
            match rx.recv_timeout(wait) {
                Ok(update) => {
                    if update.status != ItemStatus::Processing {
                        finished += 1;
                    }
                    // A later update for the same item supersedes an unsent one.
                    pending.retain(|u| u.id != update.id);
                    pending.push(update);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    flush(&mut pending, finished);
                    return;
                }
            }
            if last.elapsed() >= PROGRESS_INTERVAL && !pending.is_empty() {
                flush(&mut pending, finished);
                last = Instant::now();
            }
        }
    })
}

/// Run a batch to completion (or cancellation). Blocking: call it from
/// `spawn_blocking`. Fails before writing anything if the watermark can't be used.
pub fn run_batch(req: BatchRequest, abort: Arc<AtomicBool>, pool: &rayon::ThreadPool, emit: Emit) -> Result<BatchSummary, String> {
    let started = Instant::now();
    let settings = req.settings.clone().clamped();
    let mark = watermark::load(&settings.watermark, req.watermark_text.as_deref())?;
    let total = req.items.len();
    let planner = OutputPlanner {
        template: req.template.clone(),
        output_dir: req.output_dir.as_deref().filter(|d| !d.trim().is_empty()).map(PathBuf::from),
        collision: req.collision,
        reserved: Mutex::new(HashSet::new()),
        sources: req.items.iter().map(|i| PathBuf::from(&i.path)).collect(),
    };
    let index_width = total.to_string().len();
    let quality = if settings.lossless { "lossless".to_string() } else { settings.quality.to_string() };
    let totals = Arc::new((AtomicU64::new(0), AtomicU64::new(0)));

    let (tx, rx) = mpsc::channel::<ItemUpdate>();
    let progress = spawn_progress_thread(rx, total, emit.clone(), totals.clone());

    let results: Vec<(ItemStatus, bool)> = pool.install(|| {
        req.items
            .par_iter()
            .enumerate()
            .map_with(tx, |tx, (i, item)| {
                if abort.load(Ordering::Relaxed) {
                    let _ = tx.send(ItemUpdate::new(&item.id, ItemStatus::Cancelled));
                    return (ItemStatus::Cancelled, false);
                }
                let _ = tx.send(ItemUpdate::new(&item.id, ItemStatus::Processing));
                let t0 = Instant::now();
                let mut update = process_item(item, i + 1, index_width, &quality, &settings, mark.as_ref(), req.keep_smaller_only, &planner, &abort, &totals);
                update.ms = Some(t0.elapsed().as_secs_f64() * 1000.0);
                let result = (update.status, update.over_target);
                let _ = tx.send(update);
                result
            })
            .collect()
    });
    let _ = progress.join();

    let count = |s: ItemStatus| results.iter().filter(|r| r.0 == s).count();
    let summary = BatchSummary {
        total,
        done: count(ItemStatus::Done),
        kept: count(ItemStatus::Kept),
        skipped: count(ItemStatus::Skipped),
        failed: count(ItemStatus::Failed),
        cancelled: count(ItemStatus::Cancelled),
        over_target: results.iter().filter(|r| r.1).count(),
        input_bytes: totals.0.load(Ordering::Relaxed),
        output_bytes: totals.1.load(Ordering::Relaxed),
        ms: started.elapsed().as_secs_f64() * 1000.0,
    };
    emit(DONE_EVENT, json!(summary));
    Ok(summary)
}

#[allow(clippy::too_many_arguments)]
fn process_item(
    item: &BatchItem,
    index: usize,
    index_width: usize,
    quality: &str,
    s: &EncodeSettings,
    mark: Option<&Watermark>,
    keep_smaller_only: bool,
    planner: &OutputPlanner,
    abort: &AtomicBool,
    totals: &(AtomicU64, AtomicU64),
) -> ItemUpdate {
    let path = Path::new(&item.path);
    let src = match probe::load(path) {
        Ok(src) => src,
        Err(e) => return ItemUpdate::new(&item.id, ItemStatus::Failed).message(e),
    };
    let mut out = match render(&src, &item.edit, s, mark, &|| abort.load(Ordering::Relaxed)) {
        Ok(out) => out,
        Err(_) if abort.load(Ordering::Relaxed) => return ItemUpdate::new(&item.id, ItemStatus::Cancelled),
        Err(e) => return ItemUpdate::new(&item.id, ItemStatus::Failed).message(e),
    };
    // Checked again after the (possibly long) encode, before touching disk.
    if abort.load(Ordering::Relaxed) {
        return ItemUpdate::new(&item.id, ItemStatus::Cancelled);
    }

    let mut status = ItemStatus::Done;
    let mut note = None;
    let (src_w, src_h) = src.image.dimensions();
    let edited = out.edited;
    // The original is no substitute for an edited, adjusted or watermarked image, however small.
    if keep_smaller_only && !edited && out.bytes.len() >= src.bytes.len() && (out.width, out.height) == (src_w, src_h) {
        match original_fallback(&src, s) {
            Some(bytes) => {
                out = Rendered { bytes, codec: src.codec, width: src_w, height: src_h, quality: out.quality, fit: out.fit, edited };
                status = ItemStatus::Kept;
                note = Some("re-encoding was larger; kept the original".to_string());
            }
            None => note = Some("re-encoding was larger, but this format can't be copied with metadata stripped".to_string()),
        }
    }
    if edited && !s.reencode && s.format == OutputFormat::Original {
        note = Some(if mark.is_some() { "watermarked, so the pixels were re-encoded" } else { "edited, so the pixels were re-encoded" }.to_string());
    }
    let over_target = out.fit.is_some() && out.bytes.len() > s.target_kb as usize * 1024;
    let quality = if status == ItemStatus::Kept || s.lossless { quality.to_string() } else { out.quality.to_string() };
    if let Some(fit) = out.fit {
        if over_target {
            note = Some(format!("larger than {} KB even at quality {}; try a smaller max size", s.target_kb, fit.quality));
        } else if status == ItemStatus::Done && fit.quality < s.quality {
            note = Some(format!("quality {} to fit {} KB", fit.quality, s.target_kb));
        }
    }

    let stem_src = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext_src = path.extension().map(|s| s.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let stem = render_template(
        &planner.template,
        &NameContext { name: &stem_src, ext: &ext_src, width: out.width, height: out.height, quality, index, index_width },
    );
    // Original-format outputs keep the source's own spelling (.jpeg, .tif).
    // (unless the codec changed, e.g. DNG → JPEG).
    let ext = if (s.format == OutputFormat::Original && out.codec == src.codec) || status == ItemStatus::Kept {
        ext_src.clone()
    } else {
        out.codec.extension().to_string()
    };
    let ext = if ext.is_empty() { out.codec.extension().to_string() } else { ext };

    let target = match planner.plan(path, item.out_dir.as_deref(), &stem, &ext) {
        Planned::Write(p) => p,
        Planned::Skip(p) => {
            let mut u = ItemUpdate::new(&item.id, ItemStatus::Skipped).message("output exists");
            u.out_path = Some(p.to_string_lossy().into_owned());
            return u;
        }
    };
    if let Err(e) = write_atomic(&target, &out.bytes) {
        return ItemUpdate::new(&item.id, ItemStatus::Failed).message(format!("cannot write {}: {e}", target.display()));
    }
    totals.0.fetch_add(src.bytes.len() as u64, Ordering::Relaxed);
    totals.1.fetch_add(out.bytes.len() as u64, Ordering::Relaxed);

    let mut u = ItemUpdate::new(&item.id, status);
    u.out_path = Some(target.to_string_lossy().into_owned());
    u.out_bytes = Some(out.bytes.len() as u64);
    u.out_width = Some(out.width);
    u.out_height = Some(out.height);
    u.message = note;
    u.over_target = over_target;
    u
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::imaging::metadata::{embed, read_exif};
    use crate::imaging::{EncodeSettings, ResampleFilter};
    use image::{Rgb, RgbImage};

    /// Big-endian TIFF: IFD0 = { Orientation, GPSInfo → GPS IFD }, GPS IFD =
    /// { LatitudeRef "N", Latitude 48/1 12/1 30/1 }.
    pub(crate) fn exif_with(orientation: u16) -> Vec<u8> {
        let mut v = b"MM\0*\0\0\0\x08".to_vec();
        let ifd0 = 8u32;
        let gps_ifd = ifd0 + 2 + 2 * 12 + 4;
        v.extend_from_slice(&2u16.to_be_bytes());
        v.extend_from_slice(&[0x01, 0x12, 0, 3, 0, 0, 0, 1]);
        v.extend_from_slice(&orientation.to_be_bytes());
        v.extend_from_slice(&[0, 0]);
        v.extend_from_slice(&[0x88, 0x25, 0, 4, 0, 0, 0, 1]);
        v.extend_from_slice(&gps_ifd.to_be_bytes());
        v.extend_from_slice(&0u32.to_be_bytes());
        let rationals = gps_ifd + 2 + 2 * 12 + 4;
        v.extend_from_slice(&2u16.to_be_bytes());
        v.extend_from_slice(&[0, 1, 0, 2, 0, 0, 0, 2, b'N', 0, 0, 0]);
        v.extend_from_slice(&[0, 2, 0, 5, 0, 0, 0, 3]);
        v.extend_from_slice(&rationals.to_be_bytes());
        v.extend_from_slice(&0u32.to_be_bytes());
        for n in [48u32, 12, 30] {
            v.extend_from_slice(&n.to_be_bytes());
            v.extend_from_slice(&1u32.to_be_bytes());
        }
        v
    }

    /// A 40×20 JPEG (red left half, blue right half) with orientation 6 + GPS.
    fn sideways_phone_jpeg(dir: &Path) -> PathBuf {
        phone_jpeg(dir, false)
    }

    fn phone_jpeg(dir: &Path, noisy: bool) -> PathBuf {
        let mut seed = 0x9E37_79B9u32;
        let img = RgbImage::from_fn(40, 20, |x, _| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let n = if noisy { (seed & 0x3F) as u8 } else { 0 };
            if x < 20 { Rgb([255 - n, n, n]) } else { Rgb([n, n, 255 - n]) }
        });
        let s = EncodeSettings { quality: 95, ..Default::default() };
        let jpeg = encoder::encode(&DynamicImage::ImageRgb8(img), Codec::Jpeg, &s).unwrap();
        let jpeg = embed(jpeg, Codec::Jpeg, Some(exif_with(6)), None);
        let path = dir.join("phone.jpg");
        std::fs::write(&path, jpeg).unwrap();
        path
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("img-forge-test-{name}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn run(items: Vec<PathBuf>, settings: EncodeSettings, collision: Collision, keep_smaller_only: bool) -> (BatchSummary, Vec<serde_json::Value>) {
        run_edited(items, Edit::default(), settings, collision, keep_smaller_only)
    }

    fn run_edited(items: Vec<PathBuf>, edit: Edit, settings: EncodeSettings, collision: Collision, keep_smaller_only: bool) -> (BatchSummary, Vec<serde_json::Value>) {
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        let emit: Emit = Arc::new(move |name: &str, payload| sink.lock().unwrap().push(json!({ "event": name, "payload": payload })));
        let pool = rayon::ThreadPoolBuilder::new().num_threads(2).build().unwrap();
        let req = BatchRequest {
            items: items.iter().enumerate().map(|(i, p)| BatchItem { id: i.to_string(), path: p.to_string_lossy().into(), edit: edit.clone(), out_dir: None }).collect(),
            settings,
            watermark_text: None,
            output_dir: None,
            template: "{name}".into(),
            collision,
            keep_smaller_only,
        };
        let summary = run_batch(req, Arc::new(AtomicBool::new(false)), &pool, emit).unwrap();
        let events = events.lock().unwrap().clone();
        (summary, events)
    }

    #[test]
    fn dimensions_never_upscale_unless_allowed() {
        let mut r = ResizeSettings { mode: ResizeMode::MaxEdge, max_edge: 1920, ..Default::default() };
        assert_eq!(target_dimensions(3840, 2160, &r), (1920, 1080));
        assert_eq!(target_dimensions(800, 600, &r), (800, 600));
        r.allow_upscale = true;
        assert_eq!(target_dimensions(960, 540, &r), (1920, 1080));
        let exact = ResizeSettings { mode: ResizeMode::Exact, width: 1000, height: 0, filter: ResampleFilter::Nearest, ..Default::default() };
        assert_eq!(target_dimensions(4000, 3000, &exact), (1000, 750));
        let scale = ResizeSettings { mode: ResizeMode::Scale, scale_pct: 50.0, ..Default::default() };
        assert_eq!(target_dimensions(4001, 3000, &scale), (2001, 1500));
    }

    #[test]
    fn template_tokens_and_sanitizing() {
        let ctx = NameContext { name: "IMG_01", ext: "jpg", width: 1920, height: 1080, quality: "82".into(), index: 7, index_width: 3 };
        assert_eq!(render_template("{name}_{w}x{h}_q{q}_{index}.{ext}", &ctx), "IMG_01_1920x1080_q82_007.jpg");
        assert_eq!(render_template("../{name}/x", &ctx), "_IMG_01_x");
        assert_eq!(render_template("", &ctx), "IMG_01");
    }

    #[test]
    fn batch_bakes_orientation_and_strips_gps() {
        let dir = temp_dir("orient");
        let src = sideways_phone_jpeg(&dir);
        let settings = EncodeSettings { format: OutputFormat::Png, metadata: MetadataPolicy::StripAll, ..Default::default() };
        let (summary, events) = run(vec![src.clone()], settings, Collision::Rename, false);
        assert_eq!(summary.done, 1, "{events:?}");

        let out = std::fs::read(dir.join(DEFAULT_OUT_DIR).join("phone.png")).unwrap();
        let img = image::load_from_memory(&out).unwrap().to_rgb8();
        // Orientation 6 = rotate 90° CW: 40×20 becomes 20×40, red half on top.
        assert_eq!(img.dimensions(), (20, 40));
        assert!(img.get_pixel(10, 5)[0] > 200 && img.get_pixel(10, 35)[2] > 200);
        assert!(read_exif(&out).is_none(), "EXIF must be stripped");
        assert!(events.iter().any(|e| e["event"] == PROGRESS_EVENT));
        assert!(events.iter().any(|e| e["event"] == DONE_EVENT));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn strip_gps_keeps_exif_but_scrubs_coordinates() {
        let dir = temp_dir("gps");
        let src = sideways_phone_jpeg(&dir);
        let settings = EncodeSettings { format: OutputFormat::Jpeg, metadata: MetadataPolicy::StripGps, ..Default::default() };
        let (summary, _) = run(vec![src], settings, Collision::Rename, false);
        assert_eq!(summary.done, 1);
        let out = std::fs::read(dir.join(DEFAULT_OUT_DIR).join("phone.jpg")).unwrap();
        let exif = read_exif(&out).expect("EXIF kept");
        assert_eq!(exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY).and_then(|f| f.value.get_uint(0)), Some(1));
        assert!(exif.get_field(exif::Tag::GPSLatitude, exif::In::PRIMARY).is_none());
        // The rational bytes for 48/1 12/1 30/1 are zeroed, not just unlinked.
        let needle = [0, 0, 0, 48, 0, 0, 0, 1, 0, 0, 0, 12];
        assert!(!out.windows(needle.len()).any(|w| w == needle));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn kept_exif_of_a_tiff_does_not_carry_its_pixels() {
        let dir = temp_dir("tiff-exif");
        let path = dir.join("scan.tif");
        RgbImage::from_pixel(300, 300, Rgb([1, 2, 3])).save(&path).unwrap();
        let settings = EncodeSettings { format: OutputFormat::Webp, metadata: MetadataPolicy::Keep, ..Default::default() };
        let out = render(&probe::load(&path).unwrap(), &Edit::default(), &settings, None, &|| false).unwrap();
        assert!(out.bytes.len() < 5_000, "{} bytes", out.bytes.len());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn collisions_rename_skip_and_never_clobber_sources() {
        let dir = temp_dir("collide");
        let src = sideways_phone_jpeg(&dir);
        let s = EncodeSettings { format: OutputFormat::Webp, ..Default::default() };
        run(vec![src.clone()], s.clone(), Collision::Rename, false);
        run(vec![src.clone()], s.clone(), Collision::Rename, false);
        let out = dir.join(DEFAULT_OUT_DIR);
        assert!(out.join("phone.webp").exists() && out.join("phone_1.webp").exists());
        let (summary, _) = run(vec![src.clone()], s, Collision::Skip, false);
        assert_eq!(summary.skipped, 1);
        assert!(!out.join("phone_2.webp").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_images_own_output_folder_gives_way_to_the_chosen_one() {
        let dir = temp_dir("own-dir");
        let src = sideways_phone_jpeg(&dir);
        let pool = rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap();
        for (chosen, expected) in [(None, "own"), (Some("chosen"), "chosen")] {
            let at = |name: &str| dir.join(name).to_string_lossy().into_owned();
            let req = json!({
                "items": [{ "id": "0", "path": src, "out_dir": at("own") }],
                "settings": { "format": "webp" },
                "output_dir": chosen.map(at),
            });
            run_batch(serde_json::from_value(req).unwrap(), Arc::new(AtomicBool::new(false)), &pool, Arc::new(|_, _| {})).unwrap();
            assert!(dir.join(expected).join("phone.webp").exists());
            assert!(!dir.join(DEFAULT_OUT_DIR).exists());
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn fit_quality_finds_the_highest_that_fits() {
        // 100 bytes per quality step, so the answer is exact.
        let search = |max: u8, target: usize| {
            let mut tries = 0;
            let (bytes, fit) = fit_quality(max, target, &|| false, |q| {
                tries += 1;
                Ok(vec![0; q as usize * 100])
            })
            .unwrap();
            assert_eq!(bytes.len(), fit.quality as usize * 100);
            assert!(tries <= 8, "{tries} encodes");
            fit
        };
        assert_eq!(search(80, 9_000), Fit { quality: 80, over: false });
        for q in MIN_FIT_QUALITY..80 {
            assert_eq!(search(80, q as usize * 100 + 50), Fit { quality: q, over: false });
        }
        assert_eq!(search(80, 10), Fit { quality: MIN_FIT_QUALITY, over: true });
        // A chosen quality below the floor is never raised.
        assert_eq!(search(5, 10), Fit { quality: 5, over: true });
        assert!(fit_quality(80, 10, &|| true, |q| Ok(vec![0; q as usize])).is_err());
    }

    #[test]
    fn target_size_applies_to_lossy_codecs_only() {
        let dir = temp_dir("target");
        let mut seed = 1u32;
        let noise = RgbImage::from_fn(256, 256, |x, _| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            Rgb([x as u8, (seed >> 24) as u8, 90])
        });
        let path = dir.join("noise.png");
        noise.save(&path).unwrap();
        let src = probe::load(&path).unwrap();
        for format in [OutputFormat::Webp, OutputFormat::Jpeg, OutputFormat::Avif] {
            let free = EncodeSettings { format, quality: 90, avif_speed: 10, ..Default::default() };
            let full = render(&src, &Edit::default(), &free, None, &|| false).unwrap();
            assert_eq!(full.fit, None);
            let target_kb = (full.bytes.len() / 1024 * 2 / 3) as u32;
            let out = render(&src, &Edit::default(), &EncodeSettings { target_kb, ..free }, None, &|| false).unwrap();
            let fit = out.fit.unwrap();
            assert!(!fit.over && fit.quality < 90, "{format:?}: {fit:?}");
            assert!(out.bytes.len() <= target_kb as usize * 1024);
        }
        for s in [
            EncodeSettings { format: OutputFormat::Png, target_kb: 1, ..Default::default() },
            EncodeSettings { format: OutputFormat::Webp, lossless: true, target_kb: 1, ..Default::default() },
        ] {
            assert_eq!(render(&src, &Edit::default(), &s, None, &|| false).unwrap().fit, None);
        }

        // An impossible limit still writes the file and says so.
        let s = EncodeSettings { format: OutputFormat::Jpeg, target_kb: 1, ..Default::default() };
        let (summary, events) = run(vec![path], s, Collision::Rename, false);
        assert_eq!((summary.done, summary.over_target), (1, 1));
        assert!(events.iter().any(|e| e["payload"]["updates"][0]["over_target"] == true));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn settings_saved_before_target_size_still_load() {
        let s: EncodeSettings = serde_json::from_str(r#"{"format":"jpeg","quality":70}"#).unwrap();
        assert_eq!((s.quality, s.target_kb), (70, 0));
    }

    #[test]
    fn keep_smaller_only_copies_stripped_original() {
        let dir = temp_dir("smaller");
        let src = phone_jpeg(&dir, true);
        // Lossless PNG of a JPEG is always larger than the JPEG itself.
        let s = EncodeSettings { format: OutputFormat::Png, metadata: MetadataPolicy::StripAll, ..Default::default() };
        let (summary, _) = run(vec![src.clone()], s, Collision::Rename, true);
        assert_eq!(summary.kept, 1);
        let out = std::fs::read(dir.join(DEFAULT_OUT_DIR).join("phone.jpg")).unwrap();
        // Pixels untouched, so the orientation survives, alone; GPS is gone.
        let exif = read_exif(&out).expect("orientation-only EXIF");
        assert_eq!(exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY).and_then(|f| f.value.get_uint(0)), Some(6));
        assert!(exif.get_field(exif::Tag::GPSLatitude, exif::In::PRIMARY).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn edits_survive_strip_only_and_keep_smaller() {
        let dir = temp_dir("edit");
        let src = phone_jpeg(&dir, true);
        // Upright it is 20×40 with red on top: keep the red half, turned left.
        let crop = Some(crate::imaging::edit::Crop { x: 0.0, y: 0.0, w: 1.0, h: 0.4 });
        let edit = Edit { crop, rotate: 270, ..Default::default() };
        let strip = EncodeSettings { format: OutputFormat::Original, reencode: false, quality: 20, ..Default::default() };
        let png = EncodeSettings { format: OutputFormat::Png, ..Default::default() };
        for (settings, name) in [(strip, "phone.jpg"), (png, "phone.png")] {
            let (summary, events) = run_edited(vec![src.clone()], edit.clone(), settings, Collision::Overwrite, true);
            assert_eq!((summary.done, summary.kept), (1, 0), "{events:?}");
            let out = std::fs::read(dir.join(DEFAULT_OUT_DIR).join(name)).unwrap();
            let img = image::load_from_memory(&out).unwrap().to_rgb8();
            assert_eq!(img.dimensions(), (16, 20));
            assert!(img.pixels().all(|p| p[0] > 150 && p[2] < 110), "{name}");
            assert!(read_exif(&out).is_none());
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What a hidden area covers must not reach any output, by whichever way it is made.
    #[test]
    fn hidden_areas_never_leak() {
        use crate::imaging::hide::{HideStyle, Hidden};
        use exif::{experimental::Writer, Field, In, Tag, Value};
        let dir = temp_dir("hide");
        // Sideways as from a phone: 240×160 stored, 160×240 upright. The secret is bright red
        // in the upright top left quarter, everything else is blue.
        let upright = RgbImage::from_fn(160, 240, |x, y| if x < 80 && y < 120 { Rgb([250, 0, 0]) } else { Rgb([0, 0, 250]) });
        let stored = DynamicImage::ImageRgb8(upright).rotate270();
        let secret = b"\xFF\xD8THUMBNAIL\xFF\xD9";
        let mut writer = Writer::new();
        let fields = [
            Field { tag: Tag::Orientation, ifd_num: In::PRIMARY, value: Value::Short(vec![6]) },
            Field { tag: Tag::Model, ifd_num: In::PRIMARY, value: Value::Ascii(vec![b"X100".to_vec()]) },
            Field { tag: Tag::MakerNote, ifd_num: In::PRIMARY, value: Value::Undefined(b"MAKERNOTE-PREVIEW".to_vec(), 0) },
        ];
        fields.iter().for_each(|f| writer.push_field(f));
        writer.set_jpeg(secret, In::THUMBNAIL);
        let mut exif = std::io::Cursor::new(Vec::new());
        writer.write(&mut exif, true).unwrap();
        let exif = exif.into_inner();
        for (name, codec) in [("a.jpg", Codec::Jpeg), ("b.png", Codec::Png), ("c.webp", Codec::Webp)] {
            let bytes = encoder::encode(&stored, codec, &EncodeSettings { quality: 95, ..Default::default() }).unwrap();
            let mut bytes = embed(bytes, codec, Some(exif.clone()), None);
            if codec == Codec::Jpeg {
                // An XMP block with a preview, a comment, and a second picture after the end.
                let xmp = b"http://ns.adobe.com/xap/1.0/\0<x:xmpmeta>XMP-PREVIEW</x:xmpmeta>";
                let mut block = vec![0xFF, 0xE1];
                block.extend_from_slice(&(xmp.len() as u16 + 2).to_be_bytes());
                block.extend_from_slice(xmp);
                bytes.splice(2..2, block);
                bytes.extend_from_slice(b"TRAILING-PREVIEW");
            }
            std::fs::write(dir.join(name), bytes).unwrap();
        }
        let sources: Vec<PathBuf> = ["a.jpg", "b.png", "c.webp"].iter().map(|n| dir.join(n)).collect();
        for style in [HideStyle::Black, HideStyle::Pixelate, HideStyle::Blur] {
            let edit = Edit { hide: vec![Hidden { cx: 0.25, cy: 0.25, w: 0.5, h: 0.5, angle: 0.0, style }], ..Default::default() };
            for format in [OutputFormat::Original, OutputFormat::Jpeg, OutputFormat::Webp, OutputFormat::Png, OutputFormat::Jxl] {
                for reencode in [false, true] {
                    let settings = EncodeSettings { format, reencode, quality: 100, metadata: MetadataPolicy::Keep, preserve_icc: true, png_level: 0, ..Default::default() };
                    let (summary, _) = run_edited(sources.clone(), edit.clone(), settings, Collision::Overwrite, true);
                    assert_eq!((summary.done, summary.kept), (3, 0), "{style:?} {format:?}");
                    for out in std::fs::read_dir(dir.join(DEFAULT_OUT_DIR)).unwrap().map(|f| f.unwrap().path()) {
                        let bytes = std::fs::read(&out).unwrap();
                        for needle in ["THUMBNAIL", "MAKERNOTE", "PREVIEW", "xmpmeta"] {
                            assert!(!bytes.windows(needle.len()).any(|w| w == needle.as_bytes()), "{needle} in {out:?}");
                        }
                        let img = probe::load(&out).unwrap().image.to_rgb8();
                        assert_eq!(img.dimensions(), (160, 240));
                        // The plain red quarter turns into its own average only for the blurred kinds.
                        if style == HideStyle::Black {
                            assert!(img.pixels().all(|p| p[0] < 40), "{out:?}");
                        }
                    }
                    let _ = std::fs::remove_dir_all(dir.join(DEFAULT_OUT_DIR));
                }
            }
        }
        // The preview goes the same way.
        let src = probe::load(&sources[0]).unwrap();
        let edit = Edit { hide: vec![Hidden { cx: 0.25, cy: 0.25, w: 0.5, h: 0.5, angle: 0.0, style: HideStyle::Black }], ..Default::default() };
        let s = EncodeSettings { format: OutputFormat::Original, reencode: false, metadata: MetadataPolicy::Keep, ..Default::default() };
        let strip = render(&src, &edit, &s, None, &|| false).unwrap();
        assert!(strip.edited && image::load_from_memory(&strip.bytes).unwrap().to_rgb8().pixels().all(|p| p[0] < 40));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn edits_drop_exif_previews_but_keep_the_other_tags() {
        use exif::{experimental::Writer, Field, In, Tag, Value};
        let dir = temp_dir("thumb");
        let field = |tag, value| Field { tag, ifd_num: In::PRIMARY, value };
        let fields = [
            field(Tag::Model, Value::Ascii(vec![b"X100".to_vec()])),
            field(Tag::Orientation, Value::Short(vec![6])),
            field(Tag::FNumber, Value::Rational(vec![(28, 10).into()])),
            field(Tag::MakerNote, Value::Undefined(b"MAKERNOTE-PREVIEW".to_vec(), 0)),
        ];
        let mut writer = Writer::new();
        fields.iter().for_each(|f| writer.push_field(f));
        writer.set_jpeg(b"\xFF\xD8THUMBNAIL\xFF\xD9", In::THUMBNAIL);
        let mut exif = std::io::Cursor::new(Vec::new());
        writer.write(&mut exif, true).unwrap();
        let jpeg = encoder::encode(&DynamicImage::new_rgb8(40, 20), Codec::Jpeg, &EncodeSettings::default()).unwrap();
        let path = dir.join("a.jpg");
        std::fs::write(&path, embed(jpeg, Codec::Jpeg, Some(exif.into_inner()), None)).unwrap();

        let src = probe::load(&path).unwrap();
        let s = EncodeSettings { format: OutputFormat::Jpeg, metadata: MetadataPolicy::Keep, ..Default::default() };
        let has = |bytes: &[u8], needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
        let plain = render(&src, &Edit::default(), &s, None, &|| false).unwrap().bytes;
        assert!(has(&plain, b"THUMBNAIL") && has(&plain, b"MAKERNOTE"));
        let edited = render(&src, &Edit { flip: true, ..Default::default() }, &s, None, &|| false).unwrap().bytes;
        assert!(!has(&edited, b"THUMBNAIL") && !has(&edited, b"MAKERNOTE"));
        let exif = read_exif(&edited).unwrap();
        assert_eq!(exif.get_field(Tag::Orientation, In::PRIMARY).and_then(|f| f.value.get_uint(0)), Some(1));
        assert!(exif.get_field(Tag::Model, In::PRIMARY).is_some() && exif.get_field(Tag::FNumber, In::PRIMARY).is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn watermark_reaches_every_output_and_bad_logos_stop_the_batch() {
        let dir = temp_dir("mark");
        let src = sideways_phone_jpeg(&dir);
        let logo = dir.join("logo.png");
        RgbImage::from_pixel(10, 10, Rgb([0, 255, 0])).save(&logo).unwrap();
        let watermark = watermark::WatermarkSettings {
            enabled: true,
            kind: watermark::WatermarkKind::Logo,
            logo_path: logo.to_string_lossy().into(),
            position: watermark::Position::TopLeft,
            size_pct: 50.0,
            opacity: 100.0,
            margin_pct: 0.0,
            ..Default::default()
        };
        // Neither "strip only" nor "keep smaller" may hand back the unmarked file.
        let strip = EncodeSettings { format: OutputFormat::Original, reencode: false, watermark: watermark.clone(), ..Default::default() };
        let (summary, events) = run(vec![src.clone()], strip.clone(), Collision::Rename, true);
        assert_eq!((summary.done, summary.kept), (1, 0), "{events:?}");
        let out = image::open(dir.join(DEFAULT_OUT_DIR).join("phone.jpg")).unwrap().to_rgb8();
        assert_eq!(out.dimensions(), (20, 40));
        assert!(out.get_pixel(3, 3)[1] > 200 && out.get_pixel(17, 3)[0] > 200 && out.get_pixel(3, 15)[0] > 200);

        std::fs::remove_file(&logo).unwrap();
        let req = BatchRequest {
            items: vec![BatchItem { id: "0".into(), path: src.to_string_lossy().into(), edit: Edit::default(), out_dir: None }],
            settings: strip,
            watermark_text: None,
            output_dir: Some(dir.join("none").to_string_lossy().into()),
            template: String::new(),
            collision: Collision::Rename,
            keep_smaller_only: false,
        };
        let pool = rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap();
        assert!(run_batch(req, Arc::new(AtomicBool::new(false)), &pool, Arc::new(|_, _| {})).is_err());
        assert!(!dir.join("none").exists());
        let _ = std::fs::remove_dir_all(dir);
    }


    fn loaded(dir: &Path) -> Source {
        probe::load(&phone_jpeg(dir, true)).unwrap()
    }

    fn rendered(src: &Source, edit: &Edit, s: &EncodeSettings, mark: Option<&Watermark>) -> Rendered {
        render(src, edit, s, mark, &|| false).unwrap()
    }

    #[test]
    fn neutral_adjustments_write_the_same_bytes() {
        let dir = temp_dir("neutral");
        let src = loaded(&dir);
        // As saved by a version that knew no adjustments.
        let old: EncodeSettings = serde_json::from_str(r#"{"format":"jpeg","quality":70}"#).unwrap();
        let zero: EncodeSettings =
            serde_json::from_str(r#"{"format":"jpeg","quality":70,"adjust":{"auto":false,"brightness":0,"contrast":0,"temperature":0,"tint":0,"sharpness":0}}"#).unwrap();
        let own: Edit = serde_json::from_str(r#"{"crop":null,"rotate":0,"flip":false,"adjust":{"brightness":0}}"#).unwrap();
        // What the encoder makes of the untouched pixels, without this module.
        let plain = encoder::encode(&src.image, Codec::Jpeg, &EncodeSettings { preserve_icc: false, ..old.clone() }).unwrap();
        for (edit, s) in [(Edit::default(), &old), (Edit::default(), &zero), (own, &zero)] {
            let out = rendered(&src, &edit, s, None);
            assert!(out.bytes == plain && !out.edited);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_images_own_adjustments_replace_those_of_the_batch() {
        let dir = temp_dir("own-adjust");
        let src = loaded(&dir);
        let mut s = EncodeSettings { format: OutputFormat::Png, ..Default::default() };
        s.adjust.brightness = 60.0;
        let sum = |o: &Rendered| image::load_from_memory(&o.bytes).unwrap().to_rgb8().as_raw().iter().map(|v| *v as u64).sum::<u64>();
        let own = |brightness: f32| Edit { adjust: Some(super::super::adjust::Adjust { brightness, ..Default::default() }), ..Default::default() };
        let [batch, neutral, dark] = [Edit::default(), own(0.0), own(-60.0)].map(|e| sum(&rendered(&src, &e, &s, None)));
        assert!(batch > neutral && neutral > dark);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn adjustments_leave_the_watermark_alone_and_reach_strip_only() {
        let dir = temp_dir("adjust-mark");
        let src = loaded(&dir);
        let mark_png = dir.join("mark.png");
        RgbImage::from_pixel(8, 8, Rgb([128, 128, 128])).save(&mark_png).unwrap();
        let wm = watermark::WatermarkSettings { enabled: true, kind: watermark::WatermarkKind::Logo, logo_path: mark_png.to_string_lossy().into(), size_pct: 100.0, opacity: 100.0, margin_pct: 0.0, ..Default::default() };
        let mut s = EncodeSettings { format: OutputFormat::Png, watermark: wm.clone(), ..Default::default() };
        s.adjust.brightness = 80.0;
        let mark = watermark::load(&wm, None).unwrap().unwrap();
        let out = image::load_from_memory(&rendered(&src, &Edit::default(), &s, Some(&mark)).bytes).unwrap().to_rgb8();
        let (w, h) = out.dimensions();
        assert_eq!(out.get_pixel(w - 1, h - 1), &Rgb([128, 128, 128]));

        // "Metadata Strip Only" has to re-encode; the thumbnail of the old picture must go.
        let strip = EncodeSettings { format: OutputFormat::Original, reencode: false, adjust: s.adjust, ..Default::default() };
        let out = rendered(&src, &Edit::default(), &strip, None);
        assert!(out.edited && out.quality == EDITED_PASSTHROUGH_QUALITY);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn jpeg_xl_goes_through_the_batch_both_ways() {
        let dir = temp_dir("jxl");
        let src = sideways_phone_jpeg(&dir);
        let run_to = |path: &Path, s: EncodeSettings| {
            let (summary, events) = run(vec![path.to_path_buf()], s, Collision::Rename, false);
            assert_eq!(summary.done, 1, "{events:?}");
            let out = events.iter().filter_map(|e| e["payload"]["updates"][0]["out_path"].as_str()).next_back().unwrap();
            probe::load(Path::new(out)).unwrap()
        };
        let jxl = EncodeSettings { format: OutputFormat::Jxl, ..Default::default() };
        let bare = run_to(&src, jxl.clone());
        assert_eq!((bare.codec, bare.image.dimensions()), (Codec::Jxl, (20, 40)));
        assert!(!bare.info.has_exif && !bare.info.has_gps && !bare.info.has_xmp);
        let kept = run_to(&src, EncodeSettings { metadata: MetadataPolicy::Keep, ..jxl.clone() });
        assert!(kept.info.has_gps && kept.info.orientation == 1);

        // "Metadata Strip Only" on a JPEG XL leaves its pixels alone.
        let with_gps = dir.join("a.jxl");
        std::fs::write(&with_gps, &kept.bytes).unwrap();
        let strip = EncodeSettings { format: OutputFormat::Original, reencode: false, ..Default::default() };
        let out = run_to(&with_gps, strip);
        assert!(out.codec == Codec::Jxl && !out.info.has_exif && out.image == kept.image);
        let png = run_to(&with_gps, EncodeSettings { format: OutputFormat::Png, ..Default::default() });
        assert_eq!(png.image.to_rgb8(), kept.image.to_rgb8());

        let shown = preview_encode(&kept, &Edit::default(), &jxl, None, &|| false).unwrap();
        assert!(shown.after.starts_with("data:image/png"), "no webview is sure to show JPEG XL");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Just enough of an ICC profile to be recognised: the header's colour space.
    fn icc_profile(space: &[u8; 4]) -> Vec<u8> {
        let mut icc = vec![0u8; 132];
        icc[16..20].copy_from_slice(space);
        icc[36..40].copy_from_slice(b"acsp");
        icc
    }

    #[test]
    fn icc_profiles_only_go_with_pixels_of_their_colour_space() {
        let dir = temp_dir("icc");
        let grey = DynamicImage::ImageLuma8(image::GrayImage::from_fn(64, 64, |x, y| image::Luma([(x * 3 + y) as u8])));
        // Colour pixels that happen to be neutral: oxipng would store them as greyscale.
        let neutral = DynamicImage::ImageRgb8(grey.to_rgb8());
        // Few enough greys that a palette would be smaller.
        let flat = DynamicImage::ImageLuma8(image::GrayImage::from_fn(64, 64, |x, y| image::Luma([[7, 90, 201][((x * 7 + y * 13) % 3) as usize]])));
        let logo = dir.join("logo.png");
        RgbImage::from_pixel(8, 8, Rgb([255, 0, 0])).save(&logo).unwrap();
        let logo = watermark::WatermarkSettings { enabled: true, kind: watermark::WatermarkKind::Logo, logo_path: logo.to_string_lossy().into(), ..Default::default() };
        let mark = watermark::load(&logo, None).unwrap().unwrap();
        let png = |img: &DynamicImage, space: &[u8; 4]| {
            let bytes = encoder::encode(img, Codec::Png, &EncodeSettings { png_level: 0, ..Default::default() }).unwrap();
            let path = dir.join("in.png");
            std::fs::write(&path, embed(bytes, Codec::Png, None, Some(icc_profile(space)))).unwrap();
            probe::load(&path).unwrap()
        };
        let space = |src: &Source, format, mark: Option<&Watermark>| {
            let s = EncodeSettings { format, ..Default::default() };
            let out = render(src, &Edit::default(), &s, mark, &|| false).unwrap().bytes;
            let icc = metadata::source_meta(&out, None).icc.map(|i| i[16..20].to_vec());
            // Whatever was written, a PNG's profile has to suit its colour type.
            if let (OutputFormat::Png, Some(icc)) = (format, &icc) {
                assert_eq!(icc == b"GRAY", matches!(out[25], 0 | 4));
            }
            icc
        };
        let (gray, rgb) = (Some(b"GRAY".to_vec()), Some(b"RGB ".to_vec()));
        for img in [&grey, &flat] {
            let src = png(img, b"GRAY");
            assert_eq!(space(&src, OutputFormat::Png, None), gray);
            assert_eq!(space(&src, OutputFormat::Png, Some(&mark)), None);
            assert_eq!(space(&src, OutputFormat::Jpeg, None), None);
            assert_eq!(space(&src, OutputFormat::Webp, None), None);
        }
        let src = png(&neutral, b"RGB ");
        for format in [OutputFormat::Png, OutputFormat::Jpeg, OutputFormat::Webp] {
            assert_eq!(space(&src, format, None), rgb, "{format:?}");
        }
        // A CMYK JPEG is decoded to RGB.
        let mut src = png(&neutral, b"RGB ");
        src.meta.icc = Some(icc_profile(b"CMYK"));
        assert_eq!(space(&src, OutputFormat::Jpeg, None), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
