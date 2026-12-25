//! Turning a slanted photo by a few degrees. What is kept is the largest area
//! of the same shape around the centre, so no empty corners show.

use image::{DynamicImage, ImageBuffer, Pixel};
use rayon::prelude::*;

/// Largest angle either way, in degrees.
pub const MAX_ANGLE: f64 = 15.0;

/// The angle that is used: tenths of a degree within the limits.
pub fn sound_angle(degrees: f64) -> f64 {
    if degrees.is_finite() { (degrees.clamp(-MAX_ANGLE, MAX_ANGLE) * 10.0).round() / 10.0 } else { 0.0 }
}

/// Size of a `w`×`h` image once straightened. Mirrored by `straightSize` in the UI.
pub fn size(w: u32, h: u32, degrees: f64) -> (u32, u32) {
    let angle = sound_angle(degrees);
    if angle == 0.0 {
        return (w, h);
    }
    let (sin, cos) = angle.abs().to_radians().sin_cos();
    let (fw, fh) = (w as f64, h as f64);
    let k = (fw / (fw * cos + fh * sin)).min(fh / (fw * sin + fh * cos));
    let side = |v: f64| ((v * k).floor() as u32).max(1);
    (side(fw), side(fh))
}

/// `img` turned clockwise by `degrees` and cut to the area without empty corners.
pub fn straighten(img: &DynamicImage, degrees: f64) -> DynamicImage {
    let angle = sound_angle(degrees);
    if angle == 0.0 {
        return img.clone();
    }
    let to = size(img.width(), img.height(), angle);
    use DynamicImage::*;
    match img {
        ImageLuma8(i) => ImageLuma8(turn(i, angle, to)),
        ImageLumaA8(i) => ImageLumaA8(turn(i, angle, to)),
        ImageRgb8(i) => ImageRgb8(turn(i, angle, to)),
        ImageRgba8(i) => ImageRgba8(turn(i, angle, to)),
        ImageLuma16(i) => ImageLuma16(turn(i, angle, to)),
        ImageLumaA16(i) => ImageLumaA16(turn(i, angle, to)),
        ImageRgb16(i) => ImageRgb16(turn(i, angle, to)),
        ImageRgba16(i) => ImageRgba16(turn(i, angle, to)),
        ImageRgb32F(i) => ImageRgb32F(turn(i, angle, to)),
        ImageRgba32F(i) => ImageRgba32F(turn(i, angle, to)),
        other => ImageRgba8(turn(&other.to_rgba8(), angle, to)),
    }
}

/// Weights of the four samples around a point `t` past the second one (Catmull-Rom).
fn weights(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [(2.0 * t2 - t - t3) / 2.0, (3.0 * t3 - 5.0 * t2 + 2.0) / 2.0, (4.0 * t2 - 3.0 * t3 + t) / 2.0, (t3 - t2) / 2.0]
}

/// The three kinds of numbers pixels are made of.
trait Sample: Copy + Send + Sync {
    const MAX: f32;
    fn get(self) -> f32;
    fn put(value: f32) -> Self;
}

impl Sample for u8 {
    const MAX: f32 = 255.0;
    fn get(self) -> f32 {
        self as f32
    }
    fn put(value: f32) -> Self {
        value.round() as u8
    }
}

impl Sample for u16 {
    const MAX: f32 = 65535.0;
    fn get(self) -> f32 {
        self as f32
    }
    fn put(value: f32) -> Self {
        value.round() as u16
    }
}

impl Sample for f32 {
    const MAX: f32 = 1.0;
    fn get(self) -> f32 {
        self
    }
    fn put(value: f32) -> Self {
        value
    }
}

fn turn<P>(img: &ImageBuffer<P, Vec<P::Subpixel>>, angle: f64, (tw, th): (u32, u32)) -> ImageBuffer<P, Vec<P::Subpixel>>
where
    P: Pixel + Sync,
    P::Subpixel: Sample,
{
    let n = P::CHANNEL_COUNT as usize;
    // Colours count by their opacity, or invisible ones would bleed in at the edges.
    let alpha = n.is_multiple_of(2).then_some(n - 1);
    let (w, h) = (img.width() as i64, img.height() as i64);
    let raw = img.as_raw();
    let max = P::Subpixel::MAX;
    let (sin, cos) = angle.to_radians().sin_cos();
    let mut out = vec![P::Subpixel::put(0.0); tw as usize * th as usize * n];
    out.par_chunks_mut(tw as usize * n).enumerate().for_each(|(y, row)| {
        let dy = y as f64 + 0.5 - th as f64 / 2.0;
        for (x, px) in row.chunks_exact_mut(n).enumerate() {
            let dx = x as f64 + 0.5 - tw as f64 / 2.0;
            let sx = w as f64 / 2.0 + dx * cos + dy * sin - 0.5;
            let sy = h as f64 / 2.0 - dx * sin + dy * cos - 0.5;
            let (wx, wy) = (weights((sx - sx.floor()) as f32), weights((sy - sy.floor()) as f32));
            let mut sum = [0f32; 4];
            let mut opacity = 0f32;
            for (j, wy) in wy.iter().enumerate() {
                let line = (sy.floor() as i64 - 1 + j as i64).clamp(0, h - 1) * w;
                for (i, wx) in wx.iter().enumerate() {
                    let at = (line + (sx.floor() as i64 - 1 + i as i64).clamp(0, w - 1)) as usize * n;
                    let sample = &raw[at..at + n];
                    let weight = wx * wy * alpha.map_or(1.0, |a| sample[a].get() / max);
                    opacity += weight;
                    for (s, v) in sum.iter_mut().zip(&sample[..alpha.unwrap_or(n)]) {
                        *s += weight * v.get();
                    }
                }
            }
            for (c, v) in px.iter_mut().enumerate() {
                let value = if alpha == Some(c) { opacity * max } else if opacity > 1e-4 { sum[c] / opacity } else { 0.0 };
                *v = P::Subpixel::put(value.clamp(0.0, max));
            }
        }
    });
    ImageBuffer::from_raw(tw, th, out).expect("one value per channel")
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{GenericImageView, Rgb, RgbImage, Rgba, RgbaImage};

    #[test]
    fn nothing_but_picture_shows_at_any_angle() {
        // Opaque inside, so an empty corner would be seen in the opacity.
        for (w, h) in [(400, 300), (90, 700), (1, 1), (33, 33)] {
            for tenths in [-150, -73, -1, 1, 50, 150] {
                let angle = tenths as f64 / 10.0;
                let out = straighten(&DynamicImage::ImageRgba8(RgbaImage::from_pixel(w, h, Rgba([10, 200, 30, 255]))), angle);
                assert_eq!(out.dimensions(), size(w, h, angle));
                assert!(out.width() <= w && out.height() <= h);
                assert!(out.to_rgba8().pixels().all(|p| p.0 == [10, 200, 30, 255]), "{w}x{h} {angle}");
                // Every corner comes from inside the picture.
                let (sin, cos) = angle.to_radians().sin_cos();
                let (dx, dy) = (out.width() as f64 / 2.0, out.height() as f64 / 2.0);
                for (dx, dy) in [(dx, dy), (-dx, dy)] {
                    let (sx, sy) = (dx * cos + dy * sin, dy * cos - dx * sin);
                    assert!(w == 1 || sx.abs() <= w as f64 / 2.0 + 1e-6 && sy.abs() <= h as f64 / 2.0 + 1e-6);
                }
            }
        }
        // The same as in edit.test.mjs.
        assert_eq!([size(4000, 3000, 5.0), size(4031, 3023, -7.3), size(90, 700, 15.0)], [(3595, 2696),(3471, 2603),(30, 234)]);
        assert_eq!(size(4000, 3000, 0.04), (4000, 3000), "less than a tenth is nothing");
        assert_eq!(size(4000, 3000, 90.0), size(4000, 3000, 15.0));
        assert_eq!(size(4000, 3000, f64::NAN), (4000, 3000));
    }

    #[test]
    fn a_slanted_line_becomes_level() {
        // A horizon that falls to the right by 5 degrees: turned back by -5.
        let slope = 5f64.to_radians().tan();
        let img = RgbImage::from_fn(600, 400, |x, y| if (y as f64 - 200.0) > (x as f64 - 300.0) * slope { Rgb([0; 3]) } else { Rgb([255; 3]) });
        let out = straighten(&DynamicImage::ImageRgb8(img), -5.0).to_rgb8();
        let edge = |x: u32| (0..out.height()).find(|&y| out.get_pixel(x, y)[0] < 128).unwrap();
        let (a, b, c) = (edge(5), edge(out.width() / 2), edge(out.width() - 5));
        assert!(a.abs_diff(b) <= 1 && b.abs_diff(c) <= 1, "{a} {b} {c}");
    }

    #[test]
    fn depth_and_opacity_are_kept() {
        let deep = DynamicImage::ImageRgb16(ImageBuffer::from_pixel(50, 40, Rgb([1000u16, 40000, 65535])));
        let out = straighten(&deep, 3.0);
        assert!(matches!(&out, DynamicImage::ImageRgb16(i) if i.pixels().all(|p| p.0 == [1000, 40000, 65535])));
        // Red next to invisible green: no green may show.
        let img = RgbaImage::from_fn(60, 60, |x, _| if x < 30 { Rgba([255, 0, 0, 255]) } else { Rgba([0, 255, 0, 0]) });
        let out = straighten(&DynamicImage::ImageRgba8(img), 10.0).to_rgba8();
        assert!(out.pixels().all(|p| p[3] == 0 || p[1] < 3));
    }
}
