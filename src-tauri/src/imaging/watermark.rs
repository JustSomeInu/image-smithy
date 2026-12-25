//! A text or PNG logo stamped onto every converted image, after the resize.
//!
//! Text arrives already drawn (as a PNG, by the interface, which has the fonts
//! and text shaping), so both kinds are the same job here: scale, then blend.

use std::path::Path;

use base64::Engine;
use image::imageops::{self, FilterType};
use image::{DynamicImage, GenericImageView, ImageBuffer, ImageFormat, Pixel, Primitive, Rgba, Rgba32FImage};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum WatermarkKind {
    #[default]
    Text,
    Logo,
}

/// Where the mark sits. Named in reading order: row, then column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Position {
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    #[default]
    BottomRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TextColor {
    #[default]
    White,
    Black,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WatermarkSettings {
    pub enabled: bool,
    pub kind: WatermarkKind,
    pub text: String,
    pub color: TextColor,
    pub logo_path: String,
    pub position: Position,
    /// Width of the mark in percent of the image's width.
    pub size_pct: f32,
    /// 1–100.
    pub opacity: f32,
    /// Distance from the edges in percent of the image's shorter side.
    pub margin_pct: f32,
}

impl Default for WatermarkSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            kind: WatermarkKind::Text,
            text: String::new(),
            color: TextColor::White,
            logo_path: String::new(),
            position: Position::BottomRight,
            size_pct: 25.0,
            opacity: 60.0,
            margin_pct: 3.0,
        }
    }
}

impl WatermarkSettings {
    pub fn clamped(mut self) -> Self {
        self.size_pct = self.size_pct.clamp(1.0, 100.0);
        self.opacity = self.opacity.clamp(1.0, 100.0);
        self.margin_pct = self.margin_pct.clamp(0.0, 25.0);
        self
    }
}

/// A loaded mark, ready to be stamped at any size.
pub struct Watermark {
    /// Color channels multiplied by alpha, so scaling leaves no dark fringes.
    mark: Rgba32FImage,
    position: Position,
    size: f64,
    opacity: f32,
    margin: f64,
}

/// Larger logos are scaled down once when loaded.
const MAX_MARK_EDGE: u32 = 4096;

/// `None` when the watermark is off. `text_png` is the drawn text, as a data URL.
pub fn load(s: &WatermarkSettings, text_png: Option<&str>) -> Result<Option<Watermark>, String> {
    if !s.enabled {
        return Ok(None);
    }
    let image = match s.kind {
        WatermarkKind::Text => {
            let url = text_png.ok_or("the watermark has no text")?;
            let data = url.strip_prefix("data:image/png;base64,").ok_or("the watermark text could not be drawn")?;
            let png = base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| "the watermark text could not be drawn")?;
            decode_png(&png).map_err(|e| format!("the watermark text could not be drawn: {e}"))?
        }
        WatermarkKind::Logo if s.logo_path.is_empty() => return Err("no watermark logo chosen".to_string()),
        WatermarkKind::Logo => {
            let png = std::fs::read(Path::new(&s.logo_path)).map_err(|e| format!("cannot read the watermark logo {}: {e}", s.logo_path))?;
            decode_png(&png).map_err(|e| format!("cannot use the watermark logo {}: {e}", s.logo_path))?
        }
    };
    let image = if image.width().max(image.height()) > MAX_MARK_EDGE {
        image.resize(MAX_MARK_EDGE, MAX_MARK_EDGE, FilterType::Triangle)
    } else {
        image
    };
    let mut mark = image.to_rgba32f();
    for Rgba([r, g, b, a]) in mark.pixels_mut() {
        *r *= *a;
        *g *= *a;
        *b *= *a;
    }
    Ok(Some(Watermark {
        mark,
        position: s.position,
        size: s.size_pct as f64 / 100.0,
        opacity: s.opacity / 100.0,
        margin: s.margin_pct as f64 / 100.0,
    }))
}

fn decode_png(bytes: &[u8]) -> Result<DynamicImage, String> {
    if image::guess_format(bytes).ok() != Some(ImageFormat::Png) {
        return Err("not a PNG file".to_string());
    }
    image::load_from_memory_with_format(bytes, ImageFormat::Png).map_err(|e| e.to_string())
}

impl Watermark {
    /// Where the mark goes on a `w`×`h` image: x, y, width, height. It shrinks
    /// if it would not fit between the margins.
    fn place(&self, w: u32, h: u32) -> (u32, u32, u32, u32) {
        let (mark_w, mark_h) = (self.mark.width() as f64, self.mark.height() as f64);
        let margin = (self.margin * w.min(h) as f64).round();
        let room = |side: u32| (side as f64 - 2.0 * margin).max(1.0);
        let scale = (self.size * w as f64 / mark_w).min(room(w) / mark_w).min(room(h) / mark_h);
        let side = |len: f64, full: u32| ((len * scale).round() as u32).clamp(1, full);
        let (mw, mh) = (side(mark_w, w), side(mark_h, h));
        use Position::*;
        let at = |full: u32, len: u32, first: bool, last: bool| {
            let free = full - len;
            if first {
                (margin as u32).min(free)
            } else if last {
                free.saturating_sub(margin as u32)
            } else {
                free / 2
            }
        };
        let x = at(w, mw, matches!(self.position, TopLeft | Left | BottomLeft), matches!(self.position, TopRight | Right | BottomRight));
        let y = at(h, mh, matches!(self.position, TopLeft | Top | TopRight), matches!(self.position, BottomLeft | Bottom | BottomRight));
        (x, y, mw, mh)
    }

    /// Blend the mark in, keeping the image's bit depth and transparency.
    pub fn stamp(&self, img: DynamicImage) -> DynamicImage {
        let (w, h) = img.dimensions();
        let (x, y, mw, mh) = self.place(w, h);
        let mark = if (mw, mh) == self.mark.dimensions() {
            self.mark.clone()
        } else {
            // Triangle also averages properly when shrinking, and never rings.
            imageops::resize(&self.mark, mw, mh, FilterType::Triangle)
        };
        use DynamicImage as D;
        // A mark can be colored, so gray images become RGB.
        match img {
            D::ImageRgba8(_) | D::ImageLumaA8(_) => D::ImageRgba8(blend(img.into_rgba8(), &mark, x, y, self.opacity)),
            D::ImageLuma16(_) | D::ImageRgb16(_) => D::ImageRgb16(blend(img.into_rgb16(), &mark, x, y, self.opacity)),
            D::ImageLumaA16(_) | D::ImageRgba16(_) => D::ImageRgba16(blend(img.into_rgba16(), &mark, x, y, self.opacity)),
            D::ImageRgb32F(_) => D::ImageRgb32F(blend(img.into_rgb32f(), &mark, x, y, self.opacity)),
            D::ImageRgba32F(_) => D::ImageRgba32F(blend(img.into_rgba32f(), &mark, x, y, self.opacity)),
            _ => D::ImageRgb8(blend(img.into_rgb8(), &mark, x, y, self.opacity)),
        }
    }
}

/// Porter-Duff "over" for an RGB or RGBA image and a premultiplied mark.
fn blend<P>(mut img: ImageBuffer<P, Vec<P::Subpixel>>, mark: &Rgba32FImage, x: u32, y: u32, opacity: f32) -> ImageBuffer<P, Vec<P::Subpixel>>
where
    P: Pixel,
    P::Subpixel: Primitive + Into<f32> + FromUnit,
{
    let max: f32 = P::Subpixel::DEFAULT_MAX_VALUE.into();
    for (mx, my, m) in mark.enumerate_pixels() {
        let cover = m[3] * opacity;
        if cover <= 0.0 {
            continue;
        }
        let px = img.get_pixel_mut(x + mx, y + my).channels_mut();
        let under: f32 = if px.len() == 4 { px[3].into() / max } else { 1.0 };
        let alpha = cover + under * (1.0 - cover);
        for c in 0..3 {
            let below: f32 = px[c].into() / max;
            px[c] = P::Subpixel::from_unit((m[c] * opacity + below * under * (1.0 - cover)) / alpha);
        }
        if px.len() == 4 {
            px[3] = P::Subpixel::from_unit(alpha);
        }
    }
    img
}

/// A channel value from 0–1.
pub(super) trait FromUnit {
    /// How finely curves are worked out for this kind of channel.
    const STEPS: usize = 65_535;
    fn from_unit(v: f32) -> Self;
}

impl FromUnit for u8 {
    const STEPS: usize = 255;
    fn from_unit(v: f32) -> u8 {
        (v * 255.0).round() as u8
    }
}

impl FromUnit for u16 {
    fn from_unit(v: f32) -> u16 {
        (v * 65535.0).round() as u16
    }
}

impl FromUnit for f32 {
    fn from_unit(v: f32) -> f32 {
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage, RgbaImage};

    fn mark(w: u32, h: u32, color: [u8; 4], s: WatermarkSettings) -> Watermark {
        let mut png = std::io::Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(w, h, Rgba(color))).write_to(&mut png, ImageFormat::Png).unwrap();
        let url = crate::imaging::probe::data_url("image/png", &png.into_inner());
        load(&WatermarkSettings { enabled: true, ..s }, Some(&url)).unwrap().unwrap()
    }

    #[test]
    fn every_position_keeps_its_margin() {
        use Position::*;
        for (position, x, y) in [
            (TopLeft, 10, 10),
            (Top, 150, 10),
            (TopRight, 290, 10),
            (Left, 10, 75),
            (Center, 150, 75),
            (Right, 290, 75),
            (BottomLeft, 10, 140),
            (Bottom, 150, 140),
            (BottomRight, 290, 140),
        ] {
            let m = mark(20, 10, [255; 4], WatermarkSettings { position, size_pct: 25.0, margin_pct: 5.0, ..Default::default() });
            assert_eq!(m.place(400, 200), (x, y, 100, 50), "{position:?}");
        }
    }

    #[test]
    fn oversized_marks_shrink_to_fit() {
        let m = mark(10, 100, [255; 4], WatermarkSettings { size_pct: 100.0, margin_pct: 10.0, ..Default::default() });
        assert_eq!(m.place(400, 200), (364, 20, 16, 160));
        // Even on a single pixel.
        assert_eq!(m.place(1, 1), (0, 0, 1, 1));
        m.stamp(DynamicImage::new_rgb8(1, 1));
    }

    #[test]
    fn blends_by_opacity_and_keeps_depth_and_alpha() {
        let s = WatermarkSettings { position: Position::Center, size_pct: 50.0, opacity: 50.0, margin_pct: 0.0, ..Default::default() };
        let m = mark(4, 4, [255, 255, 255, 255], s);
        let out = m.stamp(DynamicImage::ImageRgb8(RgbImage::from_pixel(8, 8, Rgb([0, 100, 255])))).to_rgb8();
        assert_eq!((out.get_pixel(0, 0).0, out.get_pixel(4, 4).0), ([0, 100, 255], [128, 178, 255]));

        let deep = m.stamp(DynamicImage::new_luma16(8, 8));
        assert_eq!(deep.color(), image::ColorType::Rgb16);
        assert_eq!(deep.to_rgb16().get_pixel(4, 4)[0], 32768);

        // On a transparent image the mark keeps its own color and coverage.
        let clear = m.stamp(DynamicImage::new_rgba8(8, 8)).to_rgba8();
        assert_eq!((clear.get_pixel(0, 0).0, clear.get_pixel(4, 4).0), ([0; 4], [255, 255, 255, 128]));
    }

    #[test]
    fn soft_edges_have_no_dark_fringe() {
        // White next to transparent black, scaled up: every visible pixel stays white.
        let mut logo = RgbaImage::new(8, 8);
        (0..8).for_each(|y| (0..4).for_each(|x| logo.put_pixel(x, y, Rgba([255; 4]))));
        let mut m = mark(8, 8, [0; 4], WatermarkSettings { position: Position::Center, size_pct: 100.0, margin_pct: 0.0, opacity: 100.0, ..Default::default() });
        m.mark = DynamicImage::ImageRgba8(logo).to_rgba32f();
        let out = m.stamp(DynamicImage::ImageRgb8(RgbImage::from_pixel(64, 64, Rgb([255; 3])))).to_rgb8();
        assert!(out.pixels().all(|p| p.0 == [255; 3]));
    }

    #[test]
    fn missing_or_wrong_logos_are_errors() {
        assert!(load(&WatermarkSettings::default(), None).unwrap().is_none());
        let on = WatermarkSettings { enabled: true, ..Default::default() };
        assert!(load(&on, None).is_err());
        let logo = |path: &str| WatermarkSettings { kind: WatermarkKind::Logo, logo_path: path.into(), ..on.clone() };
        for path in ["", "/nowhere/logo.png", concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")] {
            assert!(load(&logo(path), None).is_err(), "{path}");
        }
    }
}
