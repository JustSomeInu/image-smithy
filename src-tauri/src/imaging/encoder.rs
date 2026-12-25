//! Pure-Rust encoders: WebP (libwebp, statically linked), AVIF (`ravif`),
//! JPEG (`jpeg-encoder`), PNG (`image` + `oxipng`), and `image`'s own
//! GIF / BMP / TIFF / ICO writers for "Original" output of those formats.

use std::io::Cursor;

use image::{DynamicImage, GenericImageView, ImageFormat, Rgba, RgbaImage};

use super::{Codec, EncodeSettings, OutputFormat, Subsampling};

/// The codec an image will be written with.
pub fn resolve_codec(format: OutputFormat, source: Codec) -> Codec {
    match format {
        OutputFormat::Webp => Codec::Webp,
        OutputFormat::Avif => Codec::Avif,
        OutputFormat::Jpeg => Codec::Jpeg,
        OutputFormat::Png => Codec::Png,
        OutputFormat::Jxl => Codec::Jxl,
        // DNG and HEIC can't be written, so their "original" is a full-quality JPEG.
        OutputFormat::Original if matches!(source, Codec::Dng | Codec::Heic) => Codec::Jpeg,
        // AVIF sources are never decoded (no pure-Rust AV1 decoder), so
        // `source` is one of the readable formats here.
        OutputFormat::Original => source,
    }
}

/// Encodes the pixels only. `preserve_icc` says that a profile fitting them
/// will be embedded afterwards, so a PNG must not switch to or from greyscale.
pub fn encode(img: &DynamicImage, codec: Codec, s: &EncodeSettings) -> Result<Vec<u8>, String> {
    match codec {
        Codec::Webp => encode_webp(img, s),
        Codec::Avif => encode_avif(img, s),
        Codec::Jpeg => encode_jpeg(img, s),
        Codec::Png => encode_png(img, s.png_level, s.preserve_icc),
        Codec::Gif => encode_with_image(&DynamicImage::ImageRgba8(img.to_rgba8()), ImageFormat::Gif),
        Codec::Bmp => encode_with_image(img, ImageFormat::Bmp),
        Codec::Tiff => encode_with_image(img, ImageFormat::Tiff),
        Codec::Ico => {
            // ICO entries are at most 256×256.
            let icon = if img.width() > 256 || img.height() > 256 { img.thumbnail(256, 256) } else { img.clone() };
            encode_with_image(&DynamicImage::ImageRgba8(icon.to_rgba8()), ImageFormat::Ico)
        }
        Codec::Dng => Err("DNG output is not supported".to_string()),
        Codec::Jxl => super::jxl::encode(img, s, None, None),
        Codec::Heic => Err("HEIC output is not supported".to_string()),
    }
}

fn encode_with_image(img: &DynamicImage, format: ImageFormat) -> Result<Vec<u8>, String> {
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, format).map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

fn encode_webp(img: &DynamicImage, s: &EncodeSettings) -> Result<Vec<u8>, String> {
    const WEBP_MAX: u32 = 16_383;
    let (w, h) = img.dimensions();
    if w > WEBP_MAX || h > WEBP_MAX {
        return Err(format!("WebP is limited to {WEBP_MAX}px per side ({w}×{h}); set a max size"));
    }
    let memory = if img.color().has_alpha() {
        let rgba = img.to_rgba8();
        let enc = webp::Encoder::from_rgba(rgba.as_raw(), w, h);
        if s.lossless { enc.encode_lossless() } else { enc.encode(s.quality as f32) }
    } else {
        let rgb = img.to_rgb8();
        let enc = webp::Encoder::from_rgb(rgb.as_raw(), w, h);
        if s.lossless { enc.encode_lossless() } else { enc.encode(s.quality as f32) }
    };
    Ok(memory.to_vec())
}

fn encode_avif(img: &DynamicImage, s: &EncodeSettings) -> Result<Vec<u8>, String> {
    use rgb::FromSlice;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let quality = if s.lossless { 100.0 } else { s.quality as f32 };
    let encoded = ravif::Encoder::new()
        .with_quality(quality)
        .with_alpha_quality(quality)
        .with_speed(s.avif_speed)
        .with_bit_depth(if s.avif_ten_bit { ravif::BitDepth::Ten } else { ravif::BitDepth::Eight })
        .with_alpha_color_mode(ravif::AlphaColorMode::UnassociatedClean)
        .encode_rgba(ravif::Img::new(rgba.as_raw().as_rgba(), w as usize, h as usize))
        .map_err(|e| format!("AVIF encode failed: {e}"))?;
    Ok(encoded.avif_file)
}

fn encode_jpeg(img: &DynamicImage, s: &EncodeSettings) -> Result<Vec<u8>, String> {
    let (w, h) = img.dimensions();
    let (Ok(w16), Ok(h16)) = (u16::try_from(w), u16::try_from(h)) else {
        return Err(format!("JPEG is limited to 65535px per side ({w}×{h})"));
    };
    // JPEG has no alpha: composite transparent pixels onto white instead of
    // letting their (often black) color channels show through.
    let rgb = if img.color().has_alpha() { flatten_on_white(&img.to_rgba8()) } else { img.to_rgb8() };
    let (quality, sampling) = if s.lossless {
        (100, jpeg_encoder::SamplingFactor::R_4_4_4)
    } else {
        let sampling = match s.jpeg_subsampling {
            Subsampling::S444 => jpeg_encoder::SamplingFactor::R_4_4_4,
            Subsampling::S422 => jpeg_encoder::SamplingFactor::R_4_2_2,
            Subsampling::S420 => jpeg_encoder::SamplingFactor::R_4_2_0,
        };
        (s.quality, sampling)
    };
    let mut out = Vec::new();
    let mut enc = jpeg_encoder::Encoder::new(&mut out, quality);
    enc.set_sampling_factor(sampling);
    enc.set_progressive(s.jpeg_progressive);
    enc.set_optimized_huffman_tables(true);
    enc.encode(rgb.as_raw(), w16, h16, jpeg_encoder::ColorType::Rgb)
        .map_err(|e| format!("JPEG encode failed: {e}"))?;
    Ok(out)
}

pub fn flatten_on_white(rgba: &RgbaImage) -> image::RgbImage {
    image::RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let Rgba([r, g, b, a]) = *rgba.get_pixel(x, y);
        let blend = |c: u8| ((c as u32 * a as u32 + 255 * (255 - a as u32) + 127) / 255) as u8;
        image::Rgb([blend(r), blend(g), blend(b)])
    })
}

fn encode_png(img: &DynamicImage, level: u8, keep_color_space: bool) -> Result<Vec<u8>, String> {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    let mut raw = Vec::new();
    img.write_with_encoder(PngEncoder::new_with_quality(&mut raw, CompressionType::Fast, FilterType::Adaptive))
        .map_err(|e| e.to_string())?;
    let mut opts = oxipng::Options::from_preset(level.min(6));
    // Metadata is re-embedded afterwards according to the user's policy.
    opts.strip = oxipng::StripChunks::Safe;
    // Greyscale can't carry an RGB profile, nor a palette a grey one.
    opts.grayscale_reduction = !keep_color_space;
    oxipng::optimize_from_memory(&raw, &opts).map_err(|e| format!("PNG optimization failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(alpha: bool) -> DynamicImage {
        let img = RgbaImage::from_fn(64, 48, |x, y| Rgba([(x * 4) as u8, (y * 5) as u8, 128, if alpha { (x * 4) as u8 } else { 255 }]));
        if alpha { DynamicImage::ImageRgba8(img) } else { DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(img).to_rgb8()) }
    }

    #[test]
    fn every_codec_round_trips_dimensions() {
        let s = EncodeSettings { avif_speed: 10, ..Default::default() };
        for codec in [Codec::Webp, Codec::Jpeg, Codec::Png, Codec::Gif, Codec::Bmp, Codec::Tiff] {
            for alpha in [false, true] {
                let bytes = encode(&gradient(alpha), codec, &s).unwrap_or_else(|e| panic!("{codec:?}: {e}"));
                let back = image::load_from_memory(&bytes).unwrap();
                assert_eq!(back.dimensions(), (64, 48), "{codec:?} alpha={alpha}");
            }
        }
        let avif = encode(&gradient(true), Codec::Avif, &s).unwrap();
        assert_eq!(&avif[4..12], b"ftypavif");
    }

    #[test]
    fn jpeg_subsampling_and_progressive() {
        for sub in [Subsampling::S444, Subsampling::S422, Subsampling::S420] {
            for progressive in [false, true] {
                let s = EncodeSettings { jpeg_subsampling: sub, jpeg_progressive: progressive, ..Default::default() };
                let bytes = encode(&gradient(false), Codec::Jpeg, &s).unwrap();
                // SOF2 marks a progressive frame, SOF0 a baseline one.
                let sof2 = bytes.windows(2).any(|w| w == [0xFF, 0xC2]);
                assert_eq!(sof2, progressive);
            }
        }
    }
}
