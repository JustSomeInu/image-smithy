//! Hiding parts of a picture for good, such as faces and number plates.
//!
//! This is the first thing done to the upright pixels, so nothing after it ever
//! sees what was there. Pixelate and blur are made from a few averages alone.

use image::{DynamicImage, GenericImage, GenericImageView, Rgba};
use serde::Deserialize;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HideStyle {
    Pixelate,
    Blur,
    #[default]
    Black,
}

/// A box on the upright image as it is in its file, before any other edit.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Hidden {
    /// The centre, as fractions of the image's width and height.
    pub cx: f64,
    pub cy: f64,
    /// Length of the sides, as fractions of the image's width and height.
    pub w: f64,
    pub h: f64,
    /// Clockwise turn in degrees: boxes drawn on a straightened picture.
    #[serde(default)]
    pub angle: f64,
    #[serde(default)]
    pub style: HideStyle,
}

/// Averages per box: at most this many along the longer and the shorter side.
const LONG: f64 = 6.0;
const SHORT: f64 = 3.0;
const MIN_BLOCK: f64 = 8.0;

pub fn apply(img: &mut DynamicImage, areas: &[Hidden]) {
    for a in areas {
        hide(img, a);
    }
}

fn hide(img: &mut DynamicImage, a: &Hidden) {
    let (iw, ih) = img.dimensions();
    let (fw, fh) = (iw as f64, ih as f64);
    // Numbers that make no sense hide everything rather than nothing.
    let sound = [a.cx, a.cy, a.w, a.h, a.angle].iter().all(|v| v.is_finite());
    let a = if sound { *a } else { Hidden { cx: 0.5, cy: 0.5, w: 1.0, h: 1.0, angle: 0.0, style: HideStyle::Black } };
    let (cx, cy, w, h) = (a.cx * fw, a.cy * fh, a.w.abs() * fw, a.h.abs() * fh);
    let (sin, cos) = a.angle.to_radians().sin_cos();
    let reach = (w / 2.0 * cos.abs() + h / 2.0 * sin.abs() + 1.0, w / 2.0 * sin.abs() + h / 2.0 * cos.abs() + 1.0);
    let span = |centre: f64, reach: f64, full: f64| ((centre - reach).floor().clamp(0.0, full) as u32, (centre + reach).ceil().clamp(0.0, full) as u32);
    let ((x0, x1), (y0, y1)) = (span(cx, reach.0, fw), span(cy, reach.1, fh));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    // Every pixel the box touches, not only those with their centre in it.
    let inside = |x: u32, y: u32| {
        let (dx, dy) = (x as f64 + 0.5 - cx, y as f64 + 0.5 - cy);
        (dx * cos + dy * sin).abs() <= w / 2.0 + 0.75 && (dy * cos - dx * sin).abs() <= h / 2.0 + 0.75
    };
    if a.style == HideStyle::Black {
        for (x, y) in (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y))) {
            if inside(x, y) {
                img.put_pixel(x, y, Rgba([0, 0, 0, 255]));
            }
        }
        return;
    }

    let block = (w.max(h) / LONG).max(w.min(h) / SHORT).max(MIN_BLOCK).ceil() as u32;
    let (cols, rows) = ((x1 - x0).div_ceil(block), (y1 - y0).div_ceil(block));
    let averages: Vec<[f64; 4]> = (0..rows)
        .flat_map(|r| (0..cols).map(move |c| (c, r)))
        .map(|(c, r)| {
            let (bx, by) = (x0 + c * block, y0 + r * block);
            average(img, bx..(bx + block).min(x1), by..(by + block).min(y1))
        })
        .collect();
    let at = |c: u32, r: u32| averages[(r.min(rows - 1) * cols + c.min(cols - 1)) as usize];
    let smooth = |x: u32, y: u32| {
        let place = |v: u32, from: u32| {
            let p = ((v - from) as f64 + 0.5) / block as f64 - 0.5;
            let p = p.max(0.0);
            (p as u32, p.fract())
        };
        let ((c, fx), (r, fy)) = (place(x, x0), place(y, y0));
        let mut out = [0.0; 4];
        for (value, weight) in [(at(c, r), (1.0 - fx) * (1.0 - fy)), (at(c + 1, r), fx * (1.0 - fy)), (at(c, r + 1), (1.0 - fx) * fy), (at(c + 1, r + 1), fx * fy)] {
            out.iter_mut().zip(value).for_each(|(o, v)| *o += v * weight);
        }
        out
    };
    for (x, y) in (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y))) {
        if inside(x, y) {
            let value = if a.style == HideStyle::Blur { smooth(x, y) } else { at((x - x0) / block, (y - y0) / block) };
            img.put_pixel(x, y, Rgba(value.map(|v| v.round().clamp(0.0, 255.0) as u8)));
        }
    }
}

/// The mean colour, counted by opacity, and the mean opacity.
fn average(img: &DynamicImage, xs: std::ops::Range<u32>, ys: std::ops::Range<u32>) -> [f64; 4] {
    let mut sum = [0.0; 3];
    let (mut opacity, mut count) = (0.0, 0.0);
    for y in ys {
        for x in xs.clone() {
            let Rgba([r, g, b, a]) = img.get_pixel(x, y);
            let a = a as f64;
            sum.iter_mut().zip([r, g, b]).for_each(|(s, v)| *s += v as f64 * a);
            opacity += a;
            count += 1.0;
        }
    }
    let [r, g, b] = sum.map(|s| if opacity > 0.0 { s / opacity } else { 0.0 });
    [r, g, b, if count > 0.0 { opacity / count } else { 255.0 }]
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage, RgbaImage};
    use std::collections::HashSet;

    fn noise() -> RgbImage {
        let mut seed = 0x2545_F491u32;
        RgbImage::from_fn(300, 200, |_, _| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let [a, b, c, _] = seed.to_le_bytes();
            Rgb([a, b, c])
        })
    }

    fn area(style: HideStyle) -> Hidden {
        Hidden { cx: 0.5, cy: 0.5, w: 0.4, h: 0.3, angle: 0.0, style }
    }

    #[test]
    fn only_the_box_changes_and_only_averages_are_left() {
        for style in [HideStyle::Pixelate, HideStyle::Blur, HideStyle::Black] {
            let before = noise();
            let mut img = DynamicImage::ImageRgb8(before.clone());
            apply(&mut img, &[area(style)]);
            let after = img.to_rgb8();
            // The box is x 90..210, y 70..130.
            for (x, y, p) in after.enumerate_pixels() {
                if !(89..211).contains(&x) || !(69..131).contains(&y) {
                    assert_eq!(p, before.get_pixel(x, y), "{x},{y}");
                }
            }
            let colours: HashSet<_> = (70..130).flat_map(|y| (90..210).map(move |x| (x, y))).map(|(x, y)| after.get_pixel(x, y).0).collect();
            match style {
                HideStyle::Black => assert_eq!(colours, [[0; 3]].into()),
                HideStyle::Pixelate => assert!(colours.len() <= 28, "{}", colours.len()),
                // Noise averages to grey; a real blur would leave its grain.
                HideStyle::Blur => assert!(colours.iter().flatten().all(|v| (90..166).contains(v))),
            }
        }
    }

    /// Two pictures with the same averages give the same result: nothing else gets through.
    #[test]
    fn fine_detail_cannot_make_a_difference() {
        for style in [HideStyle::Pixelate, HideStyle::Blur, HideStyle::Black] {
            let hidden = |odd: u32| {
                let mut img = DynamicImage::ImageRgb8(RgbImage::from_fn(300, 200, |x, y| {
                    let inside = (100..200).contains(&x) && (80..120).contains(&y);
                    if inside { Rgb([if (x + y) % 2 == odd { 0 } else { 200 }; 3]) } else { Rgb([100; 3]) }
                }));
                apply(&mut img, &[area(style)]);
                img.into_bytes()
            };
            assert_eq!(hidden(0), hidden(1), "{style:?}");
        }
    }

    #[test]
    fn turned_boxes_cover_their_corners() {
        let mut img = DynamicImage::ImageRgb8(RgbImage::from_pixel(400, 400, Rgb([255; 3])));
        let a = Hidden { cx: 0.5, cy: 0.5, w: 0.5, h: 0.25, angle: 10.0, style: HideStyle::Black };
        apply(&mut img, &[a]);
        let img = img.to_rgb8();
        let (sin, cos) = 10f64.to_radians().sin_cos();
        for (dx, dy) in [(-99.0, -49.0), (99.0, -49.0), (99.0, 49.0), (-99.0, 49.0)] {
            let (x, y) = (200.0 + dx * cos - dy * sin, 200.0 + dx * sin + dy * cos);
            assert_eq!(img.get_pixel(x as u32, y as u32).0, [0; 3], "{dx} {dy}");
        }
        assert_eq!(img.get_pixel(104, 152).0, [255; 3], "beside the turned box");
    }

    #[test]
    fn odd_boxes_and_transparency() {
        let mut img = DynamicImage::ImageRgb8(noise());
        apply(&mut img, &[Hidden { cx: f64::NAN, ..area(HideStyle::Blur) }]);
        assert!(img.to_rgb8().pixels().all(|p| p.0 == [0; 3]), "nonsense hides everything");
        // Outside and at the edge: no panic.
        for (cx, w) in [(-3.0, 0.5), (0.0, 0.5), (1.0, 9.0), (0.5, 0.0), (0.5, -0.4)] {
            apply(&mut img, &[Hidden { cx, w, ..area(HideStyle::Blur) }, Hidden { cx, w, ..area(HideStyle::Pixelate) }]);
        }
        // The shape of a cut-out must not show in the opacity either.
        let cut = RgbaImage::from_fn(300, 200, |x, _| if x % 7 < 3 { Rgba([255, 0, 0, 255]) } else { Rgba([0, 255, 0, 0]) });
        let mut img = DynamicImage::ImageRgba8(cut);
        apply(&mut img, &[area(HideStyle::Pixelate)]);
        let img = img.to_rgba8();
        let box_pixels = || (72..128).flat_map(|y| (92..208).map(move |x| (x, y))).map(|(x, y)| img.get_pixel(x, y));
        assert!(box_pixels().all(|p| p[1] == 0 && (90..130).contains(&p[3])));
    }
}
