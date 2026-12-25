//! EXIF Orientation baking.
//!
//! Phones often store pixels sideways and record the intended rotation in the
//! EXIF Orientation tag (1–8). Metadata is stripped on export, so the rotation
//! must be applied to the pixels first or portrait photos would save sideways.
//! Every transform here is an exact pixel remap (rotate by 90° steps and/or
//! mirror), so it loses no image data.

use image::DynamicImage;

/// The EXIF orientation of a decoded file, 1 (normal) when absent or invalid.
pub fn read(exif: Option<&exif::Exif>) -> u16 {
    exif.and_then(|e| e.get_field(exif::Tag::Orientation, exif::In::PRIMARY))
        .and_then(|f| f.value.get_uint(0))
        .map(|v| v as u16)
        .filter(|v| (1..=8).contains(v))
        .unwrap_or(1)
}

/// Rotate / mirror `img` so it displays upright with orientation 1.
///
/// | tag | stored as            | fix                     |
/// |-----|----------------------|-------------------------|
/// | 1   | upright              | –                       |
/// | 2   | mirrored             | flip horizontal         |
/// | 3   | upside down          | rotate 180°             |
/// | 4   | mirrored upside down | flip vertical           |
/// | 5   | mirrored, rotated    | rotate 90° CW + flip H  |
/// | 6   | rotated 90° CCW      | rotate 90° CW           |
/// | 7   | mirrored, rotated    | rotate 270° CW + flip H |
/// | 8   | rotated 90° CW       | rotate 270° CW          |
pub fn apply(img: DynamicImage, orientation: u16) -> DynamicImage {
    match orientation {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    }
}

/// Display dimensions after orientation (5–8 swap width and height).
pub fn oriented_dimensions(width: u32, height: u32, orientation: u16) -> (u32, u32) {
    if (5..=8).contains(&orientation) {
        (height, width)
    } else {
        (width, height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    /// 2×1 image: red on the left, blue on the right.
    fn sample() -> DynamicImage {
        let mut img = RgbImage::new(2, 1);
        img.put_pixel(0, 0, Rgb([255, 0, 0]));
        img.put_pixel(1, 0, Rgb([0, 0, 255]));
        DynamicImage::ImageRgb8(img)
    }

    #[test]
    fn rotations_swap_dimensions() {
        for o in 5..=8 {
            let out = apply(sample(), o);
            assert_eq!((out.width(), out.height()), (1, 2), "orientation {o}");
        }
        for o in 1..=4 {
            let out = apply(sample(), o);
            assert_eq!((out.width(), out.height()), (2, 1), "orientation {o}");
        }
    }

    #[test]
    fn orientation_6_rotates_clockwise() {
        // Stored rotated 90° CCW: after a CW turn the left pixel ends up on top.
        let out = apply(sample(), 6).to_rgb8();
        assert_eq!(out.get_pixel(0, 0), &Rgb([255, 0, 0]));
        assert_eq!(out.get_pixel(0, 1), &Rgb([0, 0, 255]));
    }

    #[test]
    fn orientation_2_mirrors() {
        let out = apply(sample(), 2).to_rgb8();
        assert_eq!(out.get_pixel(0, 0), &Rgb([0, 0, 255]));
    }
}
