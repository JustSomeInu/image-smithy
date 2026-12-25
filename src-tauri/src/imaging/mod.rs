//! Pure-Rust imaging engine: probing, metadata, orientation, encoding and the
//! parallel batch pipeline. Nothing here shells out to external tools.

pub mod adjust;
pub mod duplicates;
pub mod edit;
pub mod encoder;
pub mod heic;
pub mod hide;
pub mod jxl;
pub mod metadata;
pub mod orientation;
pub mod pipeline;
pub mod probe;
pub mod raw;
pub mod straighten;
pub mod watermark;

use serde::{Deserialize, Serialize};

/// Extensions accepted when ingesting files and folders.
pub const SUPPORTED_EXTENSIONS: &[&str] =
    &["png", "jpg", "jpeg", "jfif", "webp", "gif", "bmp", "tif", "tiff", "ico", "dng", "heic", "jxl"];

pub fn is_supported(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| SUPPORTED_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum OutputFormat {
    #[default]
    Webp,
    Avif,
    Jpeg,
    Png,
    Jxl,
    /// Keep each file's own format.
    Original,
}

/// A concrete format an image is written in (after resolving `Original`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    Webp,
    Avif,
    Jpeg,
    Png,
    Gif,
    Bmp,
    Tiff,
    Ico,
    /// Adobe DNG raw: read-only (developed on decode, never written).
    Dng,
    /// HEIC (iPhone photos): read-only.
    Heic,
    /// JPEG XL.
    Jxl,
}

impl Codec {
    pub fn extension(self) -> &'static str {
        match self {
            Codec::Webp => "webp",
            Codec::Avif => "avif",
            Codec::Jpeg => "jpg",
            Codec::Png => "png",
            Codec::Gif => "gif",
            Codec::Bmp => "bmp",
            Codec::Tiff => "tiff",
            Codec::Ico => "ico",
            Codec::Dng => "dng",
            Codec::Heic => "heic",
            Codec::Jxl => "jxl",
        }
    }

    pub fn mime(self) -> &'static str {
        match self {
            Codec::Webp => "image/webp",
            Codec::Avif => "image/avif",
            Codec::Jpeg => "image/jpeg",
            Codec::Png => "image/png",
            Codec::Gif => "image/gif",
            Codec::Bmp => "image/bmp",
            Codec::Tiff => "image/tiff",
            Codec::Ico => "image/x-icon",
            Codec::Dng => "image/x-adobe-dng",
            Codec::Heic => "image/heic",
            Codec::Jxl => "image/jxl",
        }
    }

    pub fn from_image_format(f: image::ImageFormat) -> Option<Codec> {
        use image::ImageFormat as F;
        Some(match f {
            F::WebP => Codec::Webp,
            F::Avif => Codec::Avif,
            F::Jpeg => Codec::Jpeg,
            F::Png => Codec::Png,
            F::Gif => Codec::Gif,
            F::Bmp => Codec::Bmp,
            F::Tiff => Codec::Tiff,
            F::Ico => Codec::Ico,
            _ => return None,
        })
    }

    /// Formats every supported webview can show directly in an `<img>`.
    pub fn web_displayable(self) -> bool {
        !matches!(self, Codec::Tiff | Codec::Dng | Codec::Heic | Codec::Jxl)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Subsampling {
    #[serde(rename = "444")]
    S444,
    #[serde(rename = "422")]
    S422,
    #[default]
    #[serde(rename = "420")]
    S420,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ResampleFilter {
    #[default]
    Lanczos3,
    CatmullRom,
    Triangle,
    Nearest,
}

impl From<ResampleFilter> for image::imageops::FilterType {
    fn from(f: ResampleFilter) -> Self {
        use image::imageops::FilterType as F;
        match f {
            ResampleFilter::Lanczos3 => F::Lanczos3,
            ResampleFilter::CatmullRom => F::CatmullRom,
            ResampleFilter::Triangle => F::Triangle,
            ResampleFilter::Nearest => F::Nearest,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ResizeMode {
    /// Keep the original dimensions.
    #[default]
    Original,
    /// Cap the longest edge at `max_edge` (aspect ratio preserved).
    MaxEdge,
    /// Fit inside `width` × `height`; a 0 side is derived from the aspect ratio.
    Exact,
    /// Scale both sides by `scale_pct` percent.
    Scale,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ResizeSettings {
    pub mode: ResizeMode,
    pub max_edge: u32,
    pub width: u32,
    pub height: u32,
    pub scale_pct: f32,
    pub filter: ResampleFilter,
    pub allow_upscale: bool,
}

impl Default for ResizeSettings {
    fn default() -> Self {
        Self {
            mode: ResizeMode::Original,
            max_edge: 1920,
            width: 0,
            height: 0,
            scale_pct: 100.0,
            filter: ResampleFilter::Lanczos3,
            allow_upscale: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MetadataPolicy {
    /// Drop EXIF, GPS and XMP (the ICC profile follows `preserve_icc`).
    #[default]
    StripAll,
    /// Keep EXIF but scrub the GPS block.
    StripGps,
    /// Keep EXIF as-is (orientation is still normalized to 1 after baking).
    Keep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Collision {
    #[default]
    Rename,
    Skip,
    Overwrite,
}

/// Everything that decides how one image is encoded.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct EncodeSettings {
    pub format: OutputFormat,
    /// 1–100. Ignored by PNG, and by WebP and JPEG XL when `lossless`.
    pub quality: u8,
    /// Lossless where the codec supports it (WebP and JPEG XL lossless, JPEG q100 4:4:4,
    /// AVIF q100); PNG is always lossless.
    pub lossless: bool,
    /// Largest output wanted, in KB (1024 bytes); 0 = no limit. Lossy WebP,
    /// AVIF, JPEG and JPEG XL lower the quality per image, from `quality`, until it fits.
    pub target_kb: u32,
    /// AVIF speed: 1 slowest/smallest – 10 fastest.
    pub avif_speed: u8,
    pub avif_ten_bit: bool,
    pub jpeg_subsampling: Subsampling,
    pub jpeg_progressive: bool,
    /// oxipng preset 0 fast – 6 max.
    pub png_level: u8,
    pub metadata: MetadataPolicy,
    pub preserve_icc: bool,
    /// When false and the format is `Original` with no resize, edit, adjustment or watermark, pixels are not
    /// re-encoded: only metadata is rewritten (the "Metadata Strip Only" preset).
    pub reencode: bool,
    pub resize: ResizeSettings,
    pub watermark: watermark::WatermarkSettings,
    /// For every image without adjustments of its own (see `edit::Edit`).
    pub adjust: adjust::Adjust,
}

impl Default for EncodeSettings {
    fn default() -> Self {
        Self {
            format: OutputFormat::Webp,
            quality: 80,
            lossless: false,
            target_kb: 0,
            avif_speed: 6,
            avif_ten_bit: false,
            jpeg_subsampling: Subsampling::S420,
            jpeg_progressive: true,
            png_level: 2,
            metadata: MetadataPolicy::StripAll,
            preserve_icc: true,
            reencode: true,
            resize: ResizeSettings::default(),
            watermark: Default::default(),
            adjust: Default::default(),
        }
    }
}

impl EncodeSettings {
    pub fn clamped(mut self) -> Self {
        self.quality = self.quality.clamp(1, 100);
        self.target_kb = self.target_kb.min(1_048_576);
        self.avif_speed = self.avif_speed.clamp(1, 10);
        self.png_level = self.png_level.min(6);
        self.resize.max_edge = self.resize.max_edge.clamp(1, 65_535);
        self.resize.scale_pct = self.resize.scale_pct.clamp(1.0, 1000.0);
        self.watermark = self.watermark.clamped();
        self
    }
}
