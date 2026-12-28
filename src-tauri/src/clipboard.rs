//! Pasting pictures: image files copied in the file manager, or bare image
//! data (screenshots, "copy image"), which gets a working copy in the app's
//! cache folder because everything downstream reads files.
//!
//! Each running app owns one folder there, claimed by a locked `<id>.lock`
//! file beside it. It is emptied when the app closes; folders whose lock is
//! free belong to a crashed run and are emptied at the next start. Only
//! `pasted-*.png` files inside such a folder are ever deleted.

use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{DynamicImage, RgbaImage};

use crate::error::{ApiError, ApiResult};

pub enum Clip {
    Files(Vec<PathBuf>),
    Picture(DynamicImage),
}

/// What is on the clipboard now. Files win over image data: macOS puts a
/// copied file's icon there as well. Blocking, and never to be called on the
/// main thread, which has to answer when the app itself owns the clipboard.
pub fn read() -> ApiResult<Clip> {
    let mut clipboard = arboard::Clipboard::new().map_err(clipboard_error)?;
    if let Ok(files) = clipboard.get().file_list() {
        if !files.is_empty() {
            return Ok(Clip::Files(files));
        }
    }
    let data = clipboard.get_image().map_err(clipboard_error)?;
    let image = RgbaImage::from_raw(data.width as u32, data.height as u32, data.bytes.into_owned())
        .filter(|i| i.width() > 0 && i.height() > 0)
        .ok_or_else(|| ApiError::new("The picture on the clipboard can't be read."))?;
    Ok(Clip::Picture(without_empty_alpha(image)))
}

/// Put text on the clipboard. On Linux it is handed out from here, for as long as `keep` holds on to it.
pub fn write_text(keep: &mut Option<arboard::Clipboard>, text: String) -> ApiResult<()> {
    let failed = |e: arboard::Error| match e {
        arboard::Error::ClipboardOccupied => clipboard_error(e),
        e => ApiError::new(format!("Can't write to the clipboard: {e}")),
    };
    if keep.is_none() {
        *keep = Some(arboard::Clipboard::new().map_err(failed)?);
    }
    keep.as_mut().expect("opened above").set_text(text).map_err(failed)
}

fn clipboard_error(e: arboard::Error) -> ApiError {
    match e {
        arboard::Error::ContentNotAvailable => ApiError::with_code("There is no picture on the clipboard.", "empty"),
        arboard::Error::ClipboardOccupied => ApiError::new("Another app is using the clipboard. Try again."),
        arboard::Error::ConversionFailure => ApiError::new("The picture on the clipboard can't be read."),
        e => ApiError::new(format!("Can't read the clipboard: {e}")),
    }
}

/// Most copied pictures are opaque. Some Windows apps leave the alpha channel
/// at zero throughout, which would make the picture invisible.
fn without_empty_alpha(image: RgbaImage) -> DynamicImage {
    let alpha = image.get_pixel(0, 0)[3];
    let image = DynamicImage::ImageRgba8(image);
    let unused = matches!(alpha, 0 | 255) && image.as_rgba8().is_some_and(|i| i.pixels().all(|p| p[3] == alpha));
    if unused { DynamicImage::ImageRgb8(image.into_rgb8()) } else { image }
}

/// This run's folder of working copies.
pub struct PastedDir {
    dir: PathBuf,
    lock_path: PathBuf,
    /// Locked for as long as the app runs.
    lock: Option<File>,
}

const PREFIX: &str = "pasted-";

impl PastedDir {
    pub fn create(root: &Path) -> std::io::Result<Self> {
        fs::create_dir_all(root)?;
        let id = uuid::Uuid::new_v4().simple().to_string();
        let lock_path = root.join(format!("{id}.lock"));
        let lock = OpenOptions::new().write(true).create_new(true).open(&lock_path)?;
        lock.try_lock()?;
        let dir = root.join(id);
        fs::create_dir(&dir)?;
        Ok(Self { dir, lock_path, lock: Some(lock) })
    }

    /// Save a picture as `pasted-<stamp>.png` and return its path.
    pub fn save(&self, image: &DynamicImage, stamp: &str) -> Result<PathBuf, String> {
        let valid = !stamp.is_empty() && stamp.len() <= 40 && stamp.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
        let stem = format!("{PREFIX}{}", if valid { stamp } else { "image" });
        let (path, file) = (1..)
            .find_map(|n| {
                let name = if n == 1 { format!("{stem}.png") } else { format!("{stem}_{n}.png") };
                let path = self.dir.join(name);
                match OpenOptions::new().write(true).create_new(true).open(&path) {
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => None,
                    file => Some(file.map(|f| (path, f))),
                }
            })
            .expect("some name is free")
            .map_err(|e| format!("cannot save the pasted picture: {e}"))?;
        let mut out = BufWriter::new(file);
        image
            .write_with_encoder(PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Adaptive))
            .map_err(|e| e.to_string())
            .and_then(|()| out.flush().map_err(|e| e.to_string()))
            .map_err(|e| {
                let _ = fs::remove_file(&path);
                format!("cannot save the pasted picture: {e}")
            })?;
        Ok(path)
    }
}

impl Drop for PastedDir {
    fn drop(&mut self) {
        remove_copies(&self.dir);
        self.lock = None;
        let _ = fs::remove_file(&self.lock_path);
    }
}

/// Remove what crashed runs left behind. Folders of other running apps are locked.
pub fn remove_stale(root: &Path) {
    for entry in fs::read_dir(root).into_iter().flatten().flatten() {
        let lock_path = entry.path();
        let ours = lock_path.extension().is_some_and(|e| e == "lock")
            && lock_path.file_stem().and_then(|s| s.to_str()).is_some_and(|s| uuid::Uuid::try_parse(s).is_ok());
        if !ours || !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let Ok(lock) = OpenOptions::new().write(true).open(&lock_path) else { continue };
        if lock.try_lock().is_ok() {
            remove_copies(&lock_path.with_extension(""));
            drop(lock);
            let _ = fs::remove_file(&lock_path);
        }
    }
}

/// Delete the working copies in `dir`, then `dir` itself if nothing else is in it.
fn remove_copies(dir: &Path) {
    // A link could lead to a folder of the user's.
    if !fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()) {
        return;
    }
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let copy = name.to_str().is_some_and(|n| n.starts_with(PREFIX) && n.ends_with(".png"));
        if copy && entry.file_type().is_ok_and(|t| t.is_file()) {
            let _ = fs::remove_file(entry.path());
        }
    }
    let _ = fs::remove_dir(dir);
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn temp_root() -> PathBuf {
        std::env::temp_dir().join(format!("img-forge-test-paste-{}", uuid::Uuid::new_v4().simple()))
    }

    #[test]
    fn copies_are_named_apart_and_removed_with_their_folder() {
        let root = temp_root();
        let image = DynamicImage::new_rgb8(3, 2);
        let pasted = PastedDir::create(&root).unwrap();
        let a = pasted.save(&image, "2026-12-23_14-03-22").unwrap();
        let b = pasted.save(&image, "2026-12-23_14-03-22").unwrap();
        let c = pasted.save(&image, "../../evil").unwrap();
        let name = |p: &Path| p.file_name().unwrap().to_str().unwrap().to_string();
        assert_eq!([name(&a), name(&b), name(&c)], ["pasted-2026-12-23_14-03-22.png", "pasted-2026-12-23_14-03-22_2.png", "pasted-image.png"]);
        assert!([&a, &b, &c].iter().all(|p| p.parent() == a.parent() && image::open(p).unwrap() == image));
        drop(pasted);
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn stale_cleanup_spares_running_apps_and_foreign_files() {
        let root = temp_root();
        let image = DynamicImage::new_rgb8(3, 2);
        let running = PastedDir::create(&root).unwrap();
        let kept = running.save(&image, "a").unwrap();
        // A crashed run: its lock is gone, its files are not.
        let mut crashed = PastedDir::create(&root).unwrap();
        let stale = crashed.save(&image, "b").unwrap();
        crashed.lock = None;
        std::mem::forget(crashed);
        let foreign = stale.with_file_name("holiday.png");
        fs::write(&foreign, b"x").unwrap();
        // Neither names of another shape nor unlocked folders without a lock file are ours.
        let other = root.join("notes.lock");
        fs::write(&other, b"x").unwrap();

        remove_stale(&root);
        assert!(kept.exists() && foreign.exists() && other.exists() && !stale.exists());
        drop(running);
        assert!(!kept.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_never_follows_links() {
        let root = temp_root();
        let photos = root.join("photos");
        fs::create_dir_all(&photos).unwrap();
        fs::write(photos.join("pasted-mine.png"), b"x").unwrap();
        let id = uuid::Uuid::new_v4().simple().to_string();
        fs::write(root.join(format!("{id}.lock")), b"").unwrap();
        std::os::unix::fs::symlink(&photos, root.join(&id)).unwrap();
        remove_stale(&root);
        assert!(photos.join("pasted-mine.png").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn unused_alpha_is_dropped_and_real_alpha_kept() {
        let with = |a: u8, b: u8| without_empty_alpha(RgbaImage::from_fn(2, 1, |x, _| Rgba([9, 8, 7, if x == 0 { a } else { b }])));
        assert!(!with(255, 255).color().has_alpha());
        assert_eq!(with(0, 0).to_rgb8().get_pixel(1, 0).0, [9, 8, 7]);
        assert!(with(0, 255).color().has_alpha() && with(255, 90).color().has_alpha() && with(90, 90).color().has_alpha());
    }
}
