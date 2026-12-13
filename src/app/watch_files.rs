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
//! pending), or while focus is somewhere keys don't edit a buffer: the
//! agent's box, the terminal panel, the file tree, the git view, the
//! Problems/Output panel (`App::can_reload`). Never mid-insert or under a
//! pending operator, nor in a picker, the find box, a popup, an input box
//! or the command line, where a reload could change what they act on. A
//! change heard while it can't land waits, not due (nothing could change
//! that but a key, and the sources are looked at after every key), so a
//! long insert doesn't wake the loop.
//!
//! The file tree doesn't wait: listing a folder again changes no buffer,
//! so the tree is due [`SETTLE`] after a change is heard in any mode, with
//! focus in a picker or mid-insert too, so files the agent makes
//! show as it makes them. Nor does noticing a repository made since the
//! open files were opened (`git init` in their folder, which is watched):
//! git's read again and its folder watched from then on. A `.git` git
//! can't read is looked at once, not on every change heard, until it
//! changes (a `.git` folder's watched for that) or git's read again for
//! another reason: on focus, on leaving the terminal panel, `:git_refresh`.
//! What fixes it is often elsewhere (`git config --global --add
//! safe.directory …` writes `~/.gitconfig`), and isn't heard: run in the
//! terminal panel, it's seen on leaving the panel.
//!
//! The repository folders (`.git`) of the open files are watched too, in a
//! watch of their own, so staging, committing or switching branches in
//! another terminal, the agent's shell or the terminal panel is seen
//! [`SETTLE`] later: git's state is read again (`Editor::git_refresh_all`,
//! the staged text, the status and the branch), as on focus. That doesn't
//! change any buffer's text, so it doesn't wait for the editor to rest.
//! Only that folder, not those inside it: the index, `HEAD`,
//! `COMMIT_EDITMSG` and `FETCH_HEAD` are written there, and the objects
//! never matter. Reading git never writes there (`GIT_OPTIONAL_LOCKS`), so
//! the editor doesn't hear itself; an action of its own (`s` in Source
//! Control) is heard, and costs one more read.
//!
//! While some folder can't be watched (the system's limit, or it isn't
//! there yet), the files are looked at every [`POLL`] instead, as they all
//! were before notifications, and the folders tried again. A repository
//! folder that can't be watched is only tried again: git's state is still
//! read on focus, saving and leaving the terminal panel.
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
    /// A change was heard: when to check the files.
    heard: Option<Instant>,
    /// ...and when to list the tree's folders again and look for a new
    /// repository (in any mode).
    tree_heard: Option<Instant>,
    /// The open files' repository folders (`.git`).
    git: FolderWatch,
    /// Git was heard changing one: when to read it again.
    git_heard: Option<Instant>,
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
            tree_heard: None,
            git: FolderWatch::new(),
            git_heard: None,
            next_poll: Instant::now() + POLL,
        });
    }

    /// When the files are next to be checked (if the check could land), or
    /// git read again.
    pub(super) fn watch_due(&self) -> Option<Instant> {
        let watching = self.watching.as_ref()?;
        if !self.editor.options.watch_files {
            return None;
        }
        let incomplete = !watching.folders.complete() || !watching.git.complete();
        let poll = incomplete.then_some(watching.next_poll);
        let files = self.can_reload().then_some(watching.heard).flatten();
        [files, watching.tree_heard, watching.git_heard, poll]
            .into_iter()
            .flatten()
            .min()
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
            watching.git.watch(Default::default());
            watching.heard = None;
            watching.tree_heard = None;
            watching.git_heard = None;
            return false;
        }
        watching.folders.watch(self.editor.watched_folders());
        watching.git.watch(self.editor.git_folders());
        let now = Instant::now();
        if watching.folders.heard() {
            watching.heard.get_or_insert(now + SETTLE);
            watching.tree_heard.get_or_insert(now + SETTLE);
        }
        if watching.git.heard() && watching.git_heard.is_none() {
            watching.git_heard = Some(now + SETTLE);
        }
        let files_incomplete = !watching.folders.complete();
        let polling = (files_incomplete || !watching.git.complete()) && now >= watching.next_poll;
        if polling {
            watching.folders.retry();
            watching.git.retry();
            watching.next_poll = now + POLL;
        }
        let git_due = watching.git_heard.is_some_and(|due| now >= due);
        if git_due {
            watching.git_heard = None;
            self.editor.git_refresh_all();
        }
        // The tree, and a repository made since, don't wait for the editor
        // to rest: they change no buffer's text.
        let tree_due = watching.tree_heard.is_some_and(|due| now >= due);
        if tree_due {
            watching.tree_heard = None;
        }
        let mut changed = git_due;
        if tree_due || (polling && files_incomplete) {
            if self.editor.refresh_tree_if_changed() {
                // The filter's files listed again, if it's open.
                self.start_background_requests();
                changed = true;
            }
            changed |= self.editor.git_notice_new_repos();
        }
        let heard = self.watching.as_ref().and_then(|w| w.heard);
        let due = (polling && files_incomplete) || heard.is_some_and(|due| now >= due);
        if !due || !self.can_reload() {
            return changed;
        }
        if let Some(watching) = &mut self.watching {
            watching.heard = None;
        }
        self.check_files_while_idle() || changed
    }
}
