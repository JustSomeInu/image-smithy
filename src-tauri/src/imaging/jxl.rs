//! JPEG XL: read with `jxl-oxide`, written with `jixel`, both pure Rust.
//!
//! Unlike the other containers, a colour profile sits inside the pixel stream
//! and says how to decode it, so EXIF and ICC are handed to the encoder here
//! instead of being embedded afterwards.

use image::{DynamicImage, GenericImageView, ImageBuffer};
use jixel::{CodingTransform, EncodeConfig, Speed};
use jxl_oxide::{AllocTracker, AuxBoxData, EnumColourEncoding, FrameBufferSample, ImageStream, JxlImage, RenderingIntent};

use super::metadata::{self, SourceMeta};
use super::{EncodeSettings, MetadataPolicy};

const CONTAINER: [u8; 12] = [0, 0, 0, 12, b'J', b'X', b'L', b' ', 0x0D, 0x0A, 0x87, 0x0A];
const CODESTREAM: [u8; 2] = [0xFF, 0x0A];

/// Byte budget for one file's decoded buffers, like the one for HEIC.
const DECODE_BUDGET: usize = 2560 << 20;

pub fn is_jxl(bytes: &[u8]) -> bool {
    bytes.starts_with(&CONTAINER) || bytes.starts_with(&CODESTREAM)
}

pub struct Decoded {
    /// Upright: the format's own rotation is applied.
    pub image: DynamicImage,
    pub meta: SourceMeta,
    pub has_xmp: bool,
    /// The pixels were stored in their own colour space, as lossless files are.
    pub exact: bool,
}

fn guarded<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .map_err(|_| "malformed file".to_string())?
}

/// The picture, or the first one of an animation.
pub fn decode(bytes: &[u8]) -> Result<Decoded, String> {
    guarded(|| read(bytes)).map_err(|e| format!("JPEG XL decode failed: {e}"))
}

fn read(bytes: &[u8]) -> Result<Decoded, String> {
    let text = |e: Box<dyn std::error::Error + Send + Sync>| e.to_string();
    let mut jxl = JxlImage::builder().alloc_tracker(AllocTracker::with_limit(DECODE_BUDGET)).read(bytes).map_err(text)?;
    if jxl.pixel_format().has_black() {
        return Err("CMYK pictures are not supported".to_string());
    }
    // Nothing else here knows HDR, and its values would come out dark and grey.
    if jxl.hdr_type().is_some() {
        jxl.request_color_encoding(EnumColourEncoding::srgb(RenderingIntent::Relative));
    }
    let meta = SourceMeta {
        exif: match jxl.aux_boxes().first_exif() {
            Ok(AuxBoxData::Data(exif)) => Some(exif.payload().to_vec()),
            _ => None,
        },
        // sRGB is what everyone expects without a profile.
        icc: (jxl.rendered_cicp() != Some([1, 13, 0, 1])).then(|| jxl.rendered_icc()),
    };
    let depth = jxl.image_header().metadata.bit_depth.bits_per_sample();
    let render = jxl.render_frame(0).map_err(text)?;
    let mut stream = render.stream();
    let (w, h, n) = (stream.width(), stream.height(), stream.channels());
    use DynamicImage as D;
    let image = if depth <= 8 {
        let raw = samples::<u8>(&mut stream);
        match n {
            1 => ImageBuffer::from_raw(w, h, raw).map(D::ImageLuma8),
            2 => ImageBuffer::from_raw(w, h, raw).map(D::ImageLumaA8),
            3 => ImageBuffer::from_raw(w, h, raw).map(D::ImageRgb8),
            4 => ImageBuffer::from_raw(w, h, raw).map(D::ImageRgba8),
            _ => None,
        }
    } else {
        let raw = samples::<u16>(&mut stream);
        match n {
            1 => ImageBuffer::from_raw(w, h, raw).map(D::ImageLuma16),
            2 => ImageBuffer::from_raw(w, h, raw).map(D::ImageLumaA16),
            3 => ImageBuffer::from_raw(w, h, raw).map(D::ImageRgb16),
            4 => ImageBuffer::from_raw(w, h, raw).map(D::ImageRgba16),
            _ => None,
        }
    };
    let has_xmp = jxl.aux_boxes().first_xml().has_data();
    let exact = !jxl.image_header().metadata.xyb_encoded;
    Ok(Decoded { image: image.ok_or("unexpected pixel buffer")?, meta, has_xmp, exact })
}

fn samples<S: FrameBufferSample + Default + Clone>(stream: &mut ImageStream) -> Vec<S> {
    let mut buf = vec![S::default(); stream.width() as usize * stream.height() as usize * stream.channels() as usize];
    stream.write_to_buffer(&mut buf);
    buf
}

/// Encodes in the picture's own bit depth. `icc` must fit its colour space.
pub fn encode(img: &DynamicImage, s: &EncodeSettings, exif: Option<Vec<u8>>, icc: Option<Vec<u8>>) -> Result<Vec<u8>, String> {
    let mut config = EncodeConfig::default().with_quality(s.quality as f32).with_lossless(s.lossless).with_speed(Speed::Fast);
    if let Some(exif) = exif {
        config = config.with_exif(exif);
    }
    if let Some(icc) = icc {
        // The usual coding would take the values for sRGB. This one keeps them as they are.
        config = config.with_icc_profile(icc).with_coding_transform(CodingTransform::YCbCr);
    }
    let (w, h) = (img.width() as usize, img.height() as usize);
    use DynamicImage as D;
    let result = match img {
        D::ImageLuma8(i) => jixel::encode_image_gray(i.as_raw(), w, h, &config),
        D::ImageRgb8(i) => jixel::encode_image(i.as_raw(), w, h, &config),
        D::ImageRgba8(i) => jixel::encode_image_with_alpha(i.as_raw(), w, h, &config),
        D::ImageLuma16(i) => jixel::encode_image_gray_16bit(i.as_raw(), w, h, &config),
        D::ImageLumaA8(_) => jixel::encode_image_with_alpha(img.to_rgba8().as_raw(), w, h, &config),
        D::ImageLumaA16(_) | D::ImageRgba16(_) | D::ImageRgba32F(_) => jixel::encode_image_with_alpha_16bit(img.to_rgba16().as_raw(), w, h, &config),
        _ => jixel::encode_image_16bit(img.to_rgb16().as_raw(), w, h, &config),
    };
    result.map_err(|e| format!("JPEG XL encode failed: {e}"))
}

/// The encoder is young: read back what it wrote before anyone relies on it.
pub fn verify(bytes: &[u8], img: &DynamicImage, lossless: bool) -> Result<(), String> {
    let wrong = || "JPEG XL encode failed: the result does not match the picture".to_string();
    let back = decode(bytes)?.image;
    if back.dimensions() != img.dimensions() {
        return Err(wrong());
    }
    let (w, h) = img.dimensions();
    let step = ((w as f64 * h as f64) / 250_000.0).sqrt().ceil().max(1.0) as usize;
    let (mut off, mut count) = (0u64, 0u64);
    for y in (0..h).step_by(step) {
        for x in (0..w).step_by(step) {
            let (a, b) = (img.get_pixel(x, y).0, back.get_pixel(x, y).0);
            // Colours nobody can see may change.
            let differ = if a[3] == 0 { b[3] as u64 } else { a.iter().zip(b).map(|(a, b)| a.abs_diff(b) as u64).sum() };
            off += differ;
            count += 4;
        }
    }
    let limit = if lossless { 0 } else { count * 16 };
    if off > limit { Err(wrong()) } else { Ok(()) }
}

// ---------------------------------------------------------------------------
// Container
// ---------------------------------------------------------------------------

/// The boxes of a container as (type, whole box), or `None` when it is damaged.
fn boxes(bytes: &[u8]) -> Option<Vec<([u8; 4], Vec<u8>)>> {
    let mut out = Vec::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        let kind: [u8; 4] = rest.get(4..8)?.try_into().ok()?;
        let size = u32::from_be_bytes(rest.get(0..4)?.try_into().ok()?) as u64;
        let size = match size {
            0 => rest.len() as u64,
            1 => u64::from_be_bytes(rest.get(8..16)?.try_into().ok()?),
            n => n,
        };
        let size = usize::try_from(size).ok().filter(|s| *s >= 8)?;
        let mut whole = rest.get(..size)?.to_vec();
        // "Up to the end of the file" stops being true when a box follows.
        if whole[..4] == [0; 4] {
            whole[..4].copy_from_slice(&u32::try_from(size).ok()?.to_be_bytes());
        }
        out.push((kind, whole));
        rest = &rest[size..];
    }
    Some(out)
}

/// Rewrites the metadata without touching the pixels. `None` when that is not
/// possible: a damaged container, or a profile that is to go but sits in the
/// pixel stream.
pub fn strip(bytes: &[u8], src: &SourceMeta, policy: MetadataPolicy, preserve_icc: bool) -> Option<Vec<u8>> {
    if !preserve_icc && src.icc.is_some() {
        return None;
    }
    if policy == MetadataPolicy::Keep || !bytes.starts_with(&CONTAINER) {
        return Some(bytes.to_vec());
    }
    // Only what is needed to show the picture. Among the rest are EXIF, XMP, both of them
    // compressed, provenance records, and the headers of the JPEG it was made from.
    const PICTURE: [&[u8; 4]; 7] = [b"JXL ", b"ftyp", b"jxll", b"jxli", b"jxlc", b"jxlp", b"jhgm"];
    let mut out: Vec<u8> = boxes(bytes)?.into_iter().filter(|(kind, _)| PICTURE.contains(&kind)).flat_map(|(_, whole)| whole).collect();
    if let Some(exif) = src.exif.clone().filter(|_| policy == MetadataPolicy::StripGps) {
        let exif = metadata::without_gps(exif);
        out.extend_from_slice(&u32::try_from(exif.len() + 12).ok()?.to_be_bytes());
        out.extend_from_slice(b"Exif\0\0\0\0");
        out.extend_from_slice(&exif);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imaging::pipeline::tests::exif_with;
    use image::{Luma, Rgb, Rgba};

    fn photo(w: u32, h: u32) -> DynamicImage {
        DynamicImage::ImageRgb8(ImageBuffer::from_fn(w, h, |x, y| {
            let v = 128.0 + 90.0 * (x as f32 / 17.0).sin() * (y as f32 / 13.0).cos();
            Rgb([v as u8, (v * 0.8) as u8 + ((x * 7 + y * 3) % 5) as u8, 255 - v as u8])
        }))
    }

    fn settings(quality: u8, lossless: bool) -> EncodeSettings {
        EncodeSettings { quality, lossless, ..Default::default() }
    }

    #[test]
    fn lossless_keeps_every_kind_of_pixel() {
        let deep = |x: u32, y: u32| (x * 997 + y * 313) as u16;
        for img in [
            photo(70, 50),
            DynamicImage::ImageRgba8(ImageBuffer::from_fn(33, 20, |x, y| Rgba([x as u8 * 7, y as u8 * 9, 40, 100 + x as u8]))),
            DynamicImage::ImageLuma8(ImageBuffer::from_fn(33, 20, |x, y| Luma([(x * y) as u8]))),
            DynamicImage::ImageRgb16(ImageBuffer::from_fn(40, 30, |x, y| Rgb([deep(x, y), deep(y, x), 7]))),
            DynamicImage::ImageRgba16(ImageBuffer::from_fn(40, 30, |x, y| Rgba([deep(x, y), deep(y, x), 7, 60_000]))),
            DynamicImage::ImageLuma16(ImageBuffer::from_fn(40, 30, |x, y| Luma([deep(x, y)]))),
        ] {
            let bytes = encode(&img, &settings(80, true), None, None).unwrap();
            let back = decode(&bytes).unwrap();
            assert_eq!(back.image.to_rgba16(), img.to_rgba16(), "{:?}", img.color());
            assert!(back.exact && back.meta.icc.is_none());
            verify(&bytes, &img, true).unwrap();
        }
    }

    #[test]
    fn quality_trades_size_for_likeness_and_mistakes_are_noticed() {
        let img = photo(256, 192);
        let [low, high] = [30, 92].map(|q| encode(&img, &settings(q, false), None, None).unwrap());
        assert!(low.len() < high.len());
        verify(&low, &img, false).unwrap();
        assert!(!decode(&high).unwrap().exact);
        assert!(verify(&high, &img, true).is_err());
        assert!(verify(&high, &img.fliph(), false).is_err());
        assert!(verify(&high, &photo(256, 191), false).is_err());
        assert!(verify(&high[..high.len() / 3], &img, false).is_err());
    }

    /// The profile inside `jxl-oxide` for another colour space than sRGB.
    fn p3() -> Vec<u8> {
        let mut jxl = JxlImage::builder().read(&*encode(&photo(8, 8), &settings(80, true), None, None).unwrap()).unwrap();
        let mut p3 = EnumColourEncoding::srgb(RenderingIntent::Relative);
        p3.primaries = jxl_oxide::color::Primaries::P3;
        jxl.request_color_encoding(p3);
        jxl.rendered_icc()
    }

    #[test]
    fn colour_profiles_travel_with_unchanged_colours() {
        let img = photo(200, 150);
        for lossless in [true, false] {
            let bytes = encode(&img, &settings(90, lossless), None, Some(p3())).unwrap();
            let back = decode(&bytes).unwrap();
            assert_eq!(back.meta.icc.as_deref(), Some(&p3()[..]));
            verify(&bytes, &img, lossless).unwrap();
            let (a, b) = (img.to_rgb8(), back.image.to_rgb8());
            let off: u32 = a.as_raw().iter().zip(b.as_raw()).map(|(a, b)| a.abs_diff(*b) as u32).sum();
            assert!(off < a.as_raw().len() as u32 * 4, "lossless {lossless}: off by {off}");
        }
    }

    #[test]
    fn stripping_leaves_the_pixels_and_removes_everything_else() {
        let img = photo(64, 48);
        let mut bytes = encode(&img, &settings(80, false), Some(exif_with(6)), None).unwrap();
        let add = |bytes: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]| {
            bytes.extend_from_slice(&(body.len() as u32 + 8).to_be_bytes());
            bytes.extend_from_slice(kind);
            bytes.extend_from_slice(body);
        };
        add(&mut bytes, b"xml ", b"<x:xmpmeta>secret</x:xmpmeta>");
        let src = decode(&bytes).unwrap();
        for kind in [b"brob", b"jbrd", b"what"] {
            add(&mut bytes, kind, b"more secrets");
        }
        let has = |b: &[u8], n: &[u8]| b.windows(n.len()).any(|w| w == n);
        assert!(src.has_xmp && src.meta.exif.is_some());

        let clean = strip(&bytes, &src.meta, MetadataPolicy::StripAll, true).unwrap();
        for n in [&b"Exif"[..], b"xml ", b"brob", b"jbrd", b"what", b"secret"] {
            assert!(!has(&clean, n));
        }
        let back = decode(&clean).unwrap();
        assert!(back.image == src.image && back.meta.exif.is_none() && !back.has_xmp);

        let no_gps = decode(&strip(&bytes, &src.meta, MetadataPolicy::StripGps, true).unwrap()).unwrap();
        let exif = exif::Reader::new().read_raw(no_gps.meta.exif.unwrap()).unwrap();
        assert!(exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY).is_some());
        assert!(exif.get_field(exif::Tag::GPSLatitude, exif::In::PRIMARY).is_none());
        assert_eq!(strip(&bytes, &src.meta, MetadataPolicy::Keep, true).unwrap(), bytes);

        assert!(strip(&bytes, &SourceMeta { icc: Some(vec![1]), exif: None }, MetadataPolicy::StripAll, false).is_none());
        assert!(strip(&bytes[..bytes.len() - 3], &src.meta, MetadataPolicy::StripAll, true).is_none(), "damaged");
    }

    #[test]
    fn broken_files_are_errors() {
        assert!(decode(&CODESTREAM).is_err());
        assert!(decode(&[&CONTAINER[..], &[9; 60]].concat()).is_err());
        assert!(is_jxl(&CONTAINER) && !is_jxl(b"\x89PNG"));
    }
}
