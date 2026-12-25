//! Per-image hidden areas, straightening, crop, rotation and mirroring, applied
//! to the upright pixels (after the EXIF orientation is baked in, so it is never
//! applied twice), and the image's own brightness, colour and sharpness.

use std::borrow::Cow;

use image::{DynamicImage, GenericImageView};
use serde::Deserialize;

use super::adjust::Adjust;
use super::hide::{self, Hidden};
use super::straighten;

/// A crop in fractions (0–1) of the upright, straightened, unrotated image, so it means the
/// same for the preview and the batch.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Crop {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Applied in this order: hide, straighten, crop, rotate clockwise, mirror left to right.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Edit {
    pub hide: Vec<Hidden>,
    /// Degrees clockwise, within ±15.
    pub straighten: f64,
    pub crop: Option<Crop>,
    /// 0, 90, 180 or 270 degrees clockwise.
    pub rotate: u16,
    pub flip: bool,
    /// Replaces the adjustments of the whole batch; applied after the resize.
    pub adjust: Option<Adjust>,
}

impl Edit {
    /// The crop in whole pixels, always inside the image and at least 1×1;
    /// `None` when it keeps everything. Mirrored by `cropPixels` in the UI.
    fn crop_pixels(&self, w: u32, h: u32) -> Option<(u32, u32, u32, u32)> {
        let c = self.crop.filter(|c| [c.x, c.y, c.w, c.h].iter().all(|v| v.is_finite()))?;
        let span = |start: f64, len: f64, full: u32| {
            let len = ((len * full as f64).round() as u32).clamp(1, full.max(1));
            (((start * full as f64).round() as u32).min(full.saturating_sub(len)), len)
        };
        let (x, cw) = span(c.x, c.w, w);
        let (y, ch) = span(c.y, c.h, h);
        ((cw, ch) != (w, h)).then_some((x, y, cw, ch))
    }

    /// Whether this edit moves or removes pixels of a `w`×`h` image.
    pub fn changes(&self, w: u32, h: u32) -> bool {
        let straight = straighten::sound_angle(self.straighten) != 0.0;
        // Hiding counts wherever the box is, so that the original is never used in its place.
        !self.hide.is_empty() || straight || self.flip || !self.rotate.is_multiple_of(360) || self.crop_pixels(w, h).is_some()
    }

    pub fn apply(&self, img: &DynamicImage) -> DynamicImage {
        let mut img = Cow::Borrowed(img);
        if !self.hide.is_empty() {
            hide::apply(img.to_mut(), &self.hide);
        }
        if straighten::sound_angle(self.straighten) != 0.0 {
            img = Cow::Owned(straighten::straighten(&img, self.straighten));
        }
        let (w, h) = img.dimensions();
        let cropped = match self.crop_pixels(w, h) {
            Some((x, y, cw, ch)) => img.crop_imm(x, y, cw, ch),
            None => img.into_owned(),
        };
        let rotated = match self.rotate % 360 {
            90 => cropped.rotate90(),
            180 => cropped.rotate180(),
            270 => cropped.rotate270(),
            _ => cropped,
        };
        if self.flip { rotated.fliph() } else { rotated }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    /// Every pixel holds its own coordinates.
    fn sample() -> DynamicImage {
        DynamicImage::ImageRgb8(RgbImage::from_fn(6, 4, |x, y| Rgb([x as u8, y as u8, 0])))
    }

    fn corners(img: &DynamicImage) -> [[u8; 2]; 2] {
        let img = img.to_rgb8();
        let at = |x, y| [img.get_pixel(x, y)[0], img.get_pixel(x, y)[1]];
        [at(0, 0), at(img.width() - 1, img.height() - 1)]
    }

    const CROP: Crop = Crop { x: 2.0 / 6.0, y: 1.0 / 4.0, w: 3.0 / 6.0, h: 2.0 / 4.0 };

    #[test]
    fn crops_then_rotates_then_mirrors() {
        for (rotate, flip, dims, expect) in [
            (0, false, (3, 2), [[2, 1], [4, 2]]),
            (90, false, (2, 3), [[2, 2], [4, 1]]),
            (180, false, (3, 2), [[4, 2], [2, 1]]),
            (270, false, (2, 3), [[4, 1], [2, 2]]),
            (0, true, (3, 2), [[4, 1], [2, 2]]),
            (90, true, (2, 3), [[2, 1], [4, 2]]),
        ] {
            let out = Edit { crop: Some(CROP), rotate, flip, ..Default::default() }.apply(&sample());
            assert_eq!(out.dimensions(), dims, "{rotate} {flip}");
            assert_eq!(corners(&out), expect, "{rotate} {flip}");
        }
    }

    #[test]
    fn bad_crops_stay_inside_the_image() {
        for crop in [
            Crop { x: 5.0, y: -3.0, w: 9.0, h: 0.0 },
            Crop { x: 0.99, y: 0.99, w: 0.5, h: 0.5 },
            Crop { x: f64::NAN, y: 0.0, w: 1.0, h: 1.0 },
        ] {
            let out = Edit { crop: Some(crop), ..Default::default() }.apply(&sample());
            assert!(out.width() >= 1 && out.height() >= 1 && out.width() <= 6 && out.height() <= 4);
        }
    }

    #[test]
    fn straightens_before_the_crop() {
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(400, 300, Rgb([9, 9, 9])));
        let (w, h) = straighten::size(400, 300, 5.0);
        for (rotate, dims) in [(0, (w, h)), (90, (h, w))] {
            let edit = Edit { straighten: 5.0, rotate, ..Default::default() };
            assert!(edit.changes(400, 300));
            assert_eq!(edit.apply(&img).dimensions(), dims);
        }
        let half = Crop { x: 0.5, y: 0.0, w: 0.5, h: 1.0 };
        assert_eq!(Edit { straighten: -5.0, crop: Some(half), ..Default::default() }.apply(&img).dimensions(), ((w as f64 / 2.0).round() as u32, h));
        assert!(!Edit { straighten: 0.04, ..Default::default() }.changes(400, 300));
    }

    /// Boxes as the UI stores them (checked in edit.test.mjs) end up where they were drawn.
    #[test]
    fn hidden_areas_cover_what_the_user_saw() {
        #[derive(Deserialize)]
        struct Case {
            width: u32,
            height: u32,
            edit: Edit,
            /// Left, top, width and height on the finished picture.
            drawn: [f64; 4],
        }
        let cases: Vec<Case> = serde_json::from_str(include_str!("../../../frontend/tests/hidden.json")).unwrap();
        assert!(cases.len() > 20);
        for (n, c) in cases.iter().enumerate() {
            let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(c.width, c.height, Rgb([255; 3])));
            let out = c.edit.apply(&img);
            // Halved as well, as a resize would.
            for (out, by) in [(out.clone(), 1.0), (out.resize_exact(out.width() / 2, out.height() / 2, image::imageops::FilterType::Lanczos3), 2.0)] {
                let [x, y, w, h] = c.drawn.map(|v| v / by);
                for (px, py, p) in out.to_rgb8().enumerate_pixels() {
                    let (px, py) = (px as f64 + 0.5, py as f64 + 0.5);
                    let depth = (px - x).min(x + w - px).min(py - y).min(y + h - py);
                    assert!(depth < 2.5 || p[0] < 12, "case {n}: {px},{py} shows {p:?}");
                    assert!(depth > -4.0 || p[0] > 243, "case {n}: {px},{py} is covered");
                }
            }
        }
    }

    #[test]
    fn only_real_changes_count() {
        let outside = Hidden { cx: 5.0, cy: 5.0, w: 0.1, h: 0.1, angle: 0.0, style: Default::default() };
        assert!(Edit { hide: vec![outside], ..Default::default() }.changes(6, 4));
        assert!(!Edit::default().changes(6, 4));
        let full = Crop { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };
        assert!(!Edit { crop: Some(full), ..Default::default() }.changes(6, 4));
        assert!(Edit { crop: Some(CROP), ..Default::default() }.changes(6, 4));
        assert!(Edit { rotate: 180, ..Default::default() }.changes(6, 4));
        assert!(Edit { flip: true, ..Default::default() }.changes(6, 4));
    }
}
