//! Finding near-duplicate photos: resized, re-compressed, converted or
//! slightly brighter copies of the same picture.
//!
//! Every image is reduced to a [`Signature`]: a 128×128 grid of average
//! brightness taken from the upright pixels, a coarse colour grid and a few
//! facts about the file. Pairs of the same shape whose coarse brightness
//! pattern agrees are then compared block by block, which tells a copy (the
//! same small structure everywhere) from a picture that only looks alike from
//! afar, such as another page of text or another shot of the same scene.
//! Brightness and contrast are evened out first.
//!
//! Pictures with next to nothing in them (blank, black, one colour) give the
//! block comparison nothing to work with, so those need identical pixels.

use std::borrow::Cow;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use image::{DynamicImage, GenericImageView, RgbImage};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use super::pipeline::BatchItem;
use super::{encoder, metadata, probe, Codec, EncodeSettings};

/// Side of the brightness grid, and of the blocks compared within it.
const GRID: usize = 128;
const BLOCK: usize = 8;
/// Side of the coarse grid that picks the pairs worth a closer look.
const COARSE: usize = 16;
const COLOR: usize = 16;
/// Longest edge of the thumbnails shown with the results.
const THUMB: u32 = 160;
/// Longest edge DNG and HEIC previews are decoded at (a full decode is slow).
const PREVIEW: u32 = 512;

/// A block has structure when its brightness varies by about this many levels.
const STRUCTURE: f32 = 4.0;
/// Variance that compression and resampling may add, in levels².
const NOISE: f32 = 9.0;
/// The worst blocks are judged on their own: one in this many.
const WORST_SHARE: usize = 25;
/// Copies may differ in contrast by this factor.
const MAX_CONTRAST: f32 = 1.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sensitivity {
    Strict,
    Normal,
    Loose,
}

/// What a pair must reach to count as copies.
#[derive(Clone, Copy)]
struct Limits {
    /// Correlation of the coarse grids.
    coarse: f32,
    /// Mean structural similarity of the blocks with structure.
    mean: f32,
    /// The same for the worst of them, where a changed detail shows.
    worst: f32,
    /// Mean colour difference, in levels.
    color: f32,
}

impl Sensitivity {
    fn limits(self) -> Limits {
        match self {
            Sensitivity::Strict => Limits { coarse: 0.99, mean: 0.93, worst: 0.75, color: 5.0 },
            Sensitivity::Normal => Limits { coarse: 0.97, mean: 0.85, worst: 0.5, color: 9.0 },
            Sensitivity::Loose => Limits { coarse: 0.93, mean: 0.7, worst: 0.45, color: 12.0 },
        }
    }
}

/// Everything needed to compare an image and to rank its quality.
pub struct Signature {
    width: u32,
    height: u32,
    codec: Codec,
    bytes: u64,
    lossless: bool,
    has_exif: bool,
    /// `GRID`² brightness averages; transparent parts count as white.
    luma: Vec<u8>,
    /// `GRID`² opacity averages of an image that is not fully opaque.
    alpha: Option<Vec<u8>>,
    /// `COLOR`² pairs of blue and red difference.
    color: Vec<[f32; 2]>,
    /// The coarse brightness and opacity grids as unit vectors around their
    /// means; `None` for a flat one.
    coarse: Option<Vec<f32>>,
    coarse_alpha: Option<Vec<f32>>,
    /// Set for an image without enough structure to compare: its pixels' hash.
    plain: Option<u64>,
    /// A small preview as a data URL.
    thumb: String,
}

/// `n`×`n` averages of `raw` (interleaved `channels`), each over exactly the
/// area it covers, so copies of any size line up.
fn average(raw: &[u8], channels: usize, (w, h): (usize, usize), n: usize) -> Vec<f32> {
    let spans = |len: usize| {
        let step = len as f64 / n as f64;
        (0..n).map(move |i| {
            let (from, to) = (i as f64 * step, (i + 1) as f64 * step);
            let last = (to.ceil() as usize).clamp(from as usize + 1, len);
            (from as usize..last).map(move |p| (p, (((p + 1) as f64).min(to) - (p as f64).max(from)).max(0.0) as f32 / step as f32))
        })
    };
    let columns: Vec<Vec<(usize, f32)>> = spans(w).map(|s| s.collect()).collect();
    let mut out = Vec::with_capacity(n * n * channels);
    let mut row = vec![0f32; w * channels];
    for rows in spans(h) {
        row.fill(0.0);
        for (y, weight) in rows {
            let line = &raw[y * w * channels..(y + 1) * w * channels];
            row.iter_mut().zip(line).for_each(|(sum, &v)| *sum += v as f32 * weight);
        }
        for column in &columns {
            for c in 0..channels {
                out.push(column.iter().map(|&(x, weight)| row[x * channels + c] * weight).sum());
            }
        }
    }
    out
}

fn halve(grid: &[f32], n: usize) -> Vec<f32> {
    (0..n / 2)
        .flat_map(|y| (0..n / 2).map(move |x| (x, y)))
        .map(|(x, y)| {
            let at = y * 2 * n + x * 2;
            (grid[at] + grid[at + 1] + grid[at + n] + grid[at + n + 1]) / 4.0
        })
        .collect()
}

fn mean_and_deviation(v: &[f32]) -> (f32, f32) {
    let mean = v.iter().sum::<f32>() / v.len() as f32;
    let variance = v.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / v.len() as f32;
    (mean, variance.sqrt())
}

/// The top-left corners of a grid's blocks.
fn blocks(n: usize) -> impl Iterator<Item = usize> {
    (0..n / BLOCK).flat_map(move |by| (0..n / BLOCK).map(move |bx| (by * n + bx) * BLOCK))
}

/// Mean of `f` over the block at `at`.
fn over_block(n: usize, at: usize, f: impl Fn(usize) -> f32) -> f32 {
    let mut sum = 0.0;
    for y in 0..BLOCK {
        for i in at + y * n..at + y * n + BLOCK {
            sum += f(i);
        }
    }
    sum / (BLOCK * BLOCK) as f32
}

fn coarse_grid(grid: &[f32]) -> Option<Vec<f32>> {
    let mut coarse = grid.to_vec();
    let mut n = GRID;
    while n > COARSE {
        coarse = halve(&coarse, n);
        n /= 2;
    }
    let (mean, deviation) = mean_and_deviation(&coarse);
    (deviation > 0.5).then(|| coarse.iter().map(|v| (v - mean) / (deviation * COARSE as f32)).collect())
}

fn structured_blocks(grid: &[f32], n: usize) -> usize {
    blocks(n)
        .filter(|&at| {
            let mean = over_block(n, at, |i| grid[i]);
            over_block(n, at, |i| (grid[i] - mean) * (grid[i] - mean)) >= STRUCTURE * STRUCTURE
        })
        .count()
}

fn signature(path: &Path) -> Result<Signature, String> {
    let (image, size, codec, file, has_exif) = if super::raw::is_dng(path) || super::heic::is_heic(path) {
        let file = std::fs::read(path).map_err(|e| format!("cannot read file: {e}"))?;
        let dng = super::raw::is_dng(path);
        let (size, image) = if dng { super::raw::probe(&file, PREVIEW as usize)? } else { super::heic::probe_info(&file, PREVIEW)? };
        (image, size, if dng { Codec::Dng } else { Codec::Heic }, file, true)
    } else {
        let src = probe::load(path)?;
        let size = src.image.dimensions();
        (src.image, size, src.codec, src.bytes, src.info.has_exif)
    };
    let preview_only = matches!(codec, Codec::Dng | Codec::Heic);
    let (w, h) = (image.width() as usize, image.height() as usize);
    if w == 0 || h == 0 {
        return Err("the image is empty".to_string());
    }

    // Like the JPEG encoder, show transparent parts on white.
    let rgba = image.color().has_alpha().then(|| image.to_rgba8()).filter(|i| i.pixels().any(|p| p[3] < 255));
    let rgb: Cow<RgbImage> = match (&rgba, &image) {
        (Some(rgba), _) => Cow::Owned(encoder::flatten_on_white(rgba)),
        (None, DynamicImage::ImageRgb8(rgb)) => Cow::Borrowed(rgb),
        _ => Cow::Owned(image.to_rgb8()),
    };
    let grid = average(rgb.as_raw(), 3, (w, h), GRID);
    let luma: Vec<f32> = grid.as_chunks::<3>().0.iter().map(|[r, g, b]| 0.299 * r + 0.587 * g + 0.114 * b).collect();
    let alpha = rgba.as_ref().map(|i| average(i.as_raw(), 4, (w, h), GRID).as_chunks::<4>().0.iter().map(|p| p[3]).collect::<Vec<f32>>());

    let structured = structured_blocks(&luma, GRID).max(alpha.as_deref().map_or(0, |a| structured_blocks(a, GRID)));
    let plain = (structured < MIN_STRUCTURED).then(|| {
        let mut hash = DefaultHasher::new();
        if preview_only {
            file.hash(&mut hash);
        } else {
            (w, h, image.to_rgba8().as_raw()).hash(&mut hash);
        }
        hash.finish()
    });

    let color = average(rgb.as_raw(), 3, (w, h), COLOR)
        .as_chunks::<3>()
        .0
        .iter()
        .map(|[r, g, b]| [-0.169 * r - 0.331 * g + 0.5 * b, 0.5 * r - 0.419 * g - 0.081 * b])
        .collect();

    let small = image.thumbnail(THUMB.min(size.0), THUMB.min(size.1));
    let codec_shown = if rgba.is_some() { Codec::Png } else { Codec::Jpeg };
    let thumb = encoder::encode(&small, codec_shown, &EncodeSettings { quality: 80, png_level: 0, jpeg_progressive: false, ..Default::default() })?;
    let to_bytes = |v: Vec<f32>| v.into_iter().map(|v| v.round() as u8).collect::<Vec<u8>>();
    Ok(Signature {
        width: size.0,
        height: size.1,
        codec,
        bytes: file.len() as u64,
        lossless: matches!(codec, Codec::Png | Codec::Bmp | Codec::Tiff) || codec == Codec::Webp && metadata::is_lossless_webp(&file),
        has_exif,
        coarse: coarse_grid(&luma),
        coarse_alpha: alpha.as_deref().and_then(coarse_grid),
        luma: to_bytes(luma),
        alpha: alpha.map(to_bytes),
        color,
        plain,
        thumb: probe::data_url(codec_shown.mime(), &thumb),
    })
}

/// Fewer structured blocks than this (of 256) is a plain image.
const MIN_STRUCTURED: usize = 8;

/// How alike two images are; see [`Limits`].
#[derive(Debug)]
struct Likeness {
    mean: f32,
    worst: f32,
    color: f32,
}

/// Structural similarity of two grids: the mean over the blocks where either
/// has structure, and the mean of the worst of those. `None` without any.
fn structure(a: &[u8], b: &[u8], n: usize) -> Option<(f32, f32)> {
    let level = |v: &[u8]| {
        let mut grid: Vec<f32> = v.iter().map(|&v| v as f32).collect();
        let mut size = GRID;
        while size > n {
            grid = halve(&grid, size);
            size /= 2;
        }
        grid
    };
    let (mut a, mut b) = (level(a), level(b));
    // Even out brightness and contrast, towards the flatter of the two.
    let ((mean_a, dev_a), (mean_b, dev_b)) = (mean_and_deviation(&a), mean_and_deviation(&b));
    let target = dev_a.min(dev_b);
    if dev_a.max(dev_b) > target * MAX_CONTRAST {
        return Some((0.0, 0.0));
    }
    a.iter_mut().for_each(|v| *v = (*v - mean_a) * target / dev_a.max(1e-3));
    b.iter_mut().for_each(|v| *v = (*v - mean_b) * target / dev_b.max(1e-3));

    let mut found = Vec::new();
    for at in blocks(n) {
        let (ma, mb) = (over_block(n, at, |i| a[i]), over_block(n, at, |i| b[i]));
        let va = over_block(n, at, |i| (a[i] - ma) * (a[i] - ma));
        let vb = over_block(n, at, |i| (b[i] - mb) * (b[i] - mb));
        if va.max(vb) < STRUCTURE * STRUCTURE {
            continue;
        }
        let covariance = over_block(n, at, |i| (a[i] - ma) * (b[i] - mb));
        found.push((2.0 * covariance + NOISE) / (va + vb + NOISE));
    }
    if found.is_empty() {
        return None;
    }
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
    found.sort_by(f32::total_cmp);
    let worst = found.len().div_ceil(WORST_SHARE);
    Some((mean(&found), mean(&found[..worst])))
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut sums = [0f32; 8];
    for (a, b) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0) {
        for i in 0..8 {
            sums[i] += a[i] * b[i];
        }
    }
    sums.iter().sum()
}

/// Whether two sizes are the same shape, give or take rounding to whole pixels.
fn same_shape(a: &Signature, b: &Signature) -> bool {
    let ratio = (a.width as f64 * b.height as f64) / (a.height as f64 * b.width as f64);
    let shortest = a.width.min(a.height).min(b.width).min(b.height) as f64;
    ratio.max(1.0 / ratio) <= 1.01 + 1.0 / shortest
}

/// `None` when the pair is out of the question.
fn compare(a: &Signature, b: &Signature, min_coarse: f32) -> Option<Likeness> {
    let dots = [(&a.coarse, &b.coarse), (&a.coarse_alpha, &b.coarse_alpha)].map(|pair| match pair {
        (Some(a), Some(b)) => dot(a, b),
        (None, None) => 1.0,
        _ => 0.0,
    });
    // A cut-out and its flattened copy only have their brightness in common.
    let coarse = if a.alpha.is_some() == b.alpha.is_some() { dots[0].min(dots[1]) } else { dots[0] };
    if coarse < min_coarse || !same_shape(a, b) {
        return None;
    }
    let color = a.color.iter().zip(&b.color).map(|(a, b)| (a[0] - b[0]).abs() + (a[1] - b[1]).abs()).sum::<f32>() / (2 * COLOR * COLOR) as f32;
    // A picture smaller than the grid has no detail to compare at full size.
    let shortest = a.width.min(a.height).min(b.width).min(b.height) as usize;
    let n = if shortest >= GRID { GRID } else if shortest >= GRID / 2 { GRID / 2 } else { GRID / 4 };
    let opacity = a.alpha.as_ref().zip(b.alpha.as_ref()).and_then(|(a, b)| structure(a, b, n));
    let (mean, worst) = match (structure(&a.luma, &b.luma, n), opacity) {
        (Some(a), Some(b)) => (a.0.min(b.0), a.1.min(b.1)),
        (one, other) => one.or(other)?,
    };
    Some(Likeness { mean, worst, color })
}

fn are_copies(a: &Signature, b: &Signature, limits: &Limits) -> bool {
    if a.plain.is_some() && b.plain.is_some() {
        return a.plain == b.plain;
    }
    compare(a, b, limits.coarse).is_some_and(|l| l.mean >= limits.mean && l.worst >= limits.worst && l.color <= limits.color)
}

// ---------------------------------------------------------------------------
// Grouping
// ---------------------------------------------------------------------------

/// Best quality first: more pixels, then raw over lossless over lossy over
/// GIF's 256 colours, then the less compressed file.
fn quality(s: &Signature) -> (i64, u8, f64) {
    // Steps of 2%, so that a pixel more or less from rounding decides nothing.
    let size = ((s.width as f64 * s.height as f64).ln() / 0.02).round() as i64;
    let class = match s.codec {
        Codec::Dng => 3,
        _ if s.lossless => 2,
        Codec::Gif => 0,
        _ => 1,
    };
    let detail = match s.codec {
        // How big lossless files are says nothing; camera data hints at the original.
        _ if class >= 2 => f64::from(s.has_exif),
        // These need fewer bytes than JPEG for the same quality.
        Codec::Webp => s.bytes as f64 * 1.4,
        Codec::Heic => s.bytes as f64 * 1.8,
        _ => s.bytes as f64,
    };
    (size, class, detail)
}

/// Groups of copies, best image first. Every other member matches that best
/// one itself, not just another copy. `None` when cancelled.
fn group(signatures: &[&Signature], sensitivity: Sensitivity, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Vec<Vec<usize>>> {
    let limits = sensitivity.limits();
    let rank: Vec<_> = signatures.iter().map(|s| quality(s)).collect();
    let mut left: Vec<usize> = (0..signatures.len()).collect();
    left.sort_by(|&a, &b| rank[b].0.cmp(&rank[a].0).then(rank[b].1.cmp(&rank[a].1)).then(rank[b].2.total_cmp(&rank[a].2)));
    let mut groups = Vec::new();
    while let Some((&best, rest)) = left.split_first() {
        if cancelled() {
            return None;
        }
        let (copies, others): (Vec<usize>, Vec<usize>) = rest.par_iter().partition(|&&i| are_copies(signatures[best], signatures[i], &limits));
        if !copies.is_empty() {
            groups.push([vec![best], copies].concat());
        }
        left = others;
    }
    // In the order the pictures were given.
    groups.sort_by_key(|g| g.iter().min().copied());
    Some(groups)
}

/// Why the first image of a group is the one to keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    MostPixels,
    BetterFormat,
    LessCompressed,
    /// Nothing sets it apart from the next best.
    Equal,
}

fn reason(best: &Signature, next: &Signature) -> Reason {
    let (a, b) = (quality(best), quality(next));
    if a.0 != b.0 {
        Reason::MostPixels
    } else if a.1 != b.1 {
        Reason::BetterFormat
    } else if a.1 < 2 && a.2 != b.2 {
        Reason::LessCompressed
    } else {
        Reason::Equal
    }
}

#[derive(Debug, Serialize)]
pub struct Copy {
    pub id: String,
    pub thumb: String,
}

#[derive(Debug, Serialize)]
pub struct Group {
    pub reason: Reason,
    /// The one to keep comes first.
    pub images: Vec<Copy>,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub groups: Vec<Group>,
    pub compared: usize,
    /// Images with too little in them to be compared other than for identity.
    pub plain: usize,
    /// Files that could not be read (any more).
    pub unreadable: usize,
}

/// Signatures of the last scan, so that another sensitivity needs no decoding.
/// Entries count only while the file's size and time stay the same.
#[derive(Default)]
pub struct Cache(Mutex<HashMap<PathBuf, (Stamp, Arc<Signature>)>>);

type Stamp = (u64, Option<SystemTime>);

impl Cache {
    fn entries(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, (Stamp, Arc<Signature>)>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn clear(&self) {
        self.entries().clear();
    }

    fn signature(&self, path: &Path) -> Option<Arc<Signature>> {
        let file = std::fs::metadata(path).ok()?;
        let stamp = (file.len(), file.modified().ok());
        if let Some((_, known)) = self.entries().get(path).filter(|(s, _)| *s == stamp) {
            return Some(known.clone());
        }
        let new = Arc::new(signature(path).ok()?);
        self.entries().insert(path.to_path_buf(), (stamp, new.clone()));
        Some(new)
    }
}

/// Compare the images as they are on disk, edits in the queue left aside.
/// Only reads files. `None` when cancelled; what was read by then stays cached.
pub fn scan(
    items: &[BatchItem],
    sensitivity: Sensitivity,
    cache: &Cache,
    progress: &(dyn Fn(usize) + Sync),
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<Report> {
    let done = AtomicUsize::new(0);
    let found: Vec<(usize, Arc<Signature>)> = items
        .par_iter()
        .enumerate()
        .filter_map(|(i, item)| {
            if cancelled() {
                return None;
            }
            let signature = cache.signature(Path::new(&item.path));
            progress(done.fetch_add(1, Ordering::Relaxed) + 1);
            signature.map(|s| (i, s))
        })
        .collect();
    let signatures: Vec<&Signature> = found.iter().map(|(_, s)| s.as_ref()).collect();
    let groups = group(&signatures, sensitivity, cancelled).filter(|_| !cancelled())?;
    Some(Report {
        groups: groups
            .iter()
            .map(|g| Group {
                reason: reason(signatures[g[0]], signatures[g[1]]),
                images: g.iter().map(|&i| Copy { id: items[found[i].0].id.clone(), thumb: signatures[i].thumb.clone() }).collect(),
            })
            .collect(),
        compared: signatures.len(),
        plain: signatures.iter().filter(|s| s.plain.is_some()).count(),
        unreadable: items.len() - signatures.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imaging::orientation;
    use image::{imageops, Rgb};

    struct Files(PathBuf);

    impl Files {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("img-forge-test-dup-{}", uuid::Uuid::new_v4().simple()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn save(&self, name: &str, image: &RgbImage, codec: Codec, quality: u8) -> BatchItem {
            let bytes = encoder::encode(&DynamicImage::ImageRgb8(image.clone()), codec, &EncodeSettings { quality, png_level: 0, ..Default::default() }).unwrap();
            self.write(name, &bytes)
        }

        fn write(&self, name: &str, bytes: &[u8]) -> BatchItem {
            let path = self.0.join(name);
            std::fs::write(&path, bytes).unwrap();
            BatchItem { id: name.into(), path: path.to_string_lossy().into(), edit: Default::default(), out_dir: None }
        }
    }

    impl Drop for Files {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A made-up scene of overlapping soft discs.
    fn scene(seed: u32) -> RgbImage {
        let mut state = seed.wrapping_mul(0x9E37_79B9) | 1;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 8) as f32 / 16_777_216.0
        };
        let discs: Vec<[f32; 6]> = (0..60).map(|_| [next() * 480.0, next() * 320.0, 10.0 + next() * 50.0, next() * 230.0, next() * 230.0, next() * 230.0]).collect();
        RgbImage::from_fn(480, 320, |x, y| {
            let mut color = [90.0, 110.0, 130.0f32];
            for [cx, cy, r, red, green, blue] in &discs {
                let inside = (r - ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt()).clamp(0.0, 1.0);
                color = [color[0] + (red - color[0]) * inside, color[1] + (green - color[1]) * inside, color[2] + (blue - color[2]) * inside];
            }
            Rgb(color.map(|c| c as u8))
        })
    }

    fn groups(items: &[BatchItem], sensitivity: Sensitivity) -> Vec<Vec<String>> {
        let report = scan(items, sensitivity, &Cache::default(), &|_| {}, &|| false).unwrap();
        report.groups.into_iter().map(|g| g.images.into_iter().map(|i| i.id).collect()).collect()
    }

    #[test]
    fn copies_are_grouped_with_the_best_first() {
        let files = Files::new();
        let photo = scene(1);
        let small = imageops::resize(&photo, 200, 133, imageops::FilterType::Lanczos3);
        let brighter = RgbImage::from_fn(480, 320, |x, y| Rgb(photo.get_pixel(x, y).0.map(|c| (c as f32 * 1.1) as u8)));
        // Stored lying on its side, with an EXIF tag that turns it upright.
        let turned = orientation::apply(DynamicImage::ImageRgb8(photo.clone()), 8);
        let sideways = encoder::encode(&turned, Codec::Jpeg, &EncodeSettings { quality: 70, ..Default::default() }).unwrap();
        let exif = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0".to_vec();
        let items = [
            files.save("small.jpg", &small, Codec::Jpeg, 80),
            files.save("other.jpg", &scene(2), Codec::Jpeg, 90),
            files.save("low.jpg", &photo, Codec::Jpeg, 40),
            files.save("original.png", &photo, Codec::Png, 100),
            files.save("web.webp", &photo, Codec::Webp, 75),
            files.save("brighter.jpg", &brighter, Codec::Jpeg, 85),
            files.write("sideways.jpg", &metadata::embed(sideways, Codec::Jpeg, Some(exif), None)),
        ];
        for sensitivity in [Sensitivity::Strict, Sensitivity::Normal, Sensitivity::Loose] {
            let mut found = groups(&items, sensitivity);
            assert_eq!(found.len(), 1, "{sensitivity:?}: {found:?}");
            assert_eq!((found[0][0].as_str(), found[0].last().unwrap().as_str()), ("original.png", "small.jpg"));
            found[0].sort();
            assert_eq!(found[0], ["brighter.jpg", "low.jpg", "original.png", "sideways.jpg", "small.jpg", "web.webp"]);
        }
    }

    #[test]
    fn a_changed_detail_or_colour_is_another_picture() {
        let files = Files::new();
        let photo = scene(3);
        let mut detail = photo.clone();
        for (x, y, p) in detail.enumerate_pixels_mut() {
            if (200..260).contains(&x) && (120..180).contains(&y) {
                *p = Rgb([if (x / 6 + y / 6) % 2 == 0 { 20 } else { 230 }; 3]);
            }
        }
        let recolored = RgbImage::from_fn(480, 320, |x, y| {
            let [r, g, b] = photo.get_pixel(x, y).0;
            Rgb([b, g, r])
        });
        let items = [
            files.save("a.png", &photo, Codec::Png, 100),
            files.save("detail.png", &detail, Codec::Png, 100),
            files.save("recolored.png", &recolored, Codec::Png, 100),
        ];
        assert_eq!(groups(&items, Sensitivity::Normal), Vec::<Vec<String>>::new());
    }

    #[test]
    fn plain_images_match_only_when_identical() {
        let files = Files::new();
        let white = RgbImage::from_pixel(300, 200, Rgb([255; 3]));
        let mut dot = white.clone();
        dot.put_pixel(9, 9, Rgb([254; 3]));
        let items = [
            files.save("white.png", &white, Codec::Png, 100),
            files.save("dot.png", &dot, Codec::Png, 100),
            files.save("black.png", &RgbImage::new(300, 200), Codec::Png, 100),
            files.save("white.webp", &white, Codec::Webp, 100),
            files.save("smaller.png", &RgbImage::from_pixel(150, 100, Rgb([255; 3])), Codec::Png, 100),
        ];
        assert_eq!(groups(&items, Sensitivity::Loose), [["white.png", "white.webp"]]);

        // A faint gradient is no copy of a strong one, whatever evening out does.
        let sky = |strength: u32| RgbImage::from_fn(300, 200, |x, y| Rgb([(90 + (y + x / 9) * strength / 20) as u8; 3]));
        let items = [files.save("clear.png", &sky(1), Codec::Png, 100), files.save("dusk.png", &sky(14), Codec::Png, 100)];
        assert!(groups(&items, Sensitivity::Loose).is_empty());
    }

    #[test]
    fn scans_can_be_cancelled_and_skip_unreadable_files() {
        let files = Files::new();
        let items = [
            files.save("a.jpg", &scene(4), Codec::Jpeg, 90),
            files.save("b.jpg", &scene(4), Codec::Jpeg, 60),
            files.write("broken.jpg", b"not a picture"),
        ];
        let cache = Cache::default();
        assert!(scan(&items, Sensitivity::Normal, &cache, &|_| {}, &|| true).is_none());
        let last = AtomicUsize::new(0);
        let report = scan(&items, Sensitivity::Normal, &cache, &|n| _ = last.fetch_max(n, Ordering::Relaxed), &|| false).unwrap();
        assert_eq!((report.groups.len(), report.compared, report.unreadable, last.into_inner()), (1, 2, 1, 3));
        assert_eq!((report.groups[0].images[0].id.as_str(), report.groups[0].reason), ("a.jpg", Reason::LessCompressed));
        // Once cached, a changed file is read again.
        std::fs::write(&items[1].path, b"gone bad").unwrap();
        assert!(scan(&items, Sensitivity::Normal, &cache, &|_| {}, &|| false).unwrap().groups.is_empty());
        cache.clear();
        assert!(cache.entries().is_empty());
    }
}
