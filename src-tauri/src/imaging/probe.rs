//! File ingestion: expanding dropped folders, decoding sources (with
//! orientation baked in) and building the queue's probe records.

use std::collections::HashSet;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use base64::Engine;
use image::{DynamicImage, GenericImageView, ImageReader};
use serde::Serialize;
use walkdir::WalkDir;

use super::metadata::{self, MetadataInfo, SourceMeta};
use super::{is_supported, orientation, Codec};

/// Expand dropped files and folders (recursively) into supported image files,
/// in a stable order and without duplicates.
pub fn expand_paths(paths: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in paths {
        let path = PathBuf::from(raw);
        if path.is_dir() {
            let mut files: Vec<PathBuf> = WalkDir::new(&path)
                .follow_links(false)
                .into_iter()
                .filter_map(Result::ok)
                .filter(|e| e.file_type().is_file() && is_supported(e.path()))
                // Never re-ingest our own output folders.
                .filter(|e| !e.path().components().any(|c| c.as_os_str() == super::pipeline::DEFAULT_OUT_DIR))
                .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
                .map(|e| e.into_path())
                .collect();
            files.sort();
            for f in files {
                if seen.insert(f.clone()) {
                    out.push(f.to_string_lossy().into_owned());
                }
            }
        } else if path.is_file() && is_supported(&path) && seen.insert(path.clone()) {
            out.push(path.to_string_lossy().into_owned());
        }
    }
    out
}

/// A decoded source image, upright, with the metadata needed to write it out.
pub struct Source {
    pub bytes: Vec<u8>,
    pub codec: Codec,
    /// Pixels with the EXIF orientation already applied.
    pub image: DynamicImage,
    pub orientation: u16,
    pub meta: SourceMeta,
    pub info: MetadataInfo,
    /// The file stores its pixels without loss.
    pub exact: bool,
}

pub fn load(path: &Path) -> Result<Source, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read file: {e}"))?;
    if super::raw::is_dng(path) {
        // Checked before the `image` crate, which would read a DNG as TIFF
        // and decode only its small embedded preview.
        let exif = metadata::read_exif(&bytes);
        let meta = metadata::source_meta(&bytes, exif.as_ref());
        let info = metadata::inspect(&bytes, exif.as_ref(), meta.icc.as_deref());
        let image = super::raw::develop(&bytes)?;
        // Developing already applied the raw orientation; nothing left to bake.
        return Ok(Source { bytes, codec: Codec::Dng, image, orientation: 1, meta, info, exact: false });
    }
    if super::heic::is_heic(path) {
        let image = super::heic::decode(&bytes)?;
        let meta = super::heic::metadata(&bytes);
        let exif = meta.exif.clone().and_then(|e| exif::Reader::new().read_raw(e).ok());
        let info = metadata::inspect(&bytes, exif.as_ref(), meta.icc.as_deref());
        // The decoder already applied the HEIF rotation; nothing left to bake.
        return Ok(Source { bytes, codec: Codec::Heic, image, orientation: 1, meta, info, exact: false });
    }
    if super::jxl::is_jxl(&bytes) {
        let decoded = super::jxl::decode(&bytes)?;
        let exif = decoded.meta.exif.clone().and_then(|e| exif::Reader::new().read_raw(e).ok());
        let mut info = metadata::inspect(&bytes, exif.as_ref(), decoded.meta.icc.as_deref());
        info.has_xmp |= decoded.has_xmp;
        // Rotation is part of the format; the EXIF tag does not count.
        info.orientation = 1;
        return Ok(Source { bytes, codec: Codec::Jxl, image: decoded.image, orientation: 1, meta: decoded.meta, info, exact: decoded.exact });
    }
    let reader = ImageReader::new(Cursor::new(&bytes))
        .with_guessed_format()
        .map_err(|e| format!("cannot read file: {e}"))?;
    let format = reader.format().ok_or("unrecognized image format")?;
    let codec = Codec::from_image_format(format).ok_or_else(|| format!("unsupported format {format:?}"))?;
    let decoded = reader.decode().map_err(|e| format!("decode failed: {e}"))?;

    let exif = metadata::read_exif(&bytes);
    let orientation = orientation::read(exif.as_ref());
    let meta = metadata::source_meta(&bytes, exif.as_ref());
    let info = metadata::inspect(&bytes, exif.as_ref(), meta.icc.as_deref());
    // Bake rotation into the pixels before any metadata can be stripped.
    let image = orientation::apply(decoded, orientation);
    let exact = codec == Codec::Webp && metadata::is_lossless_webp(&bytes);
    Ok(Source { bytes, codec, image, orientation, meta, info, exact })
}

/// One row of the queue.
#[derive(Debug, Clone, Serialize)]
pub struct ProbeInfo {
    pub path: String,
    pub format: Option<Codec>,
    /// Display dimensions (after orientation).
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    pub has_alpha: bool,
    pub metadata: MetadataInfo,
    /// 56×56 (28×28 @2x) center-cropped PNG data URL.
    pub thumb: Option<String>,
    pub error: Option<String>,
}

pub fn probe(path: &str) -> ProbeInfo {
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if super::raw::is_dng(Path::new(path)) {
        return probe_dng(path, size);
    }
    if super::heic::is_heic(Path::new(path)) {
        return probe_heic(path, size);
    }
    match load(Path::new(path)) {
        Ok(src) => {
            let (width, height) = src.image.dimensions();
            ProbeInfo {
                path: path.to_string(),
                format: Some(src.codec),
                width,
                height,
                bytes: size,
                has_alpha: src.image.color().has_alpha(),
                thumb: thumbnail(&src.image),
                metadata: src.info,
                error: None,
            }
        }
        Err(e) => ProbeInfo {
            path: path.to_string(),
            format: None,
            width: 0,
            height: 0,
            bytes: size,
            has_alpha: false,
            metadata: MetadataInfo::default(),
            thumb: None,
            error: Some(e),
        },
    }
}

/// DNG rows develop only a small preview: a full develop per file would make
/// ingesting a folder of raws very slow.
fn probe_dng(path: &str, size: u64) -> ProbeInfo {
    let result = std::fs::read(path)
        .map_err(|e| format!("cannot read file: {e}"))
        .and_then(|bytes| {
            let ((width, height), preview) = super::raw::probe(&bytes, 112)?;
            let exif = metadata::read_exif(&bytes);
            let meta = metadata::source_meta(&bytes, exif.as_ref());
            Ok((width, height, thumbnail(&preview), metadata::inspect(&bytes, exif.as_ref(), meta.icc.as_deref())))
        });
    match result {
        Ok((width, height, thumb, metadata)) => ProbeInfo {
            path: path.to_string(),
            format: Some(Codec::Dng),
            width,
            height,
            bytes: size,
            has_alpha: false,
            metadata,
            thumb,
            error: None,
        },
        Err(e) => ProbeInfo {
            path: path.to_string(),
            format: None,
            width: 0,
            height: 0,
            bytes: size,
            has_alpha: false,
            metadata: MetadataInfo::default(),
            thumb: None,
            error: Some(e),
        },
    }
}

/// HEIC rows read the size from the header and decode only a small preview,
/// for the same reason as DNG: a full decode per dropped photo is slow.
fn probe_heic(path: &str, size: u64) -> ProbeInfo {
    let result = std::fs::read(path).map_err(|e| format!("cannot read file: {e}")).and_then(|bytes| {
        let ((width, height), preview) = super::heic::probe_info(&bytes, 112)?;
        let has_alpha = preview.to_rgba8().pixels().any(|p| p[3] < 255);
        let meta = super::heic::metadata(&bytes);
        let exif = meta.exif.clone().and_then(|e| exif::Reader::new().read_raw(e).ok());
        let info = metadata::inspect(&bytes, exif.as_ref(), meta.icc.as_deref());
        Ok((width, height, has_alpha, thumbnail(&preview), info))
    });
    match result {
        Ok((width, height, has_alpha, thumb, metadata)) => ProbeInfo {
            path: path.to_string(),
            format: Some(Codec::Heic),
            width,
            height,
            bytes: size,
            has_alpha,
            metadata,
            thumb,
            error: None,
        },
        Err(e) => ProbeInfo {
            path: path.to_string(),
            format: None,
            width: 0,
            height: 0,
            bytes: size,
            has_alpha: false,
            metadata: MetadataInfo::default(),
            thumb: None,
            error: Some(e),
        },
    }
}

fn thumbnail(img: &DynamicImage) -> Option<String> {
    const SIZE: u32 = 56;
    // Cheap box downscale first, then an exact center crop.
    let (w, h) = img.dimensions();
    let short = w.min(h).max(1);
    let scale = (SIZE * 2) as f32 / short as f32;
    let pre = if scale < 1.0 {
        img.thumbnail(((w as f32 * scale).ceil() as u32).max(SIZE), ((h as f32 * scale).ceil() as u32).max(SIZE))
    } else {
        img.clone()
    };
    let thumb = pre.resize_to_fill(SIZE, SIZE, image::imageops::FilterType::Triangle);
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(thumb.to_rgba8()).write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(data_url("image/png", &out.into_inner()))
}

pub fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
}
