//! DNG (Adobe Digital Negative) raw decoding, pure Rust: `rawloader` reads the
//! sensor data and `imagepipe` develops it (demosaic, white balance, color
//! matrix, sRGB gamma) into an ordinary RGB image.
//!
//! rawloader can't read every DNG: Apple ProRAW, for one, stores 10-bit
//! lossless-JPEG tiles that its decoder rejects. For those, the full-size JPEG
//! preview the camera embeds is used instead (for ProRAW that is Apple's own
//! rendering, gain map and tone curve applied). A preview smaller than the
//! raw is never used, so a fallback can't silently shrink the image.
//!
//! Both paths return upright pixels: imagepipe applies the raw orientation
//! while developing, and previews are rotated here. Callers must not apply
//! the EXIF orientation again.

use std::io::Cursor;
use std::path::Path;

use image::{DynamicImage, RgbImage};
use imagepipe::{ImageSource, Pipeline};

pub fn is_dng(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("dng"))
}

fn decode(bytes: &[u8]) -> Result<rawloader::RawImage, String> {
    rawloader::decode(&mut Cursor::new(bytes)).map_err(|e| format!("DNG decode failed: {e}"))
}

/// Upright display dimensions (default crop applied, orientation honored).
fn display_dimensions(raw: &rawloader::RawImage) -> (u32, u32) {
    let [top, right, bottom, left] = raw.crops;
    let w = raw.width.saturating_sub(left + right) as u32;
    let h = raw.height.saturating_sub(top + bottom) as u32;
    let (transpose, _, _) = raw.orientation.to_flips();
    if transpose { (h, w) } else { (w, h) }
}

fn develop_raw(raw: rawloader::RawImage, max_edge: usize) -> Result<DynamicImage, String> {
    let mut pipeline = Pipeline::new_from_source(ImageSource::Raw(raw)).map_err(|e| format!("DNG develop failed: {e}"))?;
    // 0 = full resolution; a small cap demosaics at reduced size (fast thumbnails).
    pipeline.globals.settings.maxwidth = max_edge;
    pipeline.globals.settings.maxheight = max_edge;
    let out = pipeline.output_8bit(None).map_err(|e| format!("DNG develop failed: {e}"))?;
    RgbImage::from_raw(out.width as u32, out.height as u32, out.data)
        .map(DynamicImage::ImageRgb8)
        .ok_or_else(|| "DNG develop produced a malformed buffer".to_string())
}

/// Develop a DNG at full resolution (upright).
pub fn develop(bytes: &[u8]) -> Result<DynamicImage, String> {
    match decode(bytes) {
        Ok(raw) => develop_raw(raw, 0),
        Err(raw_err) => full_size_preview(bytes, &raw_err),
    }
}

/// Upright full-size dimensions plus a small upright preview (longest edge
/// ≤ `max_edge`), for queue rows without the cost of a full develop.
pub fn probe(bytes: &[u8], max_edge: usize) -> Result<((u32, u32), DynamicImage), String> {
    match decode(bytes) {
        Ok(raw) => {
            let dims = display_dimensions(&raw);
            Ok((dims, develop_raw(raw, max_edge)?))
        }
        Err(raw_err) => {
            let img = full_size_preview(bytes, &raw_err)?;
            let dims = (img.width(), img.height());
            Ok((dims, img.thumbnail(max_edge as u32, max_edge as u32)))
        }
    }
}

// ---------------------------------------------------------------------------
// Embedded JPEG preview fallback
// ---------------------------------------------------------------------------

/// One TIFF image directory, reduced to what picking a preview needs.
#[derive(Debug, Default, Clone)]
struct Ifd {
    subfile: u32,
    width: u32,
    height: u32,
    compression: u32,
    photometric: u32,
    data: Option<(usize, usize)>,
}

const PHOTOMETRIC_CFA: u32 = 32803;
const PHOTOMETRIC_LINEAR_RAW: u32 = 34892;

/// Every IFD of the main chain and their SubIFDs, plus IFD0's orientation.
fn read_ifds(b: &[u8]) -> Option<(Vec<Ifd>, u16)> {
    let le = match b.get(0..4)? {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return None,
    };
    let u16_at = |at: usize| b.get(at..at + 2).map(|s| if le { u16::from_le_bytes([s[0], s[1]]) } else { u16::from_be_bytes([s[0], s[1]]) });
    let u32_at = |at: usize| {
        b.get(at..at + 4).map(|s| {
            let a = [s[0], s[1], s[2], s[3]];
            if le { u32::from_le_bytes(a) } else { u32::from_be_bytes(a) }
        })
    };
    // First value of an entry (SHORT or LONG), and where its values live.
    let value = |entry: usize| -> Option<(u32, usize)> {
        let kind = u16_at(entry + 2)?;
        let count = u32_at(entry + 4)? as usize;
        let unit = match kind { 3 => 2, 4 | 13 => 4, _ => return None };
        let at = if unit * count <= 4 { entry + 8 } else { u32_at(entry + 8)? as usize };
        let first = if unit == 2 { u16_at(at)? as u32 } else { u32_at(at)? };
        Some((first, at))
    };

    let mut ifds = Vec::new();
    let mut orientation = 1;
    let mut queue: Vec<usize> = vec![u32_at(4)? as usize];
    let mut seen = std::collections::HashSet::new();
    let mut first = true;
    while let Some(off) = queue.pop() {
        if off == 0 || !seen.insert(off) || seen.len() > 64 {
            continue;
        }
        let Some(n) = u16_at(off) else { continue };
        let mut ifd = Ifd::default();
        let (mut strip, mut strip_len, mut jif, mut jif_len) = (None, None, None, None);
        for i in 0..n as usize {
            let e = off + 2 + i * 12;
            let Some(tag) = u16_at(e) else { break };
            let v = value(e);
            match tag {
                0x00FE => ifd.subfile = v.map_or(0, |v| v.0),
                0x0100 => ifd.width = v.map_or(0, |v| v.0),
                0x0101 => ifd.height = v.map_or(0, |v| v.0),
                0x0103 => ifd.compression = v.map_or(0, |v| v.0),
                0x0106 => ifd.photometric = v.map_or(0, |v| v.0),
                0x0111 => strip = v.map(|v| v.0 as usize),
                0x0117 => strip_len = v.map(|v| v.0 as usize),
                0x0201 => jif = v.map(|v| v.0 as usize),
                0x0202 => jif_len = v.map(|v| v.0 as usize),
                0x0112 if first => orientation = v.map_or(1, |v| v.0 as u16),
                0x014A => {
                    let count = u32_at(e + 4).unwrap_or(0) as usize;
                    if let Some((_, at)) = v {
                        queue.extend((0..count.min(16)).filter_map(|k| u32_at(at + k * 4)).map(|o| o as usize));
                    }
                }
                _ => {}
            }
        }
        ifd.data = match (jif, jif_len, strip, strip_len) {
            (Some(o), Some(l), _, _) | (_, _, Some(o), Some(l)) => Some((o, l)),
            _ => None,
        };
        if let Some(next) = u32_at(off + 2 + n as usize * 12) {
            queue.push(next as usize);
        }
        ifds.push(ifd);
        first = false;
    }
    Some((ifds, orientation))
}

/// The raw decoder's error, without rawloader's panic boilerplate.
fn clean_raw_error(err: &str) -> String {
    if err.contains("Caught a panic") {
        return "unsupported raw encoding".to_string();
    }
    err.trim_start_matches("DNG decode failed: ").replace("RawLoaderError: ", "").trim_matches('"').to_string()
}

/// The largest embedded baseline-JPEG preview, upright, if it is full size.
fn full_size_preview(bytes: &[u8], raw_err: &str) -> Result<DynamicImage, String> {
    let reason = clean_raw_error(raw_err);
    let (ifds, orientation) = read_ifds(bytes).ok_or_else(|| format!("DNG decode failed: {reason}"))?;
    let is_raw = |i: &Ifd| matches!(i.photometric, PHOTOMETRIC_CFA | PHOTOMETRIC_LINEAR_RAW);
    let main_edge = ifds.iter().filter(|i| i.subfile & 1 == 0 && is_raw(i)).map(|i| i.width.max(i.height)).max().unwrap_or(0);

    let mut previews: Vec<&Ifd> = ifds
        .iter()
        .filter(|i| !is_raw(i) && matches!(i.compression, 6 | 7) && i.data.is_some())
        .collect();
    previews.sort_by_key(|i| std::cmp::Reverse(i.width as u64 * i.height as u64));
    for p in previews {
        let (off, len) = p.data.unwrap();
        let Some(jpeg) = bytes.get(off..off.saturating_add(len)).filter(|d| d.starts_with(&[0xFF, 0xD8])) else { continue };
        let Ok(img) = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg) else { continue };
        // Never trade a raw for a noticeably smaller picture.
        if (img.width().max(img.height()) as u64) * 10 < main_edge as u64 * 9 {
            return Err(format!(
                "DNG decode failed: {reason}; the embedded preview is only {}×{}",
                img.width(),
                img.height()
            ));
        }
        return Ok(super::orientation::apply(img, orientation));
    }
    Err(format!("DNG decode failed: {reason}; no full-size embedded preview"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::imaging::pipeline::{run_batch, BatchItem, BatchRequest, Emit, DEFAULT_OUT_DIR};
    use crate::imaging::{Codec, Collision, EncodeSettings, OutputFormat};
    use image::GenericImageView;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    /// A minimal little-endian, uncompressed 16-bit RGGB DNG (W×H), left half
    /// bright and right half dark, with the given EXIF orientation.
    pub(crate) fn synthetic_dng(w: u32, h: u32, orientation: u16) -> Vec<u8> {
        // (tag, type, count, payload bytes) — sorted by tag as TIFF requires.
        let mut entries: Vec<(u16, u16, u32, Vec<u8>)> = Vec::new();
        let short = |v: u16| v.to_le_bytes().to_vec();
        let long = |v: u32| v.to_le_bytes().to_vec();
        let pixels: Vec<u8> = (0..h)
            .flat_map(|_| (0..w).flat_map(move |x| (if x < w / 2 { 60_000u16 } else { 2_000u16 }).to_le_bytes()))
            .collect();
        entries.push((0x00FE, 4, 1, long(0))); // NewSubFileType: full image
        entries.push((0x0100, 4, 1, long(w)));
        entries.push((0x0101, 4, 1, long(h)));
        entries.push((0x0102, 3, 1, short(16))); // BitsPerSample
        entries.push((0x0103, 3, 1, short(1))); // Compression: none
        entries.push((0x0106, 3, 1, short(32803))); // Photometric: CFA
        entries.push((0x010F, 2, 8, b"TestCam\0".to_vec()));
        entries.push((0x0110, 2, 5, b"DNG1\0".to_vec()));
        entries.push((0x0111, 4, 1, Vec::new())); // StripOffsets, patched below
        entries.push((0x0112, 3, 1, short(orientation)));
        entries.push((0x0115, 3, 1, short(1))); // SamplesPerPixel
        entries.push((0x0116, 4, 1, long(h))); // RowsPerStrip
        entries.push((0x0117, 4, 1, long(pixels.len() as u32)));
        entries.push((0x828D, 3, 2, [short(2), short(2)].concat())); // CFARepeatPatternDim
        entries.push((0x828E, 1, 4, vec![0, 1, 1, 2])); // CFAPattern: RGGB
        entries.push((0xC612, 1, 4, vec![1, 4, 0, 0])); // DNGVersion 1.4
        entries.push((0xC61D, 4, 1, long(65_535))); // WhiteLevel
        let one = [1u32.to_le_bytes(), 1u32.to_le_bytes()].concat();
        entries.push((0xC628, 5, 3, [one.clone(), one.clone(), one].concat())); // AsShotNeutral 1/1

        let ifd_len = 2 + entries.len() * 12 + 4;
        let mut extra_at = 8 + ifd_len; // out-of-line values follow the IFD
        let mut ifd = Vec::new();
        let mut extra = Vec::new();
        let total_extra: usize = entries.iter().map(|e| if e.3.len() > 4 { e.3.len() } else { 0 }).sum();
        let strip_offset = (8 + ifd_len + total_extra) as u32;
        ifd.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        for (tag, kind, count, mut data) in entries {
            if tag == 0x0111 {
                data = long(strip_offset);
            }
            ifd.extend_from_slice(&tag.to_le_bytes());
            ifd.extend_from_slice(&kind.to_le_bytes());
            ifd.extend_from_slice(&count.to_le_bytes());
            if data.len() <= 4 {
                data.resize(4, 0);
                ifd.extend_from_slice(&data);
            } else {
                ifd.extend_from_slice(&(extra_at as u32).to_le_bytes());
                extra_at += data.len();
                extra.extend_from_slice(&data);
            }
        }
        ifd.extend_from_slice(&0u32.to_le_bytes());
        [b"II*\0".to_vec(), 8u32.to_le_bytes().to_vec(), ifd, extra, pixels].concat()
    }

    /// A ProRAW-like DNG: IFD0 is a full-size baseline-JPEG preview (left half
    /// bright) with the given orientation; SubIFD0 is a raw image rawloader
    /// cannot decode (garbage lossless-JPEG data), like Apple's 10-bit tiles.
    pub(crate) fn dng_with_preview_only(w: u32, h: u32, orientation: u16) -> Vec<u8> {
        let img = image::RgbImage::from_fn(w, h, |x, _| if x < w / 2 { image::Rgb([230, 230, 230]) } else { image::Rgb([20, 20, 20]) });
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 95).encode_image(&img).unwrap();
        let junk = vec![0xFFu8, 0xD8, 0xFF, 0xC3, 0, 11, 10, 0, 16, 0, 16, 1, 0, 0x11, 0];

        let long = |v: u32| v.to_le_bytes().to_vec();
        let short = |v: u16| v.to_le_bytes().to_vec();
        let ifd0_n = 12usize;
        let sub_n = 12usize;
        let ifd0_at = 8usize;
        let sub_at = ifd0_at + 2 + ifd0_n * 12 + 4;
        let jpeg_at = sub_at + 2 + sub_n * 12 + 4;
        let junk_at = jpeg_at + jpeg.len();
        let ifd0: Vec<(u16, u16, u32, Vec<u8>)> = vec![
            (0x00FE, 4, 1, long(1)), // reduced-resolution preview flag
            (0x0100, 4, 1, long(w)),
            (0x0101, 4, 1, long(h)),
            (0x0102, 3, 1, short(8)),
            (0x0103, 3, 1, short(7)), // JPEG
            (0x0106, 3, 1, short(6)), // YCbCr
            (0x0111, 4, 1, long(jpeg_at as u32)),
            (0x0112, 3, 1, short(orientation)),
            (0x0115, 3, 1, short(3)),
            (0x0117, 4, 1, long(jpeg.len() as u32)),
            (0x014A, 4, 1, long(sub_at as u32)), // SubIFDs
            (0xC612, 1, 4, vec![1, 6, 0, 0]),
        ];
        let sub: Vec<(u16, u16, u32, Vec<u8>)> = vec![
            (0x00FE, 4, 1, long(0)), // main image
            (0x0100, 4, 1, long(w)),
            (0x0101, 4, 1, long(h)),
            (0x0102, 3, 1, short(10)),
            (0x0103, 3, 1, short(7)), // lossless JPEG (unreadable here)
            (0x0106, 3, 1, short(34892)), // LinearRaw
            (0x0111, 4, 1, long(junk_at as u32)),
            (0x0115, 3, 1, short(3)),
            (0x0116, 4, 1, long(h)),
            (0x0117, 4, 1, long(junk.len() as u32)),
            (0xC61A, 3, 1, short(0)),
            (0xC61D, 3, 1, short(1023)),
        ];
        let write_ifd = |entries: &[(u16, u16, u32, Vec<u8>)]| {
            let mut v = (entries.len() as u16).to_le_bytes().to_vec();
            for (tag, kind, count, data) in entries {
                let mut d = data.clone();
                d.resize(4, 0);
                v.extend_from_slice(&tag.to_le_bytes());
                v.extend_from_slice(&kind.to_le_bytes());
                v.extend_from_slice(&count.to_le_bytes());
                v.extend_from_slice(&d);
            }
            v.extend_from_slice(&0u32.to_le_bytes());
            v
        };
        [b"II*\0".to_vec(), long(ifd0_at as u32), write_ifd(&ifd0), write_ifd(&sub), jpeg, junk].concat()
    }

    #[test]
    fn falls_back_to_full_size_preview_when_raw_is_undecodable() {
        let bytes = dng_with_preview_only(64, 32, 6);
        // Orientation 6 applies to the (unrotated) preview: bright half on top.
        let img = develop(&bytes).unwrap();
        assert_eq!(img.dimensions(), (32, 64));
        assert!(luma(&img, 16, 8) > luma(&img, 16, 56) + 100);
        let ((w, h), thumb) = probe(&bytes, 112).unwrap();
        assert_eq!((w, h), (32, 64));
        assert!(thumb.width() < thumb.height());
    }

    #[test]
    fn refuses_a_small_preview_instead_of_silently_shrinking() {
        // Main raw claims 4× the preview's size: falling back would be lossy.
        let mut bytes = dng_with_preview_only(64, 32, 1);
        let needle = [0x00u8, 0x01, 4, 0, 1, 0, 0, 0, 64, 0, 0, 0];
        let positions: Vec<usize> = bytes.windows(12).enumerate().filter(|(_, w)| *w == needle).map(|(i, _)| i).collect();
        let sub_width = *positions.last().unwrap(); // SubIFD0's ImageWidth entry
        bytes[sub_width + 8] = 0; // 64 → 256 (0x0100 little-endian)
        bytes[sub_width + 9] = 1;
        let err = develop(&bytes).unwrap_err();
        assert!(err.contains("preview"), "{err}");
    }

    fn luma(img: &DynamicImage, x: u32, y: u32) -> u32 {
        let p = img.get_pixel(x, y).0;
        (p[0] as u32 + p[1] as u32 + p[2] as u32) / 3
    }

    #[test]
    fn develops_and_honors_raw_orientation() {
        let upright = develop(&synthetic_dng(32, 16, 1)).unwrap();
        assert_eq!(upright.dimensions(), (32, 16));
        assert!(luma(&upright, 4, 8) > luma(&upright, 28, 8) + 50, "left half is bright");

        // Orientation 6 = rotate 90° CW: the bright left half ends up on top.
        let rotated = develop(&synthetic_dng(32, 16, 6)).unwrap();
        assert_eq!(rotated.dimensions(), (16, 32));
        assert!(luma(&rotated, 8, 4) > luma(&rotated, 8, 28) + 50, "bright half on top");
    }

    #[test]
    fn probe_reports_upright_full_size_dimensions() {
        let ((w, h), preview) = probe(&synthetic_dng(32, 16, 6), 112).unwrap();
        assert_eq!((w, h), (16, 32));
        assert!(preview.width() <= 112 && preview.height() <= 112);
    }

    #[test]
    fn batch_converts_dng_once_rotated_and_original_becomes_jpeg() {
        let dir = std::env::temp_dir().join(format!("img-forge-test-dng-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("raw.DNG");
        std::fs::write(&src, synthetic_dng(32, 16, 6)).unwrap();

        let info = crate::imaging::probe::probe(src.to_str().unwrap());
        assert_eq!((info.format, info.width, info.height, info.error.as_deref()), (Some(Codec::Dng), 16, 32, None));

        let pool = rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap();
        let emit: Emit = Arc::new(|_, _| {});
        let req = BatchRequest {
            items: vec![BatchItem { id: "1".into(), path: src.to_string_lossy().into(), edit: Default::default(), out_dir: None }],
            settings: EncodeSettings { format: OutputFormat::Original, ..Default::default() },
            watermark_text: None,
            output_dir: None,
            template: "{name}".into(),
            collision: Collision::Rename,
            keep_smaller_only: true,
        };
        let summary = run_batch(req, Arc::new(AtomicBool::new(false)), &pool, emit).unwrap();
        assert_eq!(summary.done, 1, "{summary:?}");
        let out = std::fs::read(dir.join(DEFAULT_OUT_DIR).join("raw.jpg")).unwrap();
        let img = image::load_from_memory(&out).unwrap();
        // Rotated exactly once (not twice by EXIF baking on top of develop).
        assert_eq!(img.dimensions(), (16, 32));
        assert!(luma(&img, 8, 4) > luma(&img, 8, 28) + 50);
        let _ = std::fs::remove_dir_all(dir);
    }
}
