//! Watch folder: pictures that appear in it are handed to the window, which
//! converts them, once they have finished copying. The folder is polled (which
//! also works on network drives) and only ever read.
//!
//! What was there when watching began is left alone, and so is everything this
//! app wrote itself, so a watched output folder cannot feed itself.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::error::{ApiError, ApiResult};
use crate::imaging::pipeline::DEFAULT_OUT_DIR;
use crate::imaging::{is_supported, probe};

pub const STATUS_EVENT: &str = "watch://status";
/// Finished pictures; the payload is a list of paths.
pub const FOUND_EVENT: &str = "watch://found";

const POLL: Duration = Duration::from_secs(2);
/// How long a file must stay unchanged before it counts as copied.
const SETTLE: Duration = Duration::from_secs(10);
/// A folder that takes longer than this to list is reported as unreachable.
const LIST_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_DEPTH: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    #[default]
    Off,
    Starting,
    Watching,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Status {
    phase: Phase,
    /// Pictures that are still being copied.
    copying: usize,
    /// Names of pictures that stopped changing but cannot be read.
    unreadable: Vec<String>,
}

#[derive(Default)]
pub struct Watch {
    /// Tells the watching thread what to watch; it starts with the first folder.
    folder: Mutex<Option<mpsc::Sender<Option<PathBuf>>>>,
    outputs: Mutex<HashMap<PathBuf, u64>>,
}

impl Watch {
    /// Remember a file this app has written, with its size.
    pub fn wrote(&self, path: &Path, size: u64) {
        self.outputs.lock().unwrap_or_else(|e| e.into_inner()).insert(real(path), size);
    }

    pub fn is_own(&self, path: &Path, sig: &Sig) -> bool {
        self.outputs.lock().unwrap_or_else(|e| e.into_inner()).get(&real(path)) == Some(&sig.size)
    }
}

/// The same file can be reached by several names.
fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Watch `dir`, or nothing.
#[tauri::command]
pub fn watch_folder(app: AppHandle, watch: tauri::State<'_, Watch>, dir: Option<String>) -> ApiResult<()> {
    let dir = dir.map(PathBuf::from);
    if dir.as_deref().is_some_and(|d| !d.is_absolute()) {
        return Err(ApiError::new("Choose a folder to watch"));
    }
    let mut folder = watch.folder.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(tell) = folder.as_ref() {
        let _ = tell.send(dir);
    } else if dir.is_some() {
        let (tell, told) = mpsc::channel();
        let _ = tell.send(dir);
        std::thread::spawn(move || run(&app, &told));
        *folder = Some(tell);
    }
    Ok(())
}

/// What identifies a version of a file: it changes while the file is copied and
/// stays the same when the file is moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sig {
    pub size: u64,
    pub modified: Option<SystemTime>,
}

pub fn sig(path: &Path) -> Option<Sig> {
    let m = std::fs::metadata(path).ok()?;
    m.is_file().then(|| Sig { size: m.len(), modified: m.modified().ok() })
}

/// One look at the folder.
struct Listing {
    files: Vec<(PathBuf, Sig)>,
    /// The filesystem the folder is on, where the platform tells.
    volume: Option<u64>,
}

/// Lists the pictures in `dir` and its subfolders; None if it cannot be read.
fn list(dir: &Path) -> Option<Listing> {
    fn walk(dir: &Path, out: &mut Vec<(PathBuf, Sig)>, depth: usize) -> std::io::Result<()> {
        for e in std::fs::read_dir(dir)?.flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') || name == DEFAULT_OUT_DIR {
                continue;
            }
            let p = e.path();
            // file_type does not follow links, so linked folders cannot loop.
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                if depth < MAX_DEPTH {
                    let _ = walk(&p, out, depth + 1);
                }
            } else if is_supported(&p) {
                out.extend(sig(&p).map(|s| (p, s)));
            }
        }
        Ok(())
    }
    #[cfg(unix)]
    let volume = {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(dir).ok().map(|m| m.dev())
    };
    #[cfg(not(unix))]
    let volume = None;
    let mut files = Vec::new();
    walk(dir, &mut files, 0).ok()?;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Some(Listing { files, volume })
}

struct Pending {
    sig: Sig,
    since: Instant,
    /// Could not be read although it stopped changing; tried again when it changes.
    unreadable: bool,
}

/// Decides which files are new and complete. Knows nothing about the app around it.
struct Tracker {
    dir: PathBuf,
    /// Files that were there from the start or have been dealt with. Entries stay
    /// when a file disappears, so a drive that is reconnected brings nothing back.
    known: HashMap<PathBuf, Sig>,
    pending: HashMap<PathBuf, Pending>,
    present: HashSet<PathBuf>,
    volumes: HashSet<Option<u64>>,
}

impl Tracker {
    fn new(dir: PathBuf) -> Self {
        Tracker {
            dir,
            known: HashMap::new(),
            pending: HashMap::new(),
            present: HashSet::new(),
            volumes: HashSet::new(),
        }
    }

    /// The folder cannot be read: nothing is present, nothing is forgotten.
    fn missing(&mut self) {
        self.present.clear();
        self.pending.clear();
    }

    /// Takes in a listing and returns the files that are ready to be added.
    fn observe(&mut self, l: &Listing, own: impl Fn(&Path, &Sig) -> bool, now: Instant) -> Vec<(PathBuf, Sig)> {
        let is_known = |known: &HashMap<PathBuf, Sig>, p: &Path, s: &Sig| known.get(p).is_some_and(|k| k.size == s.size);
        // A volume seen for the first time is a fresh start: at the beginning, and
        // when a drive is mounted over an empty folder. One that still holds files
        // we know is the old drive under a new number.
        if self.volumes.insert(l.volume) && !l.files.iter().any(|(p, s)| is_known(&self.known, p, s)) {
            self.known.extend(l.files.iter().cloned());
        }

        let present: HashSet<PathBuf> = l.files.iter().map(|(p, _)| p.clone()).collect();
        self.pending.retain(|p, _| present.contains(p));
        let mut ready = Vec::new();
        for (p, s) in &l.files {
            // Known files may change in place (tagging, for example). One that was
            // gone and is back with another size is a new file under an old name.
            let stayed = self.known.contains_key(p) && self.present.contains(p);
            let moved = || self.known.iter().any(|(k, ks)| ks == s && !present.contains(k));
            if stayed || is_known(&self.known, p, s) || own(p, s) || (!self.pending.contains_key(p) && moved()) {
                self.known.insert(p.clone(), *s);
                self.pending.remove(p);
                continue;
            }
            let e = self.pending.entry(p.clone()).or_insert(Pending { sig: *s, since: now, unreadable: false });
            if e.sig != *s {
                *e = Pending { sig: *s, since: now, unreadable: false };
            } else if s.size > 0 && !e.unreadable && now.duration_since(e.since) >= SETTLE {
                ready.push((p.clone(), *s));
            }
        }
        // A pending file is not known yet, so its old name must not linger.
        self.known.retain(|p, _| !self.pending.contains_key(p));
        self.present = present;
        ready
    }

    fn settle(&mut self, p: &Path, s: Sig) {
        self.pending.remove(p);
        self.known.insert(p.to_path_buf(), s);
    }

    fn reject(&mut self, p: &Path) {
        if let Some(e) = self.pending.get_mut(p) {
            e.unreadable = true;
        }
    }

    fn names(&self, unreadable: bool) -> Vec<String> {
        let mut v: Vec<String> =
            self.pending.iter().filter(|(_, e)| e.unreadable == unreadable).map(|(p, _)| file_name(p)).collect();
        v.sort();
        v
    }
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn run(app: &AppHandle, told: &mpsc::Receiver<Option<PathBuf>>) {
    let mut last = Status::default();
    let mut say = |status: Status| {
        if status != last {
            let _ = app.emit(STATUS_EVENT, &status);
            last = status;
        }
    };
    let phase = |phase| Status { phase, ..Default::default() };
    let mut tracker: Option<Tracker> = None;
    let mut pause = POLL;
    loop {
        let news = if tracker.is_some() { told.recv_timeout(pause) } else { told.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected) };
        match news {
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Ok(dir) => {
                // Only the newest wish counts.
                let dir = told.try_iter().last().unwrap_or(dir);
                if dir.as_ref() != tracker.as_ref().map(|t| &t.dir) {
                    say(phase(if dir.is_some() { Phase::Starting } else { Phase::Off }));
                    tracker = dir.map(Tracker::new);
                }
            }
        }
        let Some(t) = tracker.as_mut() else { continue };
        let began = Instant::now();
        let (done, listed) = mpsc::channel();
        let dir = t.dir.clone();
        std::thread::spawn(move || done.send(list(&dir)));
        // A dead network drive can block for minutes; never start a second listing meanwhile.
        let listing = loop {
            match listed.recv_timeout(LIST_TIMEOUT) {
                Ok(listing) => break listing,
                Err(mpsc::RecvTimeoutError::Timeout) => say(phase(Phase::Missing)),
                Err(mpsc::RecvTimeoutError::Disconnected) => break None,
            }
        };
        let Some(listing) = listing else {
            t.missing();
            say(phase(Phase::Missing));
            continue;
        };
        let watch = app.state::<Watch>();
        let found: Vec<PathBuf> = t
            .observe(&listing, |p, s| watch.is_own(p, s), Instant::now())
            .into_iter()
            .filter_map(|(path, before)| take(t, path, before))
            .collect();
        say(Status { phase: Phase::Watching, copying: t.names(false).len(), unreadable: t.names(true) });
        if !found.is_empty() {
            let _ = app.emit(FOUND_EVENT, &found);
        }
        // Folders that are slow to list are looked at less often.
        pause = POLL.max(began.elapsed() * 5);
    }
}

/// `path` if it can be read and is still the file that was seen.
fn take(t: &mut Tracker, path: PathBuf, before: Sig) -> Option<PathBuf> {
    let readable = probe::load(&path).is_ok();
    if sig(&path) != Some(before) {
        return None;
    }
    if !readable {
        t.reject(&path);
        return None;
    }
    t.settle(&path, before);
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Sim {
        t: Tracker,
        now: Instant,
        volume: Option<u64>,
    }

    impl Sim {
        fn new() -> Self {
            Sim { t: Tracker::new("/w".into()), now: Instant::now(), volume: Some(1) }
        }

        /// One look at the folder `secs` later. Files are (name, size); the size
        /// doubles as the modification time.
        fn see(&mut self, secs: u64, files: &[(&str, u64)]) -> Vec<String> {
            self.see_own(secs, files, &[])
        }

        fn see_own(&mut self, secs: u64, files: &[(&str, u64)], own: &[&str]) -> Vec<String> {
            self.now += Duration::from_secs(secs);
            let files = files.iter().map(|(n, s)| (Path::new("/w").join(n), Self::sig(*s))).collect();
            let l = Listing { files, volume: self.volume };
            let ready = self.t.observe(&l, |p, _| own.contains(&file_name(p).as_str()), self.now);
            for (p, s) in &ready {
                self.t.settle(p, *s);
            }
            ready.iter().map(|(p, _)| file_name(p)).collect()
        }

        fn sig(n: u64) -> Sig {
            Sig { size: n, modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(n)) }
        }
    }

    const NONE: Vec<String> = vec![];

    #[test]
    fn only_new_files_that_stopped_changing_are_taken_and_only_once() {
        let mut s = Sim::new();
        assert_eq!(s.see(0, &[("old.jpg", 5)]), NONE);
        assert_eq!(s.see(60, &[("old.jpg", 5), ("new.jpg", 0)]), NONE);
        assert_eq!(s.see(60, &[("old.jpg", 5), ("new.jpg", 0)]), NONE, "empty files are never ready");
        assert_eq!(s.see(2, &[("old.jpg", 5), ("new.jpg", 10)]), NONE);
        assert_eq!(s.see(9, &[("old.jpg", 5), ("new.jpg", 20)]), NONE, "still growing");
        assert_eq!(s.see(9, &[("old.jpg", 5), ("new.jpg", 20)]), NONE);
        assert_eq!(s.see(2, &[("old.jpg", 5), ("new.jpg", 20)]), ["new.jpg"]);
        assert_eq!(s.see(60, &[("old.jpg", 5), ("new.jpg", 20)]), NONE);
    }

    #[test]
    fn known_files_may_change_in_place_and_replaced_ones_are_new() {
        let mut s = Sim::new();
        s.see(0, &[("a.jpg", 5)]);
        assert_eq!(s.see(5, &[("a.jpg", 6)]), NONE);
        assert_eq!(s.see(60, &[("a.jpg", 6)]), NONE);
        s.see(2, &[]);
        s.see(2, &[("a.jpg", 9)]);
        assert_eq!(s.see(12, &[("a.jpg", 9)]), ["a.jpg"]);
    }

    #[test]
    fn a_renamed_or_moved_file_is_not_new() {
        let mut s = Sim::new();
        s.see(0, &[("a.jpg", 5), ("b.jpg", 7)]);
        s.see(2, &[("done/a.jpg", 5), ("b.jpg", 7)]);
        assert_eq!(s.see(60, &[("done/a.jpg", 5), ("b.jpg", 7)]), NONE);
        // A copy, with the original still there, is.
        s.see(2, &[("done/a.jpg", 5), ("b.jpg", 7), ("c.jpg", 7)]);
        assert_eq!(s.see(12, &[("done/a.jpg", 5), ("b.jpg", 7), ("c.jpg", 7)]), ["c.jpg"]);
    }

    #[test]
    fn a_folder_that_goes_away_and_returns_brings_back_only_new_files() {
        let mut s = Sim::new();
        s.see(0, &[("a.jpg", 5)]);
        s.t.missing();
        s.see(60, &[("a.jpg", 5), ("b.jpg", 6)]);
        assert_eq!(s.see(12, &[("a.jpg", 5), ("b.jpg", 6)]), ["b.jpg"]);
        // Unmounted: the empty mount point shows instead, then the drive again.
        s.volume = Some(2);
        s.see(2, &[]);
        s.volume = Some(1);
        s.see(2, &[("a.jpg", 5), ("b.jpg", 6)]);
        assert_eq!(s.see(60, &[("a.jpg", 5), ("b.jpg", 6)]), NONE);
        // Same drive under a new number.
        s.volume = Some(3);
        s.see(2, &[("a.jpg", 5), ("b.jpg", 6), ("c.jpg", 8)]);
        assert_eq!(s.see(12, &[("a.jpg", 5), ("b.jpg", 6), ("c.jpg", 8)]), ["c.jpg"]);
    }

    #[test]
    fn a_drive_mounted_over_an_empty_folder_does_not_flood_the_queue() {
        let mut s = Sim::new();
        s.see(0, &[]);
        s.volume = Some(2);
        s.see(2, &[("a.jpg", 5), ("b.jpg", 6)]);
        assert_eq!(s.see(60, &[("a.jpg", 5), ("b.jpg", 6)]), NONE);
    }

    #[test]
    fn own_outputs_are_never_taken_not_even_renamed() {
        let mut s = Sim::new();
        s.see(0, &[]);
        s.see_own(2, &[("photo_1.jpg", 5)], &["photo_1.jpg"]);
        s.see_own(60, &[("photo_1.jpg", 50)], &["photo_1.jpg"]);
        assert_eq!(s.see(60, &[("photo_1.jpg", 50)]), NONE);
        s.see(2, &[("final.jpg", 50)]);
        assert_eq!(s.see(60, &[("final.jpg", 50)]), NONE);
    }

    #[test]
    fn unreadable_files_are_tried_again_only_after_a_change() {
        let mut s = Sim::new();
        s.see(0, &[]);
        let l = |n| Listing { files: vec![("/w/a.jpg".into(), Sim::sig(n))], volume: Some(1) };
        let mut look = |n, secs| {
            s.now += Duration::from_secs(secs);
            s.t.observe(&l(n), |_, _| false, s.now).len()
        };
        assert_eq!((look(5, 0), look(5, 12)), (0, 1));
        s.t.reject(Path::new("/w/a.jpg"));
        assert_eq!(s.t.names(true), ["a.jpg"]);
        let mut look = |n, secs| {
            s.now += Duration::from_secs(secs);
            s.t.observe(&l(n), |_, _| false, s.now).len()
        };
        assert_eq!((look(5, 60), look(6, 2), look(6, 12)), (0, 0, 1));
    }

    #[test]
    fn listing_finds_nested_pictures_and_tells_a_missing_folder_from_an_empty_one() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("watched");
        assert!(list(&dir).is_none());
        for d in ["sub", ".hidden", DEFAULT_OUT_DIR] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
            std::fs::write(dir.join(d).join("v.PNG"), b"x").unwrap();
        }
        std::fs::write(dir.join("v.jpg.part"), b"x").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&dir, dir.join("loop")).unwrap();
        let files: Vec<PathBuf> = list(&dir).unwrap().files.into_iter().map(|f| f.0).collect();
        assert_eq!(files, [dir.join("sub").join("v.PNG")]);
    }

    #[test]
    fn pictures_are_taken_when_readable_and_own_files_are_known_by_any_name() {
        let tmp = tempfile::tempdir().unwrap();
        let mut t = Tracker::new(tmp.path().into());
        let (good, bad) = (tmp.path().join("a.png"), tmp.path().join("b.png"));
        image::RgbImage::new(4, 4).save(&good).unwrap();
        std::fs::write(&bad, b"half a file").unwrap();
        assert!(t.observe(&Listing { files: vec![], volume: None }, |_, _| false, Instant::now()).is_empty());
        let (s, b) = (sig(&good).unwrap(), sig(&bad).unwrap());
        let look = |t: &mut Tracker, now| t.observe(&Listing { files: vec![(good.clone(), s), (bad.clone(), b)], volume: None }, |_, _| false, now).len();
        assert_eq!((look(&mut t, Instant::now()), look(&mut t, Instant::now() + SETTLE)), (0, 2));
        assert_eq!(take(&mut t, good.clone(), s), Some(good.clone()));
        assert_eq!(take(&mut t, bad.clone(), b), None);
        assert_eq!(t.names(true), ["b.png"]);
        assert_eq!(take(&mut t, good.clone(), Sig { size: 1, ..s }), None, "changed meanwhile");

        let watch = Watch::default();
        assert!(!watch.is_own(&good, &s));
        watch.wrote(&good, s.size);
        assert!(watch.is_own(&good, &s));
        assert!(!watch.is_own(&good, &Sig { size: 1, ..s }), "replaced by somebody else");
        #[cfg(unix)]
        {
            let link = tmp.path().join("link");
            std::os::unix::fs::symlink(tmp.path(), &link).unwrap();
            assert!(watch.is_own(&link.join("a.png"), &s));
        }
    }
}
