//! Brightness, contrast, white balance and sharpness, set by hand or found by
//! "Auto improve". Works on the pixels as they will be written (after crop and
//! resize, before the watermark), in their own bit depth and colour space.
//! Transparency is never touched, and nothing is pushed into clipping: a value
//! that was not white (or black) before is not white (or black) afterwards.

use image::{DynamicImage, ImageBuffer, Pixel, Primitive};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use super::watermark::FromUnit;

/// All zero and off changes nothing. The sliders go from -100 to 100,
/// sharpness from 0 to 100.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Adjust {
    /// Find a careful correction for each picture; the sliders come on top.
    pub auto: bool,
    pub brightness: f32,
    pub contrast: f32,
    /// Negative is colder (blue), positive warmer (orange).
    pub temperature: f32,
    /// Negative is greener, positive more magenta.
    pub tint: f32,
    pub sharpness: f32,
}

impl Adjust {
    pub fn clamped(self) -> Self {
        let side = |v: f32, lo: f32| if v.is_finite() { v.clamp(lo, 100.0) } else { 0.0 };
        Self {
            auto: self.auto,
            brightness: side(self.brightness, -100.0),
            contrast: side(self.contrast, -100.0),
            temperature: side(self.temperature, -100.0),
            tint: side(self.tint, -100.0),
            sharpness: side(self.sharpness, 0.0),
        }
    }

    /// What this does to `img`, or `None` if that is nothing.
    pub fn plan(&self, img: &DynamicImage) -> Option<Plan> {
        let s = self.clamped();
        let auto = if s.auto { find_auto(img) } else { Auto::default() };
        let plan = Plan { sliders: s, auto };
        (auto != Auto::default() || s != Adjust { auto: s.auto, ..Default::default() }).then_some(plan)
    }
}

/// What "Auto improve" found for one picture. The default changes nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Auto {
    /// Becomes black / white, as far as nothing clips.
    black: f32,
    white: f32,
    /// Below 1 lifts the midtones.
    gamma: f32,
    /// Factors for red, green and blue.
    gains: [f32; 3],
    sharpen: f32,
}

impl Default for Auto {
    fn default() -> Self {
        Self { black: 0.0, white: 1.0, gamma: 1.0, gains: [1.0; 3], sharpen: 0.0 }
    }
}

impl Auto {
    /// The shared curve of all channels, so that it cannot shift colours by itself.
    fn level(&self, v: f32) -> f32 {
        if self.black <= 0.0 && self.white >= 1.0 {
            return v;
        }
        let at = |v: f32| (v - self.black) / (self.white - self.black);
        // Both ends bend instead of cutting off.
        let y = 1.0 - shoulder(1.0 - at(v), 1.0 - at(0.0));
        shoulder(y, at(1.0))
    }

    fn channel(&self, v: f32, c: usize) -> f32 {
        let v = self.level(v).clamp(0.0, 1.0).powf(self.gamma);
        shoulder(v * self.gains[c], self.gains[c])
    }
}

/// Leaves most of 0..`top` alone and squeezes the upper end so that `top` lands on 1.
fn shoulder(y: f32, top: f32) -> f32 {
    const KNEE: f32 = 0.88;
    if top <= 1.0 || y <= KNEE {
        return y;
    }
    let t = (y - KNEE) / (top - KNEE);
    let slope = (top - KNEE) / (1.0 - KNEE);
    KNEE + (1.0 - KNEE) * slope * t / (1.0 + (slope - 1.0) * t)
}

const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// `gains` scaled so that grey keeps its brightness.
fn balanced(gains: [f32; 3]) -> [f32; 3] {
    let sum: f32 = gains.iter().zip(LUMA).map(|(g, l)| g * l).sum();
    gains.map(|g| g / sum)
}

pub struct Plan {
    sliders: Adjust,
    auto: Auto,
}

impl Plan {
    pub fn apply(&self, img: DynamicImage) -> DynamicImage {
        use DynamicImage as D;
        match img {
            D::ImageLuma8(i) => D::ImageLuma8(self.run(i)),
            D::ImageLumaA8(i) => D::ImageLumaA8(self.run(i)),
            D::ImageRgb8(i) => D::ImageRgb8(self.run(i)),
            D::ImageRgba8(i) => D::ImageRgba8(self.run(i)),
            D::ImageLuma16(i) => D::ImageLuma16(self.run(i)),
            D::ImageLumaA16(i) => D::ImageLumaA16(self.run(i)),
            D::ImageRgb16(i) => D::ImageRgb16(self.run(i)),
            D::ImageRgba16(i) => D::ImageRgba16(self.run(i)),
            D::ImageRgb32F(i) => D::ImageRgb32F(self.run(i)),
            D::ImageRgba32F(i) => D::ImageRgba32F(self.run(i)),
            // The enum may grow; no decoder here gives anything else.
            other => D::ImageRgba16(self.run(other.into_rgba16())),
        }
    }

    /// The curve of colour channel `c`. Greyscale has no white balance.
    fn curve(&self, c: usize, gray: bool) -> impl Fn(f32) -> f32 {
        let auto = if gray { Auto { gains: [1.0; 3], ..self.auto } } else { self.auto };
        let s = self.sliders;
        let (warm, tint) = (s.temperature / 100.0, s.tint / 100.0);
        let gains = balanced([warm * 0.35 + tint * 0.12, -tint * 0.25, -warm * 0.35 + tint * 0.12].map(|e: f32| e.exp2()));
        let gain = if gray { 1.0 } else { gains[c] };
        let gamma = (-s.brightness / 100.0).exp2();
        let steep = s.contrast / 100.0 * 4.0;
        move |v: f32| {
            let mut v = auto.channel(v, c);
            if gain != 1.0 {
                v = linear_to_srgb(shoulder(srgb_to_linear(v) * gain, gain));
            }
            if gamma != 1.0 {
                v = v.max(0.0).powf(gamma);
            }
            if steep > 0.0 {
                v = 0.5 + 0.5 * (steep * (v - 0.5)).tanh() / (steep / 2.0).tanh();
            } else if steep < 0.0 {
                v = 0.5 + (v - 0.5) * (1.0 + steep / 8.0);
            }
            v
        }
    }

    fn run<P>(&self, mut img: ImageBuffer<P, Vec<P::Subpixel>>) -> ImageBuffer<P, Vec<P::Subpixel>>
    where
        P: Pixel + Send + Sync,
        P::Subpixel: Primitive + Into<f32> + FromUnit + Send + Sync,
    {
        let n = P::CHANNEL_COUNT as usize;
        let colors = if n >= 3 { 3 } else { 1 };
        let row = (img.width() as usize * n).max(1);
        let curves: Vec<Table<P::Subpixel>> = (0..colors).map(|c| Table::new(self.curve(c, colors == 1))).collect();
        if curves.iter().any(|t| t.changes) {
            img.par_chunks_mut(row).for_each(|row| {
                for px in row.chunks_exact_mut(n) {
                    if n > colors && px[colors] == P::Subpixel::DEFAULT_MIN_VALUE {
                        continue;
                    }
                    for (v, table) in px.iter_mut().zip(&curves) {
                        *v = table.at(*v);
                    }
                }
            });
        }
        if self.auto.sharpen > 0.0 {
            sharpen(&mut img, self.auto.sharpen, 2.0 / 255.0);
        }
        if self.sliders.sharpness > 0.0 {
            sharpen(&mut img, self.sliders.sharpness / 100.0 * 1.5, 0.7 / 255.0);
        }
        img
    }
}

fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn linear_to_srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// A curve worked out for every value of an 8 or 16-bit channel; floating
/// point values between them are interpolated.
struct Table<S> {
    values: Vec<S>,
    changes: bool,
}

impl<S: Primitive + Into<f32> + FromUnit> Table<S> {
    fn new(curve: impl Fn(f32) -> f32) -> Self {
        let last = S::STEPS;
        let step = 1.0 / last as f32;
        let mut changes = false;
        let values = (0..=last)
            .map(|i| {
                let v = i as f32 * step;
                let mut out = curve(v).clamp(0.0, 1.0);
                if i > 0 && i < last {
                    out = out.clamp(step, 1.0 - step);
                }
                changes |= (out - v).abs() > step / 4.0;
                S::from_unit(out)
            })
            .collect();
        Self { values, changes }
    }

    fn at(&self, v: S) -> S {
        let max: f32 = S::DEFAULT_MAX_VALUE.into();
        let unit: f32 = v.into() / max;
        // Beyond the range only in floating point pictures.
        if !(0.0..=1.0).contains(&unit) {
            return v;
        }
        let at = unit * S::STEPS as f32;
        let i = at.round() as usize;
        if (at - i as f32).abs() < 0.01 {
            return self.values[i];
        }
        let (lo, part) = (at as usize, at.fract());
        let (a, b): (f32, f32) = (self.values[lo].into() / max, self.values[lo + 1].into() / max);
        S::from_unit(a + (b - a) * part)
    }
}

/// Unsharp mask on the brightness alone, so edges get no coloured fringes.
/// Differences below about `core` are noise and stay as they are.
fn sharpen<P>(img: &mut ImageBuffer<P, Vec<P::Subpixel>>, amount: f32, core: f32)
where
    P: Pixel + Send + Sync,
    P::Subpixel: Primitive + Into<f32> + FromUnit + Send + Sync,
{
    // A Gaussian of about one pixel.
    const KERNEL: [f32; 5] = [0.0614, 0.2448, 0.3876, 0.2448, 0.0614];
    let n = P::CHANNEL_COUNT as usize;
    let colors = if n >= 3 { 3 } else { 1 };
    let (w, h) = (img.width() as usize, img.height() as usize);
    if w == 0 || h == 0 {
        return;
    }
    let max: f32 = P::Subpixel::DEFAULT_MAX_VALUE.into();
    // Brightness and opacity of every pixel, before anything is changed.
    let planes: Vec<(f32, f32)> = img
        .par_chunks(n)
        .map(|px| {
            let alpha = if n > colors { px[colors].into() / max } else { 1.0 };
            (luma(px, max), alpha)
        })
        .collect();
    let limit = 1.0 - 1.0 / P::Subpixel::STEPS as f32;
    img.par_chunks_mut(w * n).enumerate().for_each(|(y, row)| {
        // Transparent pixels have no say in their neighbours' blur.
        let mut column = vec![(0.0f32, 0.0f32); w];
        for (k, weight) in KERNEL.iter().enumerate() {
            let from = (y + k).saturating_sub(2).min(h - 1) * w;
            for (sum, &(l, a)) in column.iter_mut().zip(&planes[from..from + w]) {
                sum.0 += weight * a * l;
                sum.1 += weight * a;
            }
        }
        for x in 0..w {
            let (l, a) = planes[y * w + x];
            if a <= 0.0 {
                continue;
            }
            let (mut sum, mut cover) = (0.0, 0.0);
            for (k, weight) in KERNEL.iter().enumerate() {
                let (s, c) = column[(x + k).saturating_sub(2).min(w - 1)];
                sum += weight * s;
                cover += weight * c;
            }
            let diff = l - sum / cover;
            let strength = ((diff.abs() - core) / (2.0 * core)).clamp(0.0, 1.0);
            // Capped, so that hard edges get no visible halo.
            let delta = (diff * strength * amount).clamp(-0.12, 0.12);
            if delta == 0.0 {
                continue;
            }
            for v in &mut row[x * n..x * n + colors] {
                let old: f32 = (*v).into() / max;
                let new = if delta > 0.0 { (old + delta).min(limit.max(old)) } else { (old + delta).max((1.0 - limit).min(old)) };
                *v = P::Subpixel::from_unit(new);
            }
        }
    });
}

fn luma<S: Copy + Into<f32>>(px: &[S], max: f32) -> f32 {
    match px {
        [r, g, b, ..] => (LUMA[0] * (*r).into() + LUMA[1] * (*g).into() + LUMA[2] * (*b).into()) / max,
        _ => px[0].into() / max,
    }
}

// ---------------------------------------------------------------------------
// Auto improve
// ---------------------------------------------------------------------------

fn find_auto(img: &DynamicImage) -> Auto {
    use DynamicImage as D;
    match img {
        D::ImageLuma8(i) => measure(i).auto(),
        D::ImageLumaA8(i) => measure(i).auto(),
        D::ImageRgb8(i) => measure(i).auto(),
        D::ImageRgba8(i) => measure(i).auto(),
        D::ImageLuma16(i) => measure(i).auto(),
        D::ImageLumaA16(i) => measure(i).auto(),
        D::ImageRgb16(i) => measure(i).auto(),
        D::ImageRgba16(i) => measure(i).auto(),
        D::ImageRgb32F(i) => measure(i).auto(),
        D::ImageRgba32F(i) => measure(i).auto(),
        other => measure(&other.to_rgba16()).auto(),
    }
}

const BINS: usize = 512;

/// A histogram of values from 0 to 1.
struct Histogram {
    bins: [u32; BINS],
    total: u32,
}

impl Histogram {
    fn new() -> Self {
        Self { bins: [0; BINS], total: 0 }
    }

    fn add(&mut self, v: f32) {
        self.bins[((v * BINS as f32) as usize).min(BINS - 1)] += 1;
        self.total += 1;
    }

    /// The value below which `share` of all lie.
    fn at(&self, share: f32) -> f32 {
        let mut left = (self.total as f64 * share as f64) as i64;
        for (i, &n) in self.bins.iter().enumerate() {
            left -= n as i64;
            if left < 0 {
                return (i as f32 + 0.5) / BINS as f32;
            }
        }
        1.0
    }
}

struct Measured {
    darkest: Histogram,
    brightest: Histogram,
    luma: Histogram,
    /// How much of an edge happens within one pixel.
    edges: Histogram,
    /// Pixels exactly like the next few and one further on, as in drawings and screenshots.
    flat: u32,
    judged: u32,
    /// Nearly grey pixels, those of them that are truly grey, and the sums of
    /// their red and blue, relative to green, as logarithms.
    grayish: u32,
    gray: u32,
    red: f64,
    blue: f64,
}

/// About a million pixels at most, spread evenly.
fn measure<P>(img: &ImageBuffer<P, Vec<P::Subpixel>>) -> Measured
where
    P: Pixel,
    P::Subpixel: Primitive + Into<f32>,
{
    let mut m = Measured {
        darkest: Histogram::new(),
        brightest: Histogram::new(),
        luma: Histogram::new(),
        edges: Histogram::new(),
        flat: 0,
        judged: 0,
        grayish: 0,
        gray: 0,
        red: 0.0,
        blue: 0.0,
    };
    let n = P::CHANNEL_COUNT as usize;
    let colors = if n >= 3 { 3 } else { 1 };
    let (w, h) = (img.width() as usize, img.height() as usize);
    let max: f32 = P::Subpixel::DEFAULT_MAX_VALUE.into();
    let step = ((w * h) as f64 / 1e6).sqrt().ceil().max(1.0) as usize;
    let far = (w / 150).max(3);
    let solid = |px: &[P::Subpixel]| n == colors || px[colors] == P::Subpixel::DEFAULT_MAX_VALUE;
    for row in img.as_raw().chunks_exact((w * n).max(1)).step_by(step) {
        for x in (0..w).step_by(step) {
            let px = &row[x * n..(x + 1) * n];
            if n > colors && px[colors] == P::Subpixel::DEFAULT_MIN_VALUE {
                continue;
            }
            let rgb = [0, 1, 2].map(|c| (px[c.min(colors - 1)].into() / max).clamp(0.0, 1.0));
            let (lo, hi) = (rgb[0].min(rgb[1]).min(rgb[2]), rgb[0].max(rgb[1]).max(rgb[2]));
            let l = luma(px, max).clamp(0.0, 1.0);
            m.darkest.add(lo);
            m.brightest.add(hi);
            m.luma.add(l);
            if (0.25..0.97).contains(&hi) && hi - lo < 0.12 * hi {
                m.grayish += 1;
                m.gray += u32::from(hi - lo <= 0.015 * hi);
                m.red += (rgb[0] / rgb[1]).ln() as f64;
                m.blue += (rgb[2] / rgb[1]).ln() as f64;
            }
            if x < 3 || x + 4 > w {
                continue;
            }
            let near = &row[(x - 3) * n..(x + 4) * n];
            if hi < 1.0 && lo > 0.0 && x + far < w {
                m.judged += 1;
                m.flat += u32::from(near[3 * n..].chunks_exact(n).all(|p| p == px) && row[(x + far) * n..(x + far + 1) * n] == *px);
            }
            if !near.chunks_exact(n).all(solid) {
                continue;
            }
            let l: [f32; 7] = std::array::from_fn(|i| luma(&near[i * n..(i + 1) * n], max));
            let rise = (l[6] - l[0]).abs();
            if rise > 0.15 {
                let steepest = l.windows(2).map(|p| (p[1] - p[0]).abs()).fold(0.0, f32::max);
                m.edges.add((steepest / rise).min(1.0));
            }
        }
    }
    m
}

impl Measured {
    fn auto(&self) -> Auto {
        let mut auto = Auto::default();
        // Too little to go by, or a drawing, logo or screenshot whose colours are meant.
        if self.luma.total < 64 || self.flat * 2 > self.judged {
            return auto;
        }
        // Stretch a dull range most of the way. Pictures that already use nearly all of it stay.
        let (lo, hi) = (self.darkest.at(0.001), self.brightest.at(0.999));
        auto.black = (0.8 * (lo - 0.03)).clamp(0.0, 0.15);
        auto.white = (1.0 - 0.8 * (0.95 - hi)).clamp(0.75, 1.0);
        let middle = auto.level(self.luma.at(0.5));
        if middle < 0.3 {
            auto.gamma = (1.0 - 0.8 * (0.3 - middle)).max(0.82);
        }
        auto.gains = self.gains();
        // One step takes half or more of a crisp edge, and a third of one blurred by 1.6 pixels.
        if self.edges.total > 200 {
            auto.sharpen = ((0.45 - self.edges.at(0.5)) / 0.15).clamp(0.0, 1.0) * 0.6;
        }
        auto
    }

    /// A cast shows in things that should be grey. If there are few of them, or some are
    /// grey already, the colours are taken as meant.
    fn gains(&self) -> [f32; 3] {
        let share = self.grayish as f32 / self.luma.total as f32;
        if share < 0.1 || self.gray * 10 > self.grayish {
            return [1.0; 3];
        }
        let sure = ((share - 0.1) / 0.2).min(1.0);
        let gain = |sum: f64| {
            let cast = (sum / self.grayish as f64) as f32;
            if cast.abs() < 0.012 { 1.0 } else { (-0.6 * cast * sure).clamp(-0.05, 0.05).exp() }
        };
        let gains = [gain(self.red), 1.0, gain(self.blue)];
        if gains == [1.0; 3] { gains } else { balanced(gains) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{GenericImageView, Luma, LumaA, Rgb, RgbImage, Rgba};

    /// A photo-like scene using the full range: soft shapes, texture, a few crisp
    /// edges, colours that average out to grey, and fine noise.
    fn scene() -> RgbImage {
        let mut seed = 0x9E37_79B9u32;
        RgbImage::from_fn(320, 240, |x, y| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let noise = (seed % 7) as f32 - 3.0;
            let (fx, fy) = (x as f32, y as f32);
            let mut v = 128.0 + 150.0 * (fx / 41.0).sin() * (fy / 33.0).cos();
            if (x / 40 + y / 40) % 3 == 0 {
                v = 255.0 - v;
            }
            let hue = 26.0 * ((fx / 60.0).cos() + (fy / 45.0).sin());
            Rgb([v + hue + noise, v + noise, v - hue + noise].map(|c| c.clamp(0.0, 255.0) as u8))
        })
    }

    fn map(img: &RgbImage, f: impl Fn(usize, f32) -> f32) -> RgbImage {
        let mut out = img.clone();
        for px in out.pixels_mut() {
            for c in 0..3 {
                px[c] = (f(c, px[c] as f32 / 255.0) * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
        out
    }

    fn run(img: RgbImage, a: Adjust) -> RgbImage {
        let img = DynamicImage::ImageRgb8(img);
        match a.plan(&img) {
            Some(plan) => plan.apply(img).into_rgb8(),
            None => img.into_rgb8(),
        }
    }

    const AUTO: Adjust = Adjust { auto: true, brightness: 0.0, contrast: 0.0, temperature: 0.0, tint: 0.0, sharpness: 0.0 };

    fn mean(img: &RgbImage) -> [f32; 3] {
        let n = (img.width() * img.height()) as f32;
        let mut sum = [0.0f32; 3];
        for px in img.pixels() {
            for c in 0..3 {
                sum[c] += px[c] as f32;
            }
        }
        sum.map(|s| s / n)
    }

    /// Mean absolute difference in 8-bit steps.
    fn distance(a: &RgbImage, b: &RgbImage) -> f32 {
        a.as_raw().iter().zip(b.as_raw()).map(|(a, b)| a.abs_diff(*b) as f32).sum::<f32>() / a.as_raw().len() as f32
    }

    fn range(img: &RgbImage) -> (u8, u8) {
        let mut all: Vec<u8> = img.as_raw().clone();
        all.sort_unstable();
        (all[all.len() / 200], all[all.len() - all.len() / 200])
    }

    fn count(img: &RgbImage, v: u8) -> usize {
        img.as_raw().iter().filter(|c| **c == v).count()
    }

    #[test]
    fn auto_leaves_a_good_picture_alone() {
        let good = scene();
        let out = run(good.clone(), AUTO);
        assert!(distance(&good, &out) < 0.5, "changed by {}", distance(&good, &out));
        // A bit less than the full range is still good.
        let good = map(&good, |_, v| 0.02 + v * 0.94);
        assert!(distance(&good, &run(good.clone(), AUTO)) < 1.5);
    }

    #[test]
    fn auto_brings_back_a_dull_picture_without_clipping_or_shifting_colours() {
        let dull = map(&scene(), |_, v| 0.22 + v * 0.5);
        let out = run(dull.clone(), AUTO);
        let ((lo, hi), (lo2, hi2)) = (range(&dull), range(&out));
        assert!((hi2 - lo2) as f32 > (hi - lo) as f32 * 1.25, "{lo}-{hi} became {lo2}-{hi2}");
        assert_eq!((count(&out, 255), count(&out, 0)), (0, 0));
        let (a, b) = (mean(&dull), mean(&out));
        assert!(((a[0] - a[2]) - (b[0] - b[2])).abs() < 3.0, "{a:?} {b:?}");
    }

    #[test]
    fn auto_never_adds_white_or_black() {
        // Half of the highlights are blown already, the rest lies just below.
        let bright = map(&scene(), |_, v| (0.35 + v * 0.75).min(1.0));
        let dark = map(&scene(), |_, v| v * 0.3);
        for img in [bright, dark] {
            let out = run(img.clone(), AUTO);
            for (a, b) in img.as_raw().iter().zip(out.as_raw()) {
                assert!((*b != 255 || *a == 255) && (*b != 0 || *a == 0), "{a} became {b}");
            }
        }
    }

    #[test]
    fn auto_reduces_a_mild_cast_and_keeps_a_strong_one() {
        // Grey things under slightly blue light.
        let gray = map(&scene(), |_, v| v);
        let gray = RgbImage::from_fn(320, 240, |x, y| { let v = gray.get_pixel(x, y)[1]; Rgb([v, v, v]) });
        let mild = map(&gray, |c, v| v * [0.95, 0.98, 1.0][c]);
        let cast = |i: &RgbImage| { let m = mean(i); (m[2] - m[0]) / m[1] };
        let (before, after) = (cast(&mild), cast(&run(mild.clone(), AUTO)));
        assert!(after < before * 0.6 && after > 0.0, "{before} became {after}");
        // An evening sun: the light is the picture.
        let sunset = map(&scene(), |c, v| v * [1.0, 0.72, 0.45][c]);
        let (before, after) = (cast(&sunset), cast(&run(sunset.clone(), AUTO)));
        assert!((after - before).abs() < 0.03, "{before} became {after}");
    }

    #[test]
    fn auto_keeps_drawings_and_screenshots() {
        let logo = RgbImage::from_fn(200, 100, |x, y| if (x / 25 + y / 25) % 2 == 0 { Rgb([60, 90, 140]) } else { Rgb([180, 170, 150]) });
        assert_eq!(run(logo.clone(), AUTO), logo);
        assert_eq!(run(RgbImage::from_pixel(2, 2, Rgb([90, 90, 90])), AUTO), RgbImage::from_pixel(2, 2, Rgb([90, 90, 90])));
    }

    /// Sum of the squared steps between neighbours: how crisp a picture is.
    fn crispness(img: &RgbImage) -> f32 {
        (0..img.height()).flat_map(|y| (1..img.width()).map(move |x| (x, y))).map(|(x, y)| img.get_pixel(x, y)[1].abs_diff(img.get_pixel(x - 1, y)[1]) as f32).map(|d| d * d).sum()
    }

    #[test]
    fn auto_sharpens_only_soft_pictures() {
        let crisp = scene();
        let soft = image::imageops::blur(&crisp, 1.6);
        let gain = |i: &RgbImage| crispness(&run(i.clone(), AUTO)) / crispness(i);
        assert!(gain(&soft) > 1.05 && gain(&soft) < 1.4, "{}", gain(&soft));
        assert!((gain(&crisp) - 1.0).abs() < 0.01, "{}", gain(&crisp));
    }

    #[test]
    fn each_slider_does_what_it_says() {
        let img = scene();
        let m = |a: Adjust| mean(&run(img.clone(), a));
        let base = mean(&img);
        let zero = Adjust::default();
        assert!(m(Adjust { brightness: 40.0, ..zero })[1] > base[1] + 10.0);
        assert!(m(Adjust { brightness: -40.0, ..zero })[1] < base[1] - 10.0);
        let spread = |a: Adjust| { let (lo, hi) = range(&map(&run(img.clone(), a), |_, v| v)); hi - lo };
        let mid = |a: Adjust| run(img.clone(), a).as_raw().iter().map(|v| v.abs_diff(128) as f32).sum::<f32>();
        assert!(mid(Adjust { contrast: 50.0, ..zero }) > mid(zero) * 1.05);
        assert!(spread(Adjust { contrast: -50.0, ..zero }) < spread(zero));
        let warm = m(Adjust { temperature: 50.0, ..zero });
        assert!(warm[0] > base[0] + 3.0 && warm[2] < base[2] - 3.0 && (warm[1] - base[1]).abs() < 8.0, "{base:?} {warm:?}");
        let magenta = m(Adjust { tint: 50.0, ..zero });
        assert!(magenta[1] < base[1] - 2.0 && magenta[0] > base[0]);
        assert!(crispness(&run(img.clone(), Adjust { sharpness: 60.0, ..zero })) > crispness(&img) * 1.1);
        // Out of range and broken values cannot do harm.
        run(img.clone(), Adjust { brightness: f32::NAN, contrast: 1e9, sharpness: -5.0, ..zero });
        assert!(Adjust { sharpness: -5.0, ..zero }.plan(&DynamicImage::ImageRgb8(img)).is_none());
    }

    #[test]
    fn depth_transparency_and_greyscale_stay() {
        let a = Adjust { auto: true, brightness: 20.0, contrast: 30.0, temperature: 60.0, tint: -20.0, sharpness: 80.0 };
        let wave = |x: u32, y: u32| 20_000 + ((x * 1777 + y * 911) % 23_000) as u16;
        let deep = DynamicImage::ImageRgb16(ImageBuffer::from_fn(64, 64, |x, y| Rgb([wave(x, y), wave(y, x), wave(x + y, x)])));
        let out = a.plan(&deep).unwrap().apply(deep);
        assert!(matches!(out, DynamicImage::ImageRgb16(_)));
        let values: std::collections::HashSet<u16> = out.as_rgb16().unwrap().as_raw().iter().copied().collect();
        assert!(values.len() > 1000 && values.iter().any(|v| v % 257 != 0), "still 16 bits deep");

        let clear = DynamicImage::ImageRgba8(ImageBuffer::from_fn(64, 64, |x, y| Rgba([(x * 3) as u8 + 30, (y * 3) as u8 + 20, 90, if x < 16 { 0 } else { (x * 4) as u8 }])));
        let out = a.plan(&clear).unwrap().apply(clear.clone());
        for (x, y, px) in clear.pixels() {
            assert_eq!(px[3], out.get_pixel(x, y)[3]);
            assert!(px[3] != 0 || px == out.get_pixel(x, y), "invisible pixels are left alone");
        }

        let gray = DynamicImage::ImageLumaA8(ImageBuffer::from_fn(64, 64, |x, y| LumaA([(x * 2 + y) as u8, 200])));
        assert!(matches!(a.plan(&gray).unwrap().apply(gray), DynamicImage::ImageLumaA8(_)));
        let tinted = DynamicImage::ImageLuma8(ImageBuffer::from_fn(8, 8, |x, _| Luma([x as u8 * 30])));
        let same = Adjust { temperature: 80.0, ..Default::default() }.plan(&tinted).unwrap().apply(tinted.clone());
        assert_eq!(same, tinted, "greyscale has no colour temperature");
    }

    #[test]
    fn edges_next_to_transparency_get_no_fringe() {
        // White next to invisible black.
        let img = DynamicImage::ImageRgba8(ImageBuffer::from_fn(32, 8, |x, _| if x < 16 { Rgba([0, 0, 0, 0]) } else { Rgba([200, 200, 200, 255]) }));
        let out = Adjust { sharpness: 100.0, ..Default::default() }.plan(&img).unwrap().apply(img.clone());
        assert_eq!(out, img);
    }
}
