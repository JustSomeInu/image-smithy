//! Reading, scrubbing and re-embedding EXIF / GPS / XMP / ICC metadata.
//!
//! EXIF is always handled as a raw TIFF payload (no `Exif\0\0` prefix), which
//! is what both `img-parts` and `ravif` expect. GPS scrubbing and orientation
//! normalization patch that payload in place, so no tag is ever re-serialized.

use std::io::Cursor;

use bytes::Bytes;
use exif::{In, Tag};
use img_parts::{DynImage, ImageEXIF, ImageICC};
use serde::Serialize;

use super::{Codec, MetadataPolicy};

/// Metadata found in a source file, shown in the queue badges and inspector.
#[derive(Debug, Clone, Default, Serialize)]
pub struct MetadataInfo {
    pub has_exif: bool,
    pub has_gps: bool,
    pub has_xmp: bool,
    pub has_icc: bool,
    pub icc_name: Option<String>,
    pub orientation: u16,
    pub camera: Option<String>,
    pub lens: Option<String>,
    pub software: Option<String>,
    pub taken_at: Option<String>,
    /// Decimal degrees `[lat, lon]`.
    pub gps: Option<[f64; 2]>,
    /// Every readable EXIF tag, `[name, value]`, for the inspector.
    pub tags: Vec<[String; 2]>,
}

/// The raw blocks carried from a source to its output.
#[derive(Debug, Clone, Default)]
pub struct SourceMeta {
    pub exif: Option<Vec<u8>>,
    pub icc: Option<Vec<u8>>,
}

pub fn read_exif(bytes: &[u8]) -> Option<exif::Exif> {
    exif::Reader::new().read_from_container(&mut Cursor::new(bytes)).ok()
}

/// Raw EXIF + ICC of a file, for carrying over to the encoded output.
pub fn source_meta(bytes: &[u8], exif: Option<&exif::Exif>) -> SourceMeta {
    let icc = DynImage::from_bytes(Bytes::copy_from_slice(bytes))
        .ok()
        .flatten()
        .and_then(|img| img.icc_profile())
        .map(|b| b.to_vec());
    SourceMeta { exif: exif.map(|e| e.buf().to_vec()), icc }
}

pub fn inspect(bytes: &[u8], exif: Option<&exif::Exif>, icc: Option<&[u8]>) -> MetadataInfo {
    let mut info = MetadataInfo {
        has_xmp: has_xmp(bytes),
        has_icc: icc.is_some(),
        icc_name: icc.and_then(icc_description),
        orientation: 1,
        ..Default::default()
    };
    let Some(exif) = exif else { return info };
    info.has_exif = exif.fields().len() > 0;

    let text = |tag: Tag| {
        exif.get_field(tag, In::PRIMARY)
            .map(|f| f.display_value().to_string().trim_matches('"').trim().to_string())
            .filter(|s| !s.is_empty())
    };
    info.orientation = exif
        .get_field(Tag::Orientation, In::PRIMARY)
        .and_then(|f| f.value.get_uint(0))
        .map(|v| v as u16)
        .filter(|v| (1..=8).contains(v))
        .unwrap_or(1);
    info.camera = match (text(Tag::Make), text(Tag::Model)) {
        (Some(make), Some(model)) if model.starts_with(&make) => Some(model),
        (Some(make), Some(model)) => Some(format!("{make} {model}")),
        (a, b) => a.or(b),
    };
    info.lens = text(Tag::LensModel);
    info.software = text(Tag::Software);
    info.taken_at = text(Tag::DateTimeOriginal).or_else(|| text(Tag::DateTime));
    info.has_gps = exif.fields().any(|f| f.ifd_num == In::PRIMARY && f.tag.context() == exif::Context::Gps);
    info.gps = gps_decimal(exif);
    info.tags = exif
        .fields()
        .filter(|f| f.ifd_num == In::PRIMARY)
        .filter(|f| !matches!(f.tag, Tag::ExifIFDPointer | Tag::GPSInfoIFDPointer | Tag::InteropIFDPointer))
        .filter(|f| f.tag.to_string().len() < 40 && !matches!(f.value, exif::Value::Undefined(ref v, _) if v.len() > 64))
        .map(|f| {
            let mut value = f.display_value().with_unit(exif).to_string();
            if value.len() > 120 {
                value.truncate(117);
                value.push('…');
            }
            [f.tag.to_string(), value]
        })
        .collect();
    info
}

fn gps_decimal(exif: &exif::Exif) -> Option<[f64; 2]> {
    let coord = |tag: Tag, reference: Tag, negative: &str| -> Option<f64> {
        let field = exif.get_field(tag, In::PRIMARY)?;
        let exif::Value::Rational(ref parts) = field.value else { return None };
        if parts.len() < 3 {
            return None;
        }
        let deg = parts[0].to_f64() + parts[1].to_f64() / 60.0 + parts[2].to_f64() / 3600.0;
        let sign = exif
            .get_field(reference, In::PRIMARY)
            .map(|f| f.display_value().to_string())
            .filter(|r| r.contains(negative))
            .map_or(1.0, |_| -1.0);
        deg.is_finite().then_some(deg * sign)
    };
    Some([
        coord(Tag::GPSLatitude, Tag::GPSLatitudeRef, "S")?,
        coord(Tag::GPSLongitude, Tag::GPSLongitudeRef, "W")?,
    ])
}

fn has_xmp(bytes: &[u8]) -> bool {
    const NEEDLES: [&[u8]; 3] = [b"http://ns.adobe.com/xap/1.0/", b"XML:com.adobe.xmp", b"<x:xmpmeta"];
    // XMP sits in the header area of every container we read; skip pixel data.
    let head = &bytes[..bytes.len().min(512 * 1024)];
    NEEDLES.iter().any(|n| head.windows(n.len()).any(|w| w == *n))
}

/// Human-readable profile name from the ICC `desc` tag (v2 `desc` or v4 `mluc`).
pub fn icc_description(icc: &[u8]) -> Option<String> {
    let be32 = |at: usize| icc.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let count = be32(128)?;
    for i in 0..count.min(64) {
        let entry = 132 + i * 12;
        if icc.get(entry..entry + 4)? != b"desc" {
            continue;
        }
        let (off, size) = (be32(entry + 4)?, be32(entry + 8)?);
        let data = icc.get(off..off.checked_add(size)?)?;
        let text = match data.get(0..4)? {
            b"desc" => {
                let len = u32::from_be_bytes(data.get(8..12)?.try_into().ok()?) as usize;
                let raw = data.get(12..12 + len.min(data.len().saturating_sub(12)))?;
                String::from_utf8_lossy(raw).trim_end_matches('\0').to_string()
            }
            b"mluc" => {
                let rec_len = u32::from_be_bytes(data.get(20..24)?.try_into().ok()?) as usize;
                let rec_off = u32::from_be_bytes(data.get(24..28)?.try_into().ok()?) as usize;
                let raw = data.get(rec_off..rec_off.checked_add(rec_len)?)?;
                let units: Vec<u16> = raw.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect();
                String::from_utf16_lossy(&units).trim_end_matches('\0').to_string()
            }
            _ => return None,
        };
        let text = text.trim().to_string();
        return (!text.is_empty()).then_some(text);
    }
    None
}

// ---------------------------------------------------------------------------
// In-place TIFF patching
// ---------------------------------------------------------------------------

const TAG_ORIENTATION: u16 = 0x0112;
const TAG_GPS_IFD: u16 = 0x8825;

/// Bounds-checked view over a raw TIFF/EXIF payload.
struct Tiff<'a> {
    buf: &'a mut [u8],
    le: bool,
}

impl<'a> Tiff<'a> {
    fn new(buf: &'a mut [u8]) -> Option<Self> {
        let le = match buf.get(0..4)? {
            b"II*\0" => true,
            b"MM\0*" => false,
            _ => return None,
        };
        Some(Self { buf, le })
    }

    fn u16(&self, at: usize) -> Option<u16> {
        let b: [u8; 2] = self.buf.get(at..at + 2)?.try_into().ok()?;
        Some(if self.le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    }

    fn u32(&self, at: usize) -> Option<u32> {
        let b: [u8; 4] = self.buf.get(at..at + 4)?.try_into().ok()?;
        Some(if self.le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    }

    fn put_u16(&mut self, at: usize, v: u16) -> Option<()> {
        let bytes = if self.le { v.to_le_bytes() } else { v.to_be_bytes() };
        self.buf.get_mut(at..at + 2)?.copy_from_slice(&bytes);
        Some(())
    }

    /// Byte offset of the 12-byte entry for `tag` in the IFD at `ifd`.
    fn find(&self, ifd: usize, tag: u16) -> Option<usize> {
        let count = self.u16(ifd)? as usize;
        (0..count).map(|i| ifd + 2 + i * 12).find(|&e| self.u16(e) == Some(tag))
    }

    fn ifd0(&self) -> Option<usize> {
        self.u32(4).map(|v| v as usize)
    }

    fn set_orientation_normal(&mut self) -> Option<()> {
        let entry = self.find(self.ifd0()?, TAG_ORIENTATION)?;
        self.put_u16(entry + 8, 1)
    }

    /// Zero every GPS value (inline and out-of-line) and empty the GPS IFD, so
    /// the coordinates are gone from the bytes rather than merely unlinked.
    fn scrub_gps(&mut self) -> Option<()> {
        let pointer = self.find(self.ifd0()?, TAG_GPS_IFD)?;
        let gps = self.u32(pointer + 8)? as usize;
        let count = self.u16(gps)? as usize;
        for i in 0..count {
            let entry = gps + 2 + i * 12;
            let kind = self.u16(entry + 2)?;
            let n = self.u32(entry + 4)? as usize;
            let unit = match kind {
                1 | 2 | 6 | 7 => 1,
                3 | 8 => 2,
                4 | 9 | 11 => 4,
                5 | 10 | 12 => 8,
                _ => 0,
            };
            let size = unit * n;
            if size > 4 {
                let off = self.u32(entry + 8)? as usize;
                if let Some(data) = self.buf.get_mut(off..off.saturating_add(size)) {
                    data.fill(0);
                }
            }
            self.buf.get_mut(entry..entry + 12)?.fill(0);
        }
        self.put_u16(gps, 0)
    }
}

/// A minimal EXIF block carrying only an Orientation tag.
fn orientation_only_exif(orientation: u16) -> Vec<u8> {
    let mut v = b"MM\0*\0\0\0\x08".to_vec();
    v.extend_from_slice(&1u16.to_be_bytes()); // one entry
    v.extend_from_slice(&TAG_ORIENTATION.to_be_bytes());
    v.extend_from_slice(&3u16.to_be_bytes()); // SHORT
    v.extend_from_slice(&1u32.to_be_bytes());
    v.extend_from_slice(&orientation.to_be_bytes());
    v.extend_from_slice(&[0, 0]);
    v.extend_from_slice(&0u32.to_be_bytes()); // no next IFD
    v
}

/// Tags describing the picture and its camera, kept by [`exif_without_images`].
/// The rest of IFD0 locates pixel data or holds whole Photoshop / XMP blocks,
/// which can carry previews of their own.
const DESCRIPTIVE_TIFF_TAGS: [Tag; 12] = [
    Tag::ImageDescription,
    Tag::Make,
    Tag::Model,
    Tag::Orientation,
    Tag::XResolution,
    Tag::YResolution,
    Tag::ResolutionUnit,
    Tag::Software,
    Tag::DateTime,
    Tag::Artist,
    Tag::Copyright,
    Tag(exif::Context::Tiff, 0x013C), // HostComputer
];

/// `exif` rewritten without any picture in it: no thumbnail, no maker note
/// (cameras store previews there) and no TIFF / DNG image data.
fn exif_without_images(exif: &[u8]) -> Option<Vec<u8>> {
    let little_endian = exif.starts_with(b"II");
    let parsed = exif::Reader::new().read_raw(exif.to_vec()).ok()?;
    let mut writer = exif::experimental::Writer::new();
    let mut any = false;
    for field in parsed.fields().filter(|f| f.ifd_num == In::PRIMARY) {
        let keep = match field.tag.context() {
            exif::Context::Tiff => DESCRIPTIVE_TIFF_TAGS.contains(&field.tag),
            _ => field.tag != Tag::MakerNote,
        };
        if keep {
            writer.push_field(field);
            any = true;
        }
    }
    let mut out = Cursor::new(Vec::new());
    any.then(|| writer.write(&mut out, little_endian).ok())??;
    Some(out.into_inner())
}

/// The EXIF block to embed in a re-encoded file whose pixels are already
/// upright: orientation is forced to 1, GPS scrubbed if requested. With
/// `drop_images`, embedded previews and pixel data are left out.
pub fn exif_for_output(src: &SourceMeta, policy: MetadataPolicy, drop_images: bool) -> Option<Vec<u8>> {
    if policy == MetadataPolicy::StripAll {
        return None;
    }
    let mut exif = src.exif.clone()?;
    if drop_images {
        exif = exif_without_images(&exif)?;
    }
    if let Some(mut tiff) = Tiff::new(&mut exif) {
        let _ = tiff.set_orientation_normal();
        if policy == MetadataPolicy::StripGps {
            let _ = tiff.scrub_gps();
        }
        Some(exif)
    } else {
        None
    }
}

/// Whether an ICC profile describes pixels like these: greyscale or RGB.
/// Nothing is written as CMYK or Lab, so those profiles never fit.
pub fn icc_matches(icc: &[u8], gray: bool) -> bool {
    icc.get(16..20) == Some(if gray { b"GRAY" } else { b"RGB " })
}

/// Only PNGs are ever written as greyscale: IHDR colour type 0, or 4 with alpha.
fn is_gray(encoded: &[u8], codec: Codec) -> bool {
    codec == Codec::Png && matches!(encoded.get(25), Some(0 | 4))
}

/// Embed EXIF / ICC into an encoded JPEG, PNG or WebP. Other containers are
/// returned unchanged (their encoders already wrote no metadata). A profile
/// for another colour space than the encoded pixels' is left out.
pub fn embed(encoded: Vec<u8>, codec: Codec, exif: Option<Vec<u8>>, icc: Option<Vec<u8>>) -> Vec<u8> {
    let icc = icc.filter(|icc| icc_matches(icc, is_gray(&encoded, codec)));
    if exif.is_none() && icc.is_none() {
        return encoded;
    }
    if !matches!(codec, Codec::Jpeg | Codec::Png | Codec::Webp) {
        return encoded;
    }
    match DynImage::from_bytes(Bytes::from(encoded.clone())) {
        Ok(Some(mut img)) => {
            img.set_exif(exif.map(Bytes::from));
            img.set_icc_profile(icc.map(Bytes::from));
            let mut out = Vec::with_capacity(encoded.len() + 4096);
            match img.encoder().write_to(&mut out) {
                Ok(_) => out,
                Err(_) => encoded,
            }
        }
        _ => encoded,
    }
}

/// An EXIF block with its GPS values zeroed.
pub fn without_gps(mut exif: Vec<u8>) -> Vec<u8> {
    if let Some(mut tiff) = Tiff::new(&mut exif) {
        let _ = tiff.scrub_gps();
    }
    exif
}

/// Rewrite a JPEG / PNG / WebP / JPEG XL's metadata without touching its pixels.
/// Returns `None` for containers that need a re-encode instead.
///
/// Because the pixels are not rotated here, a non-1 orientation is kept: with
/// `StripAll` the EXIF block is replaced by one holding only the orientation.
pub fn strip_in_place(bytes: &[u8], src: &SourceMeta, orientation: u16, policy: MetadataPolicy, preserve_icc: bool) -> Option<Vec<u8>> {
    if super::jxl::is_jxl(bytes) {
        return super::jxl::strip(bytes, src, policy, preserve_icc);
    }
    let mut img = DynImage::from_bytes(Bytes::copy_from_slice(bytes)).ok()??;
    let exif = match policy {
        MetadataPolicy::Keep => src.exif.clone(),
        MetadataPolicy::StripGps => src.exif.clone().map(without_gps),
        MetadataPolicy::StripAll => (orientation != 1).then(|| orientation_only_exif(orientation)),
    };
    // Remove chunks first: set_exif / set_icc_profile recompute WebP's VP8X flags.
    if policy != MetadataPolicy::Keep {
        strip_xmp_and_text(&mut img);
    }
    img.set_exif(exif.map(Bytes::from));
    if !preserve_icc {
        img.set_icc_profile(None);
    }
    let mut out = Vec::with_capacity(bytes.len());
    img.encoder().write_to(&mut out).ok()?;
    Some(out)
}

pub fn is_lossless_webp(bytes: &[u8]) -> bool {
    match DynImage::from_bytes(Bytes::copy_from_slice(bytes)) {
        Ok(Some(DynImage::WebP(webp))) => webp.has_chunk(*b"VP8L"),
        _ => false,
    }
}

/// Drop XMP, IPTC, comments and textual chunks, which can also carry location
/// and identity data.
fn strip_xmp_and_text(img: &mut DynImage) {
    match img {
        DynImage::Jpeg(jpeg) => {
            jpeg.segments_mut().retain(|s| {
                let m = s.marker();
                let xmp = m == img_parts::jpeg::markers::APP1 && s.contents().starts_with(b"http://ns.adobe.com/");
                !(xmp || m == img_parts::jpeg::markers::APP13 || m == img_parts::jpeg::markers::COM)
            });
        }
        DynImage::Png(png) => {
            for kind in [*b"iTXt", *b"tEXt", *b"zTXt", *b"tIME"] {
                png.remove_chunks_by_type(kind);
            }
        }
        DynImage::WebP(webp) => {
            webp.chunks_mut().retain(|c| &c.id() != b"XMP ");
        }
    }
}
