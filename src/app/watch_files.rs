//! `watch-files`: noticing open files changed by other programs while
//! the editor runs, not only when the terminal regains focus.
//!
//! The folders holding open files, and those the file tree lists, are
//! watched with the system's notifications (`files::FolderWatch`). What's
//! heard wakes the loop, and [`SETTLE`] later (so a program writing a file
//! in a few steps is seen once it's done) the files are checked as on
//! focus ([`App::check_files_while_idle`]). That's a source in the loop's
//! table, due then.
//!
//! The check only lands while the editor's resting (normal mode, no keys
//! pending), never mid-insert or under a pending operator. A change heard
//! while it isn't waits, not due (nothing could change that but a key, and
//! the sources are looked at after every key), so a long insert doesn't
//! wake the loop.
//!
//! While some folder can't be watched (the system's limit, or it isn't
//! there yet), the files are looked at every [`POLL`] instead, as they all
//! were before notifications, and the folders tried again.
//!
//! Only the event loop watches ([`App::watch_files`]), so tests that drive
//! the app check by hand, unless they ask for it.

use std::time::{Duration, Instant};

use super::App;
use crate::files::FolderWatch;

/// How long after a change is heard the files are checked.
pub const SETTLE: Duration = Duration::from_millis(100);

/// How often the files are looked at while a folder can't be watched.
pub const POLL: Duration = Duration::from_secs(1);

/// The watch, and when it's next due.
pub(super) struct Watching {
    folders: FolderWatch,
    /// A change was heard: when to check.
    heard: Option<Instant>,
    /// When to look and try the folders that failed again, while some did.
    next_poll: Instant,
}

impl App {
    /// Starts watching the files (with `watch-files`). The event loop does
    /// this; tests can too.
    pub fn watch_files(&mut self) {
        self.watching = Some(Watching {
            folders: FolderWatch::new(),
            heard: None,
            next_poll: Instant::now() + POLL,
        });
    }

    /// When the files are next to be checked, if the check could land.
    pub(super) fn watch_due(&self) -> Option<Instant> {
        let watching = self.watching.as_ref()?;
        if !self.editor.options.watch_files || !self.can_reload() {
            return None;
        }
        let poll = (!watching.folders.complete()).then_some(watching.next_poll);
        [watching.heard, poll].into_iter().flatten().min()
    }

    /// Watches the folders that matter now, takes in what was heard, and
    /// checks the files when that's due. Returns whether anything shown
    /// changed.
    pub(super) fn update_watch(&mut self) -> bool {
        let Some(watching) = &mut self.watching else {
            return false;
        };
        if !self.editor.options.watch_files {
            watching.folders.watch(Default::default());
            watching.heard = None;
            return false;
        }
        watching.folders.watch(self.editor.watched_folders());
        let now = Instant::now();
        if watching.folders.heard() && watching.heard.is_none() {
            watching.heard = Some(now + SETTLE);
        }
        let polled = !watching.folders.complete() && now >= watching.next_poll;
        if polled {
            watching.folders.retry();
            watching.next_poll = now + POLL;
        }
        let due = polled || watching.heard.is_some_and(|due| now >= due);
        if !due || !self.can_reload() {
            return false;
        }
        if let Some(watching) = &mut self.watching {
            watching.heard = None;
        }
        self.check_files_while_idle()
    }
}
