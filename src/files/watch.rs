//! Hearing from the OS when something changes in a folder, so files
//! changed by other programs are noticed when it happens rather than by
//! looking at each of them once a second.
//!
//! - A [`FolderWatch`] watches the folders it's given, each on its own (not
//!   the folders inside), with the system's notifications (`notify`:
//!   inotify, FSEvents, `ReadDirectoryChangesW`, kqueue). Folders, not
//!   files: a program that saves by writing a new file and renaming it over
//!   the old one (as ferra does) replaces what a watch on the file follows.
//! - What it hears only says that something in a watched folder changed;
//!   what changed is found out by checking, as before (`stamp`, `recheck`),
//!   so a notification that's missed or doubled costs nothing but a check.
//!   Opening and reading files aren't heard, so a check reading a file
//!   doesn't set off another.
//! - Each notification wakes the event loop (it comes through a
//!   `wake::channel`).
//! - A folder that's deleted, renamed or replaced loses its watch on some
//!   systems, so one named in a notification is watched again.
//! - A folder that can't be watched (it doesn't exist yet, or the system's
//!   limit on watches is reached: on macOS about one folder per 12 open
//!   files allowed, so 21 by default) is tried again by [`FolderWatch::retry`]
//!   and, until then, [`FolderWatch::complete`] is false: the caller looks
//!   for itself, as it did before. Network filesystems may send nothing at
//!   all; the caller's other checks (focus, switching buffers) still work
//!   there.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

use notify::{
    Config, EventKindMask, PathOp, RecommendedWatcher, RecursiveMode, WatchPathConfig, Watcher,
};

use crate::wake;

/// Watches folders for changes made in them (see the module's docs).
pub struct FolderWatch {
    /// The system's watcher, or `None` if it couldn't be made.
    watcher: Option<RecommendedWatcher>,
    /// What was heard: the paths each notification named (none for an
    /// error, which may mean notifications were lost).
    heard: Receiver<Vec<PathBuf>>,
    /// The folders being watched, and which folder each was when its
    /// watch began.
    watched: BTreeMap<PathBuf, Option<Identity>>,
    /// The folders asked for that couldn't be watched.
    failed: BTreeSet<PathBuf>,
    /// Whether a folder's failing for a reason other than not being there
    /// was logged (once is enough: it's tried again every second).
    logged: bool,
}

impl Default for FolderWatch {
    fn default() -> Self {
        Self::new()
    }
}

impl FolderWatch {
    /// A watch on no folders yet. If the system's watcher can't be made,
    /// every folder fails (see [`complete`](Self::complete)).
    pub fn new() -> Self {
        let (sender, heard) = wake::channel();
        let handler = move |event: notify::Result<notify::Event>| {
            let paths = event.map(|event| event.paths).unwrap_or_default();
            let _ = sender.send(paths);
        };
        let config = Config::default().with_event_kinds(EventKindMask::CORE);
        let watcher = RecommendedWatcher::new(handler, config)
            .inspect_err(|error| {
                crate::log::write("WARN", &format!("can't watch for file changes: {error}"))
            })
            .ok();
        Self {
            watcher,
            heard,
            watched: BTreeMap::new(),
            failed: BTreeSet::new(),
            logged: false,
        }
    }

    /// Watches exactly `folders`: those not asked for any more stop being
    /// watched, and new ones start.
    pub fn watch(&mut self, folders: BTreeSet<PathBuf>) {
        self.failed.retain(|folder| folders.contains(folder));
        let gone: Vec<PathBuf> = self
            .watched
            .keys()
            .filter(|folder| !folders.contains(*folder))
            .cloned()
            .collect();
        let new: Vec<PathBuf> = folders
            .iter()
            .filter(|folder| !self.watched.contains_key(*folder) && !self.failed.contains(*folder))
            .cloned()
            .collect();
        if gone.is_empty() && new.is_empty() {
            return;
        }
        for folder in &gone {
            self.watched.remove(folder);
        }
        let ops = gone
            .into_iter()
            .map(Op::Unwatch)
            .chain(new.into_iter().map(Op::Watch))
            .collect();
        self.apply(ops);
    }

    /// Tries again the folders that couldn't be watched.
    pub fn retry(&mut self) {
        let failed = std::mem::take(&mut self.failed);
        self.apply(failed.into_iter().map(Op::Watch).collect());
    }

    /// Whether every folder asked for is watched. While one isn't, changes
    /// there aren't heard.
    pub fn complete(&self) -> bool {
        self.failed.is_empty()
    }

    /// Whether anything was heard since last asked. A folder asked for
    /// that was named itself is watched again if it's another folder now
    /// (deleted, moved or replaced), or wasn't there before (made).
    pub fn heard(&mut self) -> bool {
        let mut heard = false;
        let mut named = BTreeSet::new();
        for paths in self.heard.try_iter() {
            heard = true;
            named.extend(paths);
        }
        let again: BTreeSet<PathBuf> = named
            .into_iter()
            .filter(|path| match self.watched.get(path) {
                Some(was) => identity(path) != *was,
                None => self.failed.contains(path),
            })
            .collect();
        let mut ops = Vec::new();
        for folder in &again {
            self.failed.remove(folder);
            if self.watched.remove(folder).is_some() {
                ops.push(Op::Unwatch(folder.clone()));
            }
        }
        ops.extend(again.into_iter().map(Op::Watch));
        self.apply(ops);
        heard
    }

    /// Applies `ops` (unwatches of folders already taken out of `watched`,
    /// and watches), noting which watches took and which failed.
    fn apply(&mut self, mut ops: Vec<Op>) {
        let Some(watcher) = &mut self.watcher else {
            self.failed.extend(ops.into_iter().filter_map(Op::watched));
            return;
        };
        while !ops.is_empty() {
            let Err(error) = watcher.update_paths(ops.iter().map(Op::to_notify).collect()) else {
                note_watched(&mut self.watched, ops);
                return;
            };
            // Those before the one that failed were applied, and those after
            // it are still to do.
            let failed = error.origin.is_some() as usize;
            let applied = ops.len().saturating_sub(error.remaining.len() + failed);
            let rest = ops.split_off(applied);
            note_watched(&mut self.watched, ops);
            let mut rest = rest.into_iter();
            if failed == 1
                && let Some(Op::Watch(folder)) = rest.next()
            {
                let missing = matches!(error.source.kind, notify::ErrorKind::PathNotFound)
                    || !folder.is_dir();
                if !missing && !self.logged {
                    self.logged = true;
                    let error = &error.source;
                    crate::log::write(
                        "WARN",
                        &format!("can't watch {}: {error}", folder.display()),
                    );
                }
                self.failed.insert(folder);
            } else if failed == 0 {
                // Not one op's fault (the watcher failed to start again):
                // none of the rest took.
                self.failed.extend(rest.filter_map(Op::watched));
                return;
            }
            ops = rest.collect();
        }
    }

    /// The folders being watched (for tests).
    #[cfg(test)]
    fn watched(&self) -> Vec<&std::path::Path> {
        self.watched.keys().map(PathBuf::as_path).collect()
    }
}

/// Notes the folders `ops` watch as watched.
fn note_watched(watched: &mut BTreeMap<PathBuf, Option<Identity>>, ops: Vec<Op>) {
    for folder in ops.into_iter().filter_map(Op::watched) {
        let identity = identity(&folder);
        watched.insert(folder, identity);
    }
}

/// Which folder is at a path: its device and inode on Unix, so one put in
/// place of another is told apart. Elsewhere, only whether there is one.
type Identity = (u64, u64);

fn identity(folder: &Path) -> Option<Identity> {
    let meta = std::fs::metadata(folder)
        .ok()
        .filter(std::fs::Metadata::is_dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some((meta.dev(), meta.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        Some((0, 0))
    }
}

/// A change to what's watched.
enum Op {
    Watch(PathBuf),
    Unwatch(PathBuf),
}

impl Op {
    fn to_notify(&self) -> PathOp {
        match self {
            Op::Watch(folder) => PathOp::Watch(
                folder.clone(),
                WatchPathConfig::new(RecursiveMode::NonRecursive),
            ),
            Op::Unwatch(folder) => PathOp::Unwatch(folder.clone()),
        }
    }

    /// The folder it watches, if it's a watch.
    fn watched(self) -> Option<PathBuf> {
        match self {
            Op::Watch(folder) => Some(folder),
            Op::Unwatch(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{Duration, Instant};

    /// Waits up to a few seconds for `watch` to hear something.
    fn hears(watch: &mut FolderWatch) -> bool {
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until {
            if watch.heard() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    /// Lets notifications already on their way arrive, and drops them:
    /// waits until nothing's heard for a while (FSEvents can deliver what
    /// was done just before the watch began some time after).
    fn settle(watch: &mut FolderWatch) {
        let until = Instant::now() + Duration::from_secs(5);
        let mut quiet_since = Instant::now();
        while Instant::now() < until && quiet_since.elapsed() < Duration::from_millis(300) {
            if watch.heard() {
                quiet_since = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn folders(paths: &[&Path]) -> BTreeSet<PathBuf> {
        paths.iter().map(|p| p.to_path_buf()).collect()
    }

    #[test]
    fn a_change_in_a_watched_folder_is_heard() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        fs::write(&file, "one").unwrap();
        let mut watch = FolderWatch::new();
        watch.watch(folders(&[dir.path()]));
        assert!(watch.complete());
        settle(&mut watch);
        fs::write(&file, "two").unwrap();
        assert!(hears(&mut watch), "writing a file");
        settle(&mut watch);
        // Replaced by a rename, as a careful save does.
        let temp = dir.path().join(".a.txt.tmp");
        fs::write(&temp, "three").unwrap();
        fs::rename(&temp, &file).unwrap();
        assert!(hears(&mut watch), "replacing a file");
        settle(&mut watch);
        fs::write(&file, "four").unwrap();
        assert!(hears(&mut watch), "and after it was replaced");
    }

    #[test]
    fn reading_isnt_heard_and_unwatched_folders_arent() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        fs::write(&file, "one").unwrap();
        let mut watch = FolderWatch::new();
        watch.watch(folders(&[dir.path()]));
        settle(&mut watch);
        fs::read(&file).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(!watch.heard(), "reading a file");

        watch.watch(BTreeSet::new());
        assert!(watch.watched().is_empty());
        settle(&mut watch);
        fs::write(&file, "two").unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(!watch.heard(), "no longer watched");
    }

    #[test]
    fn a_folder_that_isnt_there_fails_until_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let later = dir.path().join("later");
        let mut watch = FolderWatch::new();
        watch.watch(folders(&[dir.path(), &later]));
        assert!(!watch.complete());
        assert_eq!(watch.watched(), [dir.path()]);
        watch.retry();
        assert!(!watch.complete(), "still not there");

        fs::create_dir(&later).unwrap();
        watch.retry();
        assert!(watch.complete());
        settle(&mut watch);
        fs::write(later.join("a.txt"), "").unwrap();
        assert!(hears(&mut watch));

        // Not asked for any more: nothing's missing.
        watch.watch(folders(&[dir.path()]));
        watch.watch(folders(&[dir.path(), &dir.path().join("gone")]));
        assert!(!watch.complete());
        watch.watch(folders(&[dir.path()]));
        assert!(watch.complete());
    }

    #[test]
    fn a_folder_made_again_is_watched_again() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("sub");
        fs::create_dir(&sub).unwrap();
        let mut watch = FolderWatch::new();
        watch.watch(folders(&[dir.path(), &sub]));
        settle(&mut watch);
        fs::remove_dir(&sub).unwrap();
        assert!(hears(&mut watch));
        settle(&mut watch);
        assert!(!watch.complete(), "a folder that's gone isn't watched");
        // Its making is heard in the folder above, and it's watched again.
        fs::create_dir(&sub).unwrap();
        assert!(hears(&mut watch));
        settle(&mut watch);
        assert!(watch.complete());
        fs::write(sub.join("a.txt"), "").unwrap();
        assert!(hears(&mut watch), "a change in the folder made again");
    }
}
