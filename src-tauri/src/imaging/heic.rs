//! HEIC (iPhone photo) decoding with `heifer`, pure Rust. HEIC is read-only.
//!
//! heifer applies the HEIF rotation/mirror boxes (`irot`/`imir`) itself, so a
//! decoded HEIC is already upright and must not get the EXIF orientation bake.

use std::path::Path;

use image::{DynamicImage, ImageBuffer, Rgb, Rgba};

use super::metadata::SourceMeta;

pub fn is_heic(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("heic"))
}

/// Byte budget for one HEIC's decoded buffers. Batches decode one file per
/// core, so this bounds what a single huge or malicious file can take
/// (about 200 MP for 8-bit photos: a 48 MP iPhone shot needs ~0.6 GB).
const DECODE_BUDGET: u64 = 2560 << 20;

/// The primary image, upright. 8-bit sources become RGB8 (RGBA8 with alpha);
/// deeper ones RGB16 / RGBA16.
pub fn decode(bytes: &[u8]) -> Result<DynamicImage, String> {
    decode_with_budget(bytes, DECODE_BUDGET)
}

fn options(budget: u64) -> heifer::Options {
    // One thread per file: the batch already runs one file per core.
    heifer::Options::new().with_max_threads(1).with_max_memory_bytes(budget)
}

fn guarded<T>(f: impl FnOnce() -> Result<T, heifer::Error>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .map_err(|_| "HEIC decode failed: malformed file".to_string())?
        .map_err(|e| format!("HEIC decode failed: {e}"))
}

fn decode_with_budget(bytes: &[u8], budget: u64) -> Result<DynamicImage, String> {
    let info = guarded(|| heifer::read_info(bytes))?;
    let bad = || "HEIC decode failed: unexpected pixel buffer".to_string();
    if info.bit_depth <= 8 {
        // Straight to 8-bit: no 16-bit intermediate buffer.
        let img = guarded(|| heifer::decode_rgba8(bytes, &options(budget)))?;
        let (w, h, alpha) = (img.width, img.height, img.has_alpha);
        return Ok(if alpha {
            DynamicImage::ImageRgba8(ImageBuffer::<Rgba<u8>, _>::from_raw(w, h, img.data).ok_or_else(bad)?)
        } else {
            DynamicImage::ImageRgb8(ImageBuffer::<Rgb<u8>, _>::from_raw(w, h, img.into_rgb8()).ok_or_else(bad)?)
        });
    }
    let img = guarded(|| heifer::decode_with_options(bytes, &options(budget)))?;
    let (w, h) = (img.width, img.height);
    let max = ((1u32 << img.bit_depth) - 1) as f32;
    let wide: Vec<u16> = img.data.iter().map(|&v| ((v.min(max as u16) as f32 / max) * 65535.0).round() as u16).collect();
    let buf = ImageBuffer::<Rgba<u16>, _>::from_raw(w, h, wide).ok_or_else(bad)?;
    Ok(if img.has_alpha {
        DynamicImage::ImageRgba16(buf)
    } else {
        let rgb: Vec<u16> = buf.pixels().flat_map(|p| [p[0], p[1], p[2]]).collect();
        DynamicImage::ImageRgb16(ImageBuffer::<Rgb<u16>, _>::from_raw(w, h, rgb).ok_or_else(bad)?)
    })
}

/// The photo's own small thumbnail (`thmb` item, 320×240 on iPhones), upright,
/// or `None` when the file has none.
fn embedded_thumbnail(bytes: &[u8]) -> Result<Option<DynamicImage>, String> {
    let Some(img) = guarded(|| heifer::decode_thumbnail_srgb_rgba8(bytes, &options(DECODE_BUDGET)))? else {
        return Ok(None);
    };
    let buf = ImageBuffer::<Rgba<u8>, _>::from_raw(img.width, img.height, img.data)
        .ok_or("HEIC decode failed: unexpected pixel buffer")?;
    Ok(Some(DynamicImage::ImageRgba8(buf)))
}

/// Upright display size from the header, plus a small preview for the queue:
/// the embedded thumbnail when there is one (fast), else a preview of at most
/// `edge` pixels decoded tile by tile, never the full-size canvas.
pub fn probe_info(bytes: &[u8], edge: u32) -> Result<((u32, u32), DynamicImage), String> {
    let info = guarded(|| heifer::read_info(bytes))?;
    if let Ok(Some(thumb)) = embedded_thumbnail(bytes) {
        // Only if it has the photo's shape (a stale or odd thumbnail would mislead).
        let same_shape = (thumb.width() > thumb.height()) == (info.width > info.height);
        if same_shape {
            let fits = thumb.width() <= edge && thumb.height() <= edge;
            return Ok(((info.width, info.height), if fits { thumb } else { thumb.thumbnail(edge, edge) }));
        }
    }
    let opts = heifer::PreviewOptions::new(edge, edge).with_decode_options(options(DECODE_BUDGET));
    let img = guarded(|| heifer::decode_preview_rgba8(bytes, &opts))?;
    let preview = ImageBuffer::<Rgba<u8>, _>::from_raw(img.width, img.height, img.data)
        .ok_or("HEIC decode failed: unexpected pixel buffer")?;
    Ok(((info.width, info.height), DynamicImage::ImageRgba8(preview)))
}

/// EXIF (raw TIFF payload) and ICC profile of a HEIC.
pub fn metadata(bytes: &[u8]) -> SourceMeta {
    let Ok(Ok(m)) = std::panic::catch_unwind(|| heifer::read_metadata(bytes)) else {
        return SourceMeta::default();
    };
    // Some writers keep the `Exif\0\0` header in front of the TIFF payload.
    let exif = m.exif.map(|e| match e.strip_prefix(b"Exif\0\0") {
        Some(rest) => rest.to_vec(),
        None => e,
    });
    SourceMeta { exif, icc: m.icc_profile }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::GenericImageView;

    pub(crate) const FIXTURE: &[u8] = include_bytes!("../../tests/fixtures/rot6_gps.heic");

    fn rgb(img: &image::DynamicImage, x: u32, y: u32) -> [u8; 3] {
        let p = img.to_rgb8().get_pixel(x, y).0;
        [p[0], p[1], p[2]]
    }

    #[test]
    fn decodes_upright_from_irot() {
        let img = decode(FIXTURE).unwrap();
        // Stored 64×32 with orientation 6: upright it is 32×64, red on top.
        assert_eq!(img.dimensions(), (32, 64));
        let top = rgb(&img, 16, 8);
        let bottom = rgb(&img, 16, 56);
        assert!(top[0] > 200 && top[2] < 60, "top {top:?}");
        assert!(bottom[2] > 200 && bottom[0] < 60, "bottom {bottom:?}");
        assert!(!img.color().has_alpha());
    }

    #[test]
    fn metadata_has_exif_gps_and_icc() {
        let meta = metadata(FIXTURE);
        let exif = exif::Reader::new().read_raw(meta.exif.expect("exif")).expect("parsable EXIF");
        assert!(exif.get_field(exif::Tag::GPSLatitude, exif::In::PRIMARY).is_some());
        assert!(meta.icc.is_some());
    }

    #[test]
    fn corrupt_bytes_error_not_panic() {
        assert!(decode(&FIXTURE[..FIXTURE.len() / 2]).is_err());
        assert!(decode(b"not a heic at all").is_err());
    }

    #[test]
    fn is_heic_case_insensitive() {
        assert!(is_heic(std::path::Path::new("a.HEIC")));
        assert!(is_heic(std::path::Path::new("b.heic")));
        assert!(!is_heic(std::path::Path::new("c.heif")));
        assert!(crate::imaging::is_supported(std::path::Path::new("IMG_7515.HEIC")));
    }

    #[test]
    fn original_heic_resolves_to_jpeg() {
        use crate::imaging::{encoder, Codec, OutputFormat};
        assert_eq!(encoder::resolve_codec(OutputFormat::Original, Codec::Heic), Codec::Jpeg);
        let img = decode(FIXTURE).unwrap();
        assert!(encoder::encode(&img, Codec::Heic, &Default::default()).is_err());
    }

    #[test]
    fn decode_enforces_the_memory_budget() {
        // 32×64 needs far more than 1 KB of buffers: the budget must refuse it.
        assert!(decode_with_budget(FIXTURE, 1024).is_err());
        assert!(decode_with_budget(FIXTURE, 64 << 20).is_ok());
    }

    #[test]
    fn preview_is_small_and_upright_without_full_decode() {
        let ((w, h), thumb) = probe_info(FIXTURE, 16).unwrap();
        assert_eq!((w, h), (32, 64), "full upright size from the header");
        assert!(thumb.width() <= 16 && thumb.height() <= 16 && thumb.height() > thumb.width());
        let (top, bottom) = (rgb(&thumb, thumb.width() / 2, 1), rgb(&thumb, thumb.width() / 2, thumb.height() - 2));
        assert!(top[0] > 180 && bottom[2] > 180, "top {top:?} bottom {bottom:?}");
    }

    #[test]
    fn embedded_thumbnail_is_read_upright() {
        let thumb = embedded_thumbnail(FIXTURE).unwrap().expect("ImageIO embeds a thmb item");
        assert!(thumb.height() > thumb.width(), "thumbnail rotated like the photo: {:?}", thumb.dimensions());
        let (top, bottom) = (rgb(&thumb, thumb.width() / 2, 1), rgb(&thumb, thumb.width() / 2, thumb.height() - 2));
        assert!(top[0] > 180 && bottom[2] > 180, "top {top:?} bottom {bottom:?}");
    }

    fn convert(name: &str, settings: crate::imaging::EncodeSettings, keep_smaller_only: bool) -> (std::path::PathBuf, crate::imaging::pipeline::BatchSummary) {
        use crate::imaging::pipeline::{run_batch, BatchItem, BatchRequest, Emit};
        use std::sync::{atomic::AtomicBool, Arc};
        let dir = std::env::temp_dir().join(format!("img-forge-test-heic-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join(name);
        std::fs::write(&src, FIXTURE).unwrap();
        let pool = rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap();
        let emit: Emit = Arc::new(|_, _| {});
        let req = BatchRequest {
            items: vec![BatchItem { id: "1".into(), path: src.to_string_lossy().into(), edit: Default::default(), out_dir: None }],
            settings,
            watermark_text: None,
            output_dir: None,
            template: "{name}".into(),
            collision: crate::imaging::Collision::Rename,
            keep_smaller_only,
        };
        let summary = run_batch(req, Arc::new(AtomicBool::new(false)), &pool, emit).unwrap();
        (dir, summary)
    }

    #[test]
    fn probe_reports_upright_heic_with_gps() {
        let dir = std::env::temp_dir().join(format!("img-forge-test-heic-probe-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("IMG_0001.HEIC");
        std::fs::write(&src, FIXTURE).unwrap();
        let info = crate::imaging::probe::probe(src.to_str().unwrap());
        assert_eq!((info.format, info.width, info.height, info.error.as_deref()), (Some(crate::imaging::Codec::Heic), 32, 64, None));
        assert!(info.metadata.has_gps && info.metadata.has_icc && info.thumb.is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn batch_converts_heic_upright_once_and_original_becomes_jpeg() {
        use crate::imaging::{EncodeSettings, OutputFormat};
        // Keep Smaller Only: the JPEG is larger than this tiny HEIC, but a HEIC
        // can't be stripped in place, so the clean re-encode must be kept.
        let (dir, summary) = convert("photo.HEIC", EncodeSettings { format: OutputFormat::Original, ..Default::default() }, true);
        assert_eq!(summary.failed, 0, "{summary:?}");
        let out = std::fs::read(dir.join(crate::imaging::pipeline::DEFAULT_OUT_DIR).join("photo.jpg")).unwrap();
        let img = image::load_from_memory(&out).unwrap();
        assert_eq!(img.dimensions(), (32, 64), "rotated exactly once");
        let (top, bottom) = (rgb(&img, 16, 8), rgb(&img, 16, 56));
        assert!(top[0] > 200 && bottom[2] > 200, "top {top:?} bottom {bottom:?}");
        assert!(crate::imaging::metadata::read_exif(&out).is_none(), "Strip All leaves no EXIF");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn strip_gps_keeps_camera_drops_location() {
        use crate::imaging::{EncodeSettings, MetadataPolicy, OutputFormat};
        let s = EncodeSettings { format: OutputFormat::Webp, metadata: MetadataPolicy::StripGps, ..Default::default() };
        let (dir, summary) = convert("photo.heic", s, false);
        assert_eq!(summary.done, 1, "{summary:?}");
        let out = std::fs::read(dir.join(crate::imaging::pipeline::DEFAULT_OUT_DIR).join("photo.webp")).unwrap();
        let exif = crate::imaging::metadata::read_exif(&out).expect("EXIF kept");
        let get = |t| exif.get_field(t, exif::In::PRIMARY);
        assert!(get(exif::Tag::Make).is_some());
        assert!(get(exif::Tag::GPSLatitude).is_none());
        assert_eq!(get(exif::Tag::Orientation).and_then(|f| f.value.get_uint(0)), Some(1));
        let _ = std::fs::remove_dir_all(dir);
    }
}
