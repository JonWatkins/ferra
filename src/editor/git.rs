//! Git in the editor (`crate::git`): each open file's base text (staged, or
//! with `git-base = "head"` the last commit's), its changes against it (for the gutter, `]c`/`[c` and the status line), and
//! the branch.
//!
//! The staged text is read when a file opens, after it's saved, when the
//! terminal comes back into focus (git may have run meanwhile) and, with
//! `watch-files`, when git's heard writing the repository folder
//! (`git_folders`, watched by `app/watch_files.rs`); the changes are diffed
//! again before drawing whenever the text has changed since. `git = false`
//! turns it all off.
//!
//! `editor/git.rs` keeps each open file's base text and hunks, and the
//! branch. The base text is read when a file opens or is saved (the app
//! passes events to `git_saw`), when the terminal regains focus, when
//! leaving the terminal panel (git may have run in either), and when git
//! changes the repository folder (`.git`) while it's watched (a commit
//! moves `HEAD`), and for every open file when `git-base` is set; the hunks are
//! diffed again before drawing for buffers whose edit count changed. The editor
//! pane draws a hunk's mark in the gutter's padding after the line number
//! (`git_mark`), `]c`/`[c` jump between hunks, and the status line's `git`
//! element shows the branch and counts.
//!
//! Source Control is a built-in sidebar view between the files and plugins'
//! views (`SidebarShows::Git`, the `Git` tab). Its rows (`GitRow`: headers and
//! files, staged first) come from the status; its keys (`GIT_VIEW_KEYS`) are
//! bound in `Mode::Sidebar` the way a plugin view's are, and the sidebar's
//! moving, `R` and clicks act on it. Discarding asks in a built-in popup (whose
//! `y` runs `git_discard_confirmed`), and committing in an input box (whose
//! submit runs `git_commit_message`). A popup opened from the sidebar goes back
//! to it when it closes.
//!
//! Line blame (`Editor::update_git_blame`, each time round the event loop) waits
//! for the cursor to rest 400 ms on a line in normal mode, then runs `git blame
//! --porcelain -L n,n --contents -` on a thread with the buffer's text on
//! stdin, so unsaved edits count (their lines come back as git's all-zeros "not
//! committed" commit). The answer is shown only if the cursor's still on that
//! line and the text hasn't changed, as end-of-line virtual text from the
//! source `"blame"`, and taken away when either changes or another mode starts.
//! While it waits, the event loop keeps polling.

use std::collections::HashMap;

use super::{DocumentId, Editor, Message, Mode, VirtualText};
use crate::events::Event;
use crate::git::{self, ChangeCounts, Conflict, FileStatus, Hunk, RepoStatus};

#[derive(Debug, Default)]
pub struct GitState {
    files: HashMap<DocumentId, GitFile>,
    branch: Option<String>,
    /// The repository's changes (for the Source Control view and the
    /// file tree), read with `git status`.
    status: Option<RepoStatus>,
    /// That repository's folder (`.git`).
    status_git_dir: Option<std::path::PathBuf>,
    /// The Source Control view's selected row and first row shown.
    selected: usize,
    pub scroll: std::cell::Cell<usize>,
    /// The file `x` asked to discard, waiting for a yes.
    discarding: Option<FileStatus>,
    /// The branch `d` asked to delete (and whether forcing), waiting.
    deleting: Option<(String, bool)>,
    /// The branch `M` asked to merge in, waiting for a yes.
    merging_in: Option<String>,
    /// A merge stopped for conflicts: its message.
    merging: Option<String>,
    /// How far the current branch is ahead of and behind its upstream.
    ahead_behind: Option<(usize, usize)>,
    /// A fetch, pull or push running in the background.
    job: Option<(git::RemoteOp, std::sync::mpsc::Receiver<git::RemoteUpdate>)>,
    /// Blame for the cursor's line: the line (buffer, row, edit count) last
    /// seen and since when, the one asked about, the blame running for it,
    /// and the one it's shown for.
    blame_seen: Option<(BlameAt, std::time::Instant)>,
    blame_asked: Option<BlameAt>,
    blame_job: Option<(BlameAt, std::sync::mpsc::Receiver<Option<git::Blame>>)>,
    blame_shown: Option<BlameAt>,
    /// The `.git`s found above open files (or the current folder) that git
    /// couldn't read (`safe.directory`, a broken `.git`, no git), and when
    /// each was last changed: not tried again by `git_notice_new_repos`
    /// until that changes or git's read again for another reason (focus,
    /// leaving the terminal panel, `:git_refresh`). What fixed it may not
    /// have touched the `.git` (`safe.directory` is in `~/.gitconfig`).
    unreadable: HashMap<std::path::PathBuf, Option<std::time::SystemTime>>,
}

/// A line of a buffer, as its text was: (buffer, row, edit count).
type BlameAt = (DocumentId, usize, u64);

/// How long the cursor rests on a line before it's blamed.
const BLAME_REST: std::time::Duration = std::time::Duration::from_millis(400);

/// A row of the Source Control view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitRow {
    /// `Staged (2)`, `Changes (3)`.
    Header(String),
    File {
        file: FileStatus,
        staged: bool,
    },
}

/// The Source Control view's keys (bound in the sidebar while it's shown).
pub const GIT_VIEW_KEYS: [(&str, &str); 14] = [
    ("C", "git_amend"),
    ("z", "git_stash"),
    ("Z", "git_stash_list"),
    ("f", "git_fetch"),
    ("p", "git_pull"),
    ("P", "git_push"),
    ("s", "git_stage"),
    ("u", "git_unstage"),
    ("x", "git_discard"),
    ("c", "git_commit"),
    ("S", "git_stage_all"),
    ("U", "git_unstage_all"),
    ("<CR>", "git_diff_selected"),
    ("o", "git_open"),
];

#[derive(Debug, Default)]
struct GitFile {
    /// The text changes are against (`git-base`: the staged text or the
    /// committed one; `None`: not in a repository, or not there).
    base: Option<String>,
    hunks: Vec<Hunk>,
    /// Merge conflicts in its text.
    conflicts: Vec<Conflict>,
    /// The edit count the hunks were made at.
    made_at: Option<u64>,
    /// Its repository's folder (`.git`), watched for git changing it.
    git_dir: Option<std::path::PathBuf>,
}

impl Editor {
    /// Reads the base text (`git-base`) of buffer `id`'s file again (and
    /// the branch).
    pub fn git_refresh(&mut self, id: DocumentId) {
        if !self.options.git {
            return;
        }
        let Some(path) = self
            .document_by_id(id)
            .and_then(|d| d.path().map(|p| p.to_path_buf()))
        else {
            return;
        };
        let base = self.git_base_text(&path);
        let git_dir = git::git_dir(&path);
        self.git.branch = git::branch(&path).or_else(|| self.git.branch.take());
        let file = self.git.files.entry(id).or_default();
        file.base = base;
        file.git_dir = git_dir;
        file.made_at = None;
    }

    /// The text of the file at `path` that its changes are against:
    /// what's staged, or the last commit's (`git-base`).
    pub fn git_base_text(&self, path: &std::path::Path) -> Option<String> {
        match self.options.git_base {
            crate::config::GitBase::Staged => git::staged_text(path),
            crate::config::GitBase::Head => git::committed_text(path),
        }
    }

    /// The repository folders (`.git`) of the open files and of the
    /// repository Source Control shows: where git writes when it stages,
    /// commits or switches branches, so where `watch-files` listens for it.
    pub fn git_folders(&self) -> std::collections::BTreeSet<std::path::PathBuf> {
        if !self.options.git {
            return Default::default();
        }
        let files = std::iter::once(&self.document)
            .chain(&self.background)
            .filter_map(|d| self.git.files.get(&d.id())?.git_dir.clone());
        // A `.git` folder git couldn't read: a change in it (`git init`
        // again) is heard, and git's read again.
        let unreadable = self.git.unreadable.keys().filter(|d| d.is_dir()).cloned();
        files
            .chain(self.git.status_git_dir.clone())
            .chain(unreadable)
            .collect()
    }

    /// After a change in a watched folder: if a file that wasn't in a
    /// repository is now (`git init` run since it opened), or the folder
    /// ferra's in is, git's read again, and that repository's watched from
    /// then on. Returns whether it looked.
    ///
    /// A `.git` git can't read is remembered (`GitState::unreadable`) and
    /// not tried again until it changes, so a folder the agent's writing
    /// in doesn't run git for every open file on each change heard.
    pub fn git_notice_new_repos(&mut self) -> bool {
        if !self.options.git {
            return false;
        }
        let new: Vec<_> = self
            .git_repos_unread()
            .into_iter()
            .map(|git| {
                let at = modified(&git);
                (git, at)
            })
            .filter(|(git, at)| self.git.unreadable.get(git) != Some(at))
            .collect();
        if new.is_empty() {
            return false;
        }
        self.git_refresh_all();
        let still = self.git_repos_unread();
        self.git
            .unreadable
            .extend(new.into_iter().filter(|(git, _)| still.contains(git)));
        true
    }

    /// The `.git`s found above the open files git hasn't read a repository
    /// for, and above the current folder while there's no status.
    fn git_repos_unread(&self) -> std::collections::BTreeSet<std::path::PathBuf> {
        let files = std::iter::once(&self.document)
            .chain(&self.background)
            .filter(|d| {
                self.git
                    .files
                    .get(&d.id())
                    .is_none_or(|f| f.git_dir.is_none())
            })
            .filter_map(|d| d.path())
            .filter_map(git::found_repo);
        let folder = self
            .git
            .status
            .is_none()
            .then(std::env::current_dir)
            .and_then(Result::ok)
            .and_then(|d| git::found_repo(&d));
        files.chain(folder).collect()
    }

    /// The repository's changes, again: the one the current file's in, or
    /// the current folder's.
    pub fn git_refresh_status(&mut self) {
        if !self.options.git {
            self.git.status = None;
            return;
        }
        let dir = self
            .document
            .path()
            .and_then(|p| std::fs::canonicalize(p).ok())
            .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
            .filter(|d| git::repo_root(d).is_some())
            .or_else(|| std::env::current_dir().ok());
        // The selected file stays selected (in the same section) if it's
        // still there; else the same row, as near as there is.
        let before = self.git_selected_file();
        self.git.status = dir.and_then(|d| git::status(&d));
        self.git.status_git_dir = self.git.status.as_ref().and_then(|s| git::git_dir(&s.root));
        self.git.ahead_behind = self
            .git
            .status
            .as_ref()
            .and_then(|s| git::ahead_behind(&s.root));
        self.git.merging = self.git.status.as_ref().and_then(|s| git::merging(&s.root));
        let rows = self.git_rows();
        let same = before.and_then(|(file, staged)| {
            rows.iter().position(|row| {
                matches!(row, GitRow::File { file: f, staged: s } if f.path == file.path && *s == staged)
            })
        });
        self.git.selected = same.unwrap_or(self.git.selected.min(rows.len().saturating_sub(1)));
        self.git_select_file(0);
    }

    pub fn git_status(&self) -> Option<&RepoStatus> {
        self.git.status.as_ref().filter(|_| self.options.git)
    }

    /// Git's marks for the file tree: each changed file's letter, by its
    /// full path, and the folders they're in (marked `•`).
    pub fn git_tree_marks(&self) -> HashMap<std::path::PathBuf, char> {
        let mut marks = HashMap::new();
        let Some(status) = self.git_status() else {
            return marks;
        };
        for file in &status.files {
            let letter = match (file.staged, file.unstaged) {
                (_, Some('!')) => '!',
                (_, Some(c)) => c,
                (Some(c), None) => c,
                (None, None) => continue,
            };
            let path = status.root.join(&file.path);
            for dir in path.ancestors().skip(1) {
                if !dir.starts_with(&status.root) || dir == status.root {
                    break;
                }
                marks.entry(dir.to_path_buf()).or_insert('•');
            }
            marks.insert(path, letter);
        }
        marks
    }

    /// The Source Control view's rows: what's staged, then what isn't.
    pub fn git_rows(&self) -> Vec<GitRow> {
        let Some(status) = self.git_status() else {
            return Vec::new();
        };
        let mut rows = Vec::new();
        let conflicted: Vec<&FileStatus> = status.conflicted().collect();
        if !conflicted.is_empty() {
            rows.push(GitRow::Header(format!(
                "Merge conflicts ({})",
                conflicted.len()
            )));
            rows.extend(conflicted.into_iter().map(|f| GitRow::File {
                file: f.clone(),
                staged: false,
            }));
        }
        let staged: Vec<&FileStatus> = status.staged().collect();
        if !staged.is_empty() {
            rows.push(GitRow::Header(format!("Staged ({})", staged.len())));
            rows.extend(staged.into_iter().map(|f| GitRow::File {
                file: f.clone(),
                staged: true,
            }));
        }
        let changes: Vec<&FileStatus> = status.unstaged().filter(|f| !f.conflicted()).collect();
        if !changes.is_empty() {
            rows.push(GitRow::Header(format!("Changes ({})", changes.len())));
            rows.extend(changes.into_iter().map(|f| GitRow::File {
                file: f.clone(),
                staged: false,
            }));
        }
        rows
    }

    /// The Source Control view's first row shown (set as it's drawn).
    pub fn git_scroll(&self) -> usize {
        self.git.scroll.get()
    }

    /// Scrolls the view (as it's drawn) to keep the selection in `height`
    /// rows. Returns the first row to show.
    pub fn git_first_shown(&self, height: usize) -> usize {
        let rows = self.git_rows().len();
        let mut top = self.git.scroll.get();
        let selected = self.git.selected;
        if selected < top {
            top = selected;
        } else if height > 0 && selected >= top + height {
            top = selected + 1 - height;
        }
        top = top.min(rows.saturating_sub(height.max(1)));
        self.git.scroll.set(top);
        top
    }

    /// The selected row of the Source Control view.
    pub fn git_selected(&self) -> usize {
        self.git.selected
    }

    /// Moves the selection `delta` files (skipping headers).
    pub fn git_select_file(&mut self, delta: isize) {
        let rows = self.git_rows();
        let files: Vec<usize> = rows
            .iter()
            .enumerate()
            .filter(|(_, r)| matches!(r, GitRow::File { .. }))
            .map(|(i, _)| i)
            .collect();
        if files.is_empty() {
            self.git.selected = 0;
            return;
        }
        let at = files
            .iter()
            .position(|&i| i >= self.git.selected)
            .unwrap_or(files.len() - 1) as isize;
        let to = (at + delta).clamp(0, files.len() as isize - 1) as usize;
        self.git.selected = files[to];
    }

    /// A click on the view's row `index`.
    pub fn git_select_row(&mut self, index: usize) {
        if matches!(self.git_rows().get(index), Some(GitRow::File { .. })) {
            self.git.selected = index;
        }
    }

    fn git_selected_file(&self) -> Option<(FileStatus, bool)> {
        match self.git_rows().get(self.git.selected) {
            Some(GitRow::File { file, staged }) => Some((file.clone(), *staged)),
            _ => None,
        }
    }

    fn git_root(&self) -> Result<std::path::PathBuf, String> {
        self.git_status()
            .map(|s| s.root.clone())
            .ok_or_else(|| "Not in a git repository".to_string())
    }

    /// After an action: the status and the open files' staged text again.
    fn git_after_action(&mut self, result: Result<(), String>) -> Result<(), String> {
        self.git_refresh_all();
        result
    }

    /// `s`: stages the selected file.
    pub fn git_stage_selected(&mut self) -> Result<(), String> {
        let root = self.git_root()?;
        let (file, _) = self.git_selected_file().ok_or("No file selected")?;
        self.git_check_resolved(&root, &file)?;
        let result = git::stage(&root, &[&file.path]);
        self.git_after_action(result)?;
        if file.conflicted() {
            self.set_message(Message::info(format!("Resolved {}", file.path)));
        }
        Ok(())
    }

    /// A conflicted file can be staged once it's saved with no conflict
    /// markers left.
    fn git_check_resolved(&self, root: &std::path::Path, file: &FileStatus) -> Result<(), String> {
        if !file.conflicted() {
            return Ok(());
        }
        let path = root.join(&file.path);
        let canonical = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        let unsaved = self.buffers().iter().any(|b| {
            self.document_by_id(b.id).is_some_and(|d| {
                d.is_modified()
                    && d.path()
                        .and_then(|p| std::fs::canonicalize(p).ok())
                        .is_some_and(|p| p == canonical)
            })
        });
        if unsaved {
            return Err(format!("Save {} first", file.path));
        }
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        match git::conflicts(text.lines()).len() {
            0 => Ok(()),
            1 => Err(format!(
                "{} still has a conflict (⏎ opens it there)",
                file.path
            )),
            n => Err(format!(
                "{} still has {n} conflicts (⏎ opens it at the first)",
                file.path
            )),
        }
    }

    /// `u`: unstages the selected file.
    pub fn git_unstage_selected(&mut self) -> Result<(), String> {
        let root = self.git_root()?;
        let (file, staged) = self.git_selected_file().ok_or("No file selected")?;
        if !staged && file.staged.is_none() {
            return Err(format!("{} isn't staged", file.path));
        }
        let result = git::unstage(&root, &[&file.path]);
        self.git_after_action(result)
    }

    /// `S` / `U`: stages or unstages everything.
    pub fn git_stage_all(&mut self, stage: bool) -> Result<(), String> {
        let root = self.git_root()?;
        let status = self.git_status().cloned().unwrap_or_default();
        if stage {
            for file in status.conflicted() {
                self.git_check_resolved(&root, file)?;
            }
        }
        let paths: Vec<&str> = if stage {
            status.unstaged().map(|f| f.path.as_str()).collect()
        } else {
            status.staged().map(|f| f.path.as_str()).collect()
        };
        if paths.is_empty() {
            return Err(if stage {
                "Nothing to stage"
            } else {
                "Nothing staged"
            }
            .into());
        }
        let result = if stage {
            git::stage(&root, &paths)
        } else {
            git::unstage(&root, &paths)
        };
        self.git_after_action(result)
    }

    /// `x`: asks (in a popup) before throwing away the selected file's
    /// unstaged changes.
    pub fn git_ask_discard(&mut self) -> Result<(), String> {
        if self
            .git_gui()
            .is_some_and(|g| g.panel != super::git_gui::GitPanel::Files)
        {
            return Err("Choose a file (in [1] Files) to discard".into());
        }
        let (file, staged) = self.git_selected_file().ok_or("No file selected")?;
        if staged || file.unstaged.is_none() {
            return Err(format!("{} has no unstaged changes to discard", file.path));
        }
        let what = if file.unstaged == Some('U') {
            format!(
                "Delete {}? It's untracked, so it can't be got back.",
                file.path
            )
        } else {
            format!(
                "Discard the changes to {}? They can't be got back.",
                file.path
            )
        };
        self.git.discarding = Some(file);
        let span = |text: &str, style: Option<&str>| super::popup::PopupSpan {
            text: text.to_string(),
            style: style.map(str::to_string),
        };
        self.open_popup(super::popup::Popup {
            name: "git-discard".into(),
            title: "Discard changes".into(),
            lines: vec![
                vec![span(&what, None)],
                vec![],
                vec![
                    span("y", Some("ui.popup.title")),
                    span(" discard   ", None),
                    span("n", Some("ui.popup.title")),
                    span(" keep", None),
                ],
            ],
            footer: String::new(),
            keys: vec![
                ("y".into(), "git_discard_confirmed".into()),
                ("n".into(), "popup_close".into()),
            ],
            focus: true,
            ..super::popup::Popup::default()
        });
        Ok(())
    }

    /// `y` in that popup: discards.
    pub fn git_discard_confirmed(&mut self) -> Result<(), String> {
        self.close_popup();
        let file = self.git.discarding.take().ok_or("Nothing to discard")?;
        let root = self.git_root()?;
        let result = git::discard(&root, &file);
        // An open buffer of it shows what's on disk now.
        self.check_disk_changes();
        self.git_after_action(result)?;
        self.set_message(Message::info(format!(
            "Discarded the changes to {}",
            file.path
        )));
        Ok(())
    }

    /// `c`: asks for a commit message (an input box).
    pub fn git_ask_commit(&mut self) -> Result<(), String> {
        let status = self.git_status().ok_or("Not in a git repository")?;
        let staged = status.staged().count();
        let conflicted = status.conflicted().count();
        let merging = self
            .git_merging()
            .map(|m| m.lines().next().unwrap_or("").to_string());
        if conflicted > 0 {
            let plural = if conflicted == 1 { "" } else { "s" };
            return Err(format!(
                "Resolve and stage the {conflicted} file{plural} in conflict first"
            ));
        }
        // A merge commits even if it changed nothing (all ours).
        if staged == 0 && merging.is_none() {
            return Err("Nothing staged to commit (s stages a file, S everything)".into());
        }
        let plural = if staged == 1 { "" } else { "s" };
        let (title, message) = match &merging {
            Some(message) => ("Commit the merge".to_string(), message.as_str()),
            None => (format!("Commit {staged} file{plural}"), ""),
        };
        let mut input = super::input_box::InputBox::new(&title, message, "git_commit_message");
        input.placeholder = "Message".into();
        self.open_input_box(input);
        Ok(())
    }

    /// Commits what's staged with `message`.
    pub fn git_commit(&mut self, message: &str) -> Result<(), String> {
        if message.trim().is_empty() {
            return Err("A commit needs a message".into());
        }
        let root = self.git_root()?;
        let result = git::commit(&root, message);
        let id = match result {
            Ok(id) => id,
            Err(error) => return self.git_after_action(Err(error)),
        };
        self.git_after_action(Ok(()))?;
        let first = message.lines().next().unwrap_or("");
        self.set_message(Message::info(format!("Committed {id}: {first}")));
        Ok(())
    }

    /// `<CR>` on a file: opens it (back in the editor).
    pub fn git_open_selected(&mut self) -> Result<(), String> {
        let root = self.git_root()?;
        let (file, _) = self.git_selected_file().ok_or("No file selected")?;
        let path = root.join(&file.path);
        if !path.exists() {
            return Err(format!("{} was deleted", file.path));
        }
        self.set_mode(Mode::Normal);
        self.open(&path).map_err(|e| e.to_string())?;
        if file.conflicted() {
            self.goto_first_conflict();
        }
        Ok(())
    }

    /// `M` in the git view: asks before merging the selected branch into
    /// the current one; while a merge is stopped for conflicts, asks
    /// before aborting it instead.
    pub fn git_ask_merge(&mut self) -> Result<(), String> {
        if let Some(message) = self.git_merging() {
            let what = format!(
                "Abort \"{}\"? Everything goes back to how it was before the merge, \
                 conflicts resolved so far too.",
                message.lines().next().unwrap_or("the merge")
            );
            self.git_ask(
                "Abort the merge",
                &what,
                "abort",
                "git_merge_abort_confirmed",
            );
            return Ok(());
        }
        let gui = self.git_gui().ok_or("The git view isn't open")?;
        if gui.panel != super::git_gui::GitPanel::Branches {
            return Err("Choose a branch (in [2] Branches) to merge".into());
        }
        let branch = gui
            .branches
            .get(gui.branch)
            .ok_or("No branch selected")?
            .clone();
        if branch.current {
            return Err(format!("{} is the current branch", branch.name));
        }
        let into = self.git_branch().unwrap_or("HEAD").to_string();
        let what = format!("Merge {} into {into}?", branch.name);
        self.git.merging_in = Some(branch.name);
        self.git_ask("Merge", &what, "merge", "git_merge_confirmed");
        Ok(())
    }

    /// A yes-or-no popup for `command`.
    fn git_ask(&mut self, title: &str, what: &str, yes: &str, command: &str) {
        let span = |text: &str, style: Option<&str>| super::popup::PopupSpan {
            text: text.to_string(),
            style: style.map(str::to_string),
        };
        self.open_popup(super::popup::Popup {
            name: format!("git-{command}"),
            title: title.into(),
            lines: vec![
                vec![span(what, None)],
                vec![],
                vec![
                    span("y", Some("ui.popup.title")),
                    span(&format!(" {yes}   "), None),
                    span("n", Some("ui.popup.title")),
                    span(" cancel", None),
                ],
            ],
            footer: String::new(),
            keys: vec![
                ("y".into(), command.into()),
                ("n".into(), "popup_close".into()),
            ],
            focus: true,
            ..super::popup::Popup::default()
        });
    }

    /// `y` to merging: merges, and on conflicts lists them in the files.
    pub fn git_merge_confirmed(&mut self) -> Result<(), String> {
        self.close_popup();
        let name = self.git.merging_in.take().ok_or("Nothing to merge")?;
        let root = self.git_root()?;
        let result = git::merge(&root, &name);
        // Open buffers of the merged files show what's on disk now.
        self.check_disk_changes();
        let outcome = match result {
            Ok(outcome) => outcome,
            Err(error) => return self.git_after_action(Err(error)),
        };
        self.git_after_action(Ok(()))?;
        let message = match outcome {
            git::MergeOutcome::Merged(how) => format!("Merged {name}: {how}"),
            git::MergeOutcome::Conflicts => {
                let n = self.git_status().map_or(0, |s| s.conflicted().count());
                if let Some(gui) = self.git_gui.as_mut() {
                    gui.panel = super::git_gui::GitPanel::Files;
                }
                self.git.selected = 0;
                self.git_select_file(0);
                let plural = if n == 1 { "" } else { "s" };
                format!(
                    "Merging {name} stopped: {n} file{plural} in conflict. \
                     ⏎ opens one at its first conflict, M aborts"
                )
            }
        };
        self.set_message(Message::info(message));
        Ok(())
    }

    /// `y` to aborting the merge.
    pub fn git_merge_abort_confirmed(&mut self) -> Result<(), String> {
        self.close_popup();
        let root = self.git_root()?;
        let result = git::merge_abort(&root);
        self.check_disk_changes();
        self.git_after_action(result)?;
        self.set_message(Message::info("Aborted the merge"));
        Ok(())
    }

    /// Every open buffer's base text (`git-base`), again.
    pub fn git_refresh_all(&mut self) {
        // Asked for (focus, `:git_refresh`, git heard): those git couldn't
        // read are tried again too.
        self.git.unreadable.clear();
        let ids: Vec<DocumentId> = self.buffers().iter().map(|b| b.id).collect();
        for id in ids {
            self.git_refresh(id);
        }
        if self
            .buffers()
            .iter()
            .all(|b| self.git.files.get(&b.id).is_none_or(|f| f.base.is_none()))
        {
            // No file in a repository: the branch of the folder ferra's in.
            self.git.branch = std::env::current_dir().ok().and_then(|d| git::branch(&d));
        }
        self.git_refresh_status();
        self.git_gui_reload();
    }

    /// After a batch of events: each opened or saved file's base text
    /// (`git-base`) again, then the repository's status once. `git status`
    /// is for the whole repository, so a `:wa` or an agent's rename saving
    /// 30 files reads it once, not 30 times, on the loop's thread.
    pub fn git_saw(&mut self, events: &[Event]) {
        let paths: Vec<std::path::PathBuf> = events
            .iter()
            .filter_map(|event| match event {
                Event::Opened { path } | Event::AfterSave { path } => {
                    Some(std::fs::canonicalize(path).unwrap_or_else(|_| path.clone()))
                }
                _ => None,
            })
            .collect();
        if paths.is_empty() {
            return;
        }
        let ids: Vec<DocumentId> = self
            .buffers()
            .iter()
            .map(|b| b.id)
            .filter(|&id| {
                self.document_by_id(id)
                    .and_then(|d| d.path())
                    .and_then(|p| std::fs::canonicalize(p).ok())
                    .is_some_and(|p| paths.contains(&p))
            })
            .collect();
        for id in ids {
            self.git_refresh(id);
        }
        self.git_refresh_status();
    }

    /// Before drawing: diffs the buffers whose text changed since.
    pub fn update_git_changes(&mut self) {
        if !self.options.git {
            return;
        }
        let ids: Vec<DocumentId> = self.git.files.keys().copied().collect();
        for id in ids {
            let Some(document) = self.document_by_id(id) else {
                self.git.files.remove(&id);
                continue;
            };
            let edits = document.edit_count();
            let file = &self.git.files[&id];
            if file.made_at == Some(edits) {
                continue;
            }
            let text = document.buffer().text();
            let hunks = match &file.base {
                Some(base) => git::line_changes(base, &text),
                None => Vec::new(),
            };
            let conflicts = git::conflicts(text.lines());
            let had = !file.conflicts.is_empty();
            let file = self.git.files.get_mut(&id).expect("just looked");
            file.hunks = hunks;
            file.made_at = Some(edits);
            if had || !conflicts.is_empty() {
                let hints = super::conflicts::conflict_hints(&conflicts);
                if let Some(document) = self.document_by_id_mut(id) {
                    document.set_virtual_text("conflicts", hints);
                }
            }
            self.git.files.get_mut(&id).expect("just looked").conflicts = conflicts;
        }
    }

    /// Buffer `id`'s changes against its base (`git-base`).
    pub fn git_hunks(&self, id: DocumentId) -> &[Hunk] {
        if !self.options.git {
            return &[];
        }
        self.git.files.get(&id).map_or(&[], |f| f.hunks.as_slice())
    }

    /// Buffer `id`'s merge conflicts (as of the last diff).
    pub fn git_conflicts(&self, id: DocumentId) -> &[Conflict] {
        if !self.options.git {
            return &[];
        }
        self.git
            .files
            .get(&id)
            .map_or(&[], |f| f.conflicts.as_slice())
    }

    /// The message of a merge stopped for conflicts, if one is.
    pub fn git_merging(&self) -> Option<&str> {
        self.git.merging.as_deref().filter(|_| self.options.git)
    }

    /// The current buffer's counts of changed lines, if it's in git.
    pub fn git_counts(&self) -> Option<ChangeCounts> {
        if !self.options.git {
            return None;
        }
        let file = self.git.files.get(&self.document.id())?;
        file.base.as_ref()?;
        Some(git::counts(&file.hunks))
    }

    pub fn git_branch(&self) -> Option<&str> {
        self.git.branch.as_deref().filter(|_| self.options.git)
    }

    /// How far the branch is ahead of and behind its upstream.
    pub fn git_ahead_behind(&self) -> Option<(usize, usize)> {
        self.git.ahead_behind.filter(|_| self.options.git)
    }

    /// Each time round the event loop: blames the cursor's line once it's
    /// rested there a moment in normal mode (in the background), and shows
    /// it after the line; takes it away when the cursor moves on, the text
    /// changes, or another mode starts. Returns whether there's anything
    /// new to draw.
    pub fn update_git_blame(&mut self) -> bool {
        let here = (
            self.document.id(),
            self.document.cursor().row,
            self.document.buffer().edit_seq(),
        );
        let wanted = self.options.git
            && self.options.git_blame
            && self.resting()
            && self.document.path().is_some();
        let mut changed = false;
        // Shown for somewhere else: it goes.
        if let Some(shown) = self.git.blame_shown
            && (!wanted || shown != here)
        {
            if let Some(document) = self.document_by_id_mut(shown.0) {
                document.clear_virtual_text("blame");
            }
            self.git.blame_shown = None;
            changed = true;
        }
        if !wanted {
            self.git.blame_seen = None;
            self.git.blame_asked = None;
            self.git.blame_job = None;
            return changed;
        }
        // Its answer, if it's still for here.
        if let Some((at, receiver)) = &self.git.blame_job
            && let Ok(blame) = receiver.try_recv()
        {
            let at = *at;
            self.git.blame_job = None;
            if let Some(blame) = blame.filter(|_| at == here) {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs() as i64);
                self.document.set_virtual_text(
                    "blame",
                    vec![VirtualText {
                        at: crate::core::Position::new(here.1, 0),
                        text: blame.describe(now),
                        style: "ui.virtual.blame".into(),
                        source: "blame".into(),
                        end_of_line: true,
                    }],
                );
                self.git.blame_shown = Some(here);
                changed = true;
            }
        }
        if self.git.blame_asked == Some(here) || self.git.blame_job.is_some() {
            return changed;
        }
        match self.git.blame_seen {
            Some((at, since)) if at == here => {
                if since.elapsed() >= BLAME_REST {
                    let path = self
                        .document
                        .path()
                        .map(|p| p.to_path_buf())
                        .expect("checked");
                    let text = self.document.buffer().text();
                    let (sender, receiver) = crate::wake::channel();
                    std::thread::spawn(move || {
                        let _ = sender.send(git::blame_line(&path, here.1, &text));
                    });
                    self.git.blame_job = Some((here, receiver));
                    self.git.blame_asked = Some(here);
                }
            }
            _ => self.git.blame_seen = Some((here, std::time::Instant::now())),
        }
        changed
    }

    /// When blame's next to be looked at, while it waits for the cursor
    /// to rest (git's answer wakes the loop by itself).
    pub fn git_blame_due(&self) -> Option<std::time::Instant> {
        if self.git.blame_job.is_some() {
            return None;
        }
        self.git
            .blame_seen
            .filter(|(at, _)| self.git.blame_asked != Some(*at))
            .map(|(_, since)| since + BLAME_REST)
    }

    /// `f` `p` `P`: fetches, pulls or pushes in the background.
    pub fn git_remote(&mut self, op: git::RemoteOp) -> Result<(), String> {
        if let Some((running, _)) = &self.git.job {
            return Err(format!("Still {}…", running.doing().to_lowercase()));
        }
        let root = self.git_root()?;
        let branch = git::branches(&root)
            .into_iter()
            .find(|b| b.current)
            .map(|b| (b.name, !b.upstream.is_empty()));
        if op == git::RemoteOp::Push && branch.is_none() {
            return Err("Not on a branch to push".into());
        }
        let receiver = git::start_remote(&root, op, branch);
        self.git.job = Some((op, receiver));
        self.set_message(Message::info(format!("{}…", op.doing())));
        Ok(())
    }

    /// Whether a fetch, pull or push is running (so its news is waited for).
    pub fn git_job_running(&self) -> bool {
        self.git.job.is_some()
    }

    /// Takes a running job's news: its progress as the message, and at
    /// the end what happened, everything read again (a pull changes files).
    /// Returns whether there's anything new to draw.
    pub fn update_git_job(&mut self) -> bool {
        let Some((op, receiver)) = &self.git.job else {
            return false;
        };
        let op = *op;
        let mut progress = None;
        let mut done = None;
        loop {
            match receiver.try_recv() {
                Ok(git::RemoteUpdate::Progress(text)) => progress = Some(text),
                Ok(git::RemoteUpdate::Done(result)) => {
                    done = Some(result);
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    done = Some(Err("git stopped".into()));
                    break;
                }
            }
        }
        if let Some(result) = done {
            self.git.job = None;
            match result {
                Ok(_) => self.set_message(Message::info(op.done())),
                Err(error) => {
                    self.set_message(Message::error(format!("{} failed: {error}", op.doing())))
                }
            }
            if op == git::RemoteOp::Pull {
                self.check_disk_changes();
            }
            self.git_refresh_all();
            return true;
        }
        if let Some(text) = progress {
            self.set_message(Message::info(format!("{}: {text}", op.doing())));
            return true;
        }
        false
    }

    /// Switches branch, refusing while buffers have unsaved changes (they'd
    /// be left showing the old branch's files); open files then show the
    /// new branch's.
    pub fn git_switch_branch(&mut self, name: &str) -> Result<(), String> {
        let root = self.git_root()?;
        if self.git_branch() == Some(name) {
            return Err(format!("Already on {name}"));
        }
        self.git_check_saved()?;
        git::switch(&root, name)?;
        self.check_disk_changes();
        self.git_refresh_all();
        self.set_message(Message::info(format!("Switched to {name}")));
        Ok(())
    }

    /// Refuses while buffers have unsaved changes: what git's about to do
    /// changes files on disk, which they'd no longer match.
    fn git_check_saved(&self) -> Result<(), String> {
        let unsaved = self.buffers().iter().filter(|b| b.modified).count();
        if unsaved > 0 {
            return Err(format!(
                "Save or undo the unsaved changes first ({unsaved} buffer{} with them)",
                if unsaved == 1 { "" } else { "s" }
            ));
        }
        Ok(())
    }

    /// `C`: asks for the last commit's message again (to edit), to fold
    /// what's staged into it. Says so if it's been pushed.
    pub fn git_ask_amend(&mut self) -> Result<(), String> {
        let root = self.git_root()?;
        let message = git::last_message(&root).ok_or("There's no commit to amend yet")?;
        let short = git::log(&root, "HEAD", 1)
            .first()
            .map(|c| c.short.clone())
            .unwrap_or_default();
        // Its upstream has it too when the branch isn't ahead of it.
        let pushed = matches!(self.git_ahead_behind(), Some((0, _)));
        let title = if pushed {
            format!("Amend {short} (already pushed)")
        } else {
            format!("Amend {short}")
        };
        let mut input = super::input_box::InputBox::new(&title, "", "git_amend_message");
        input.field.set_text(&message);
        input.placeholder = "Message".into();
        self.open_input_box(input);
        Ok(())
    }

    /// Folds what's staged into the last commit, with `message`.
    pub fn git_amend(&mut self, message: &str) -> Result<(), String> {
        if message.trim().is_empty() {
            return Err("A commit needs a message".into());
        }
        let root = self.git_root()?;
        let id = match git::amend(&root, message) {
            Ok(id) => id,
            Err(error) => return self.git_after_action(Err(error)),
        };
        self.git_after_action(Ok(()))?;
        let first = message.lines().next().unwrap_or("");
        self.set_message(Message::info(format!("Amended {id}: {first}")));
        Ok(())
    }

    /// `z`: asks for a message (optional), to stash every change.
    pub fn git_ask_stash(&mut self) -> Result<(), String> {
        self.git_root()?;
        self.git_check_saved()?;
        if self.git_status().is_none_or(|s| s.files.is_empty()) {
            return Err("No changes to stash".into());
        }
        let mut input =
            super::input_box::InputBox::new("Stash all changes", "", "git_stash_message");
        input.placeholder = "Message (optional)".into();
        self.open_input_box(input);
        Ok(())
    }

    /// Stashes every change (untracked files too), with `message`.
    pub fn git_stash(&mut self, message: &str) -> Result<(), String> {
        let root = self.git_root()?;
        self.git_check_saved()?;
        let result = git::stash_push(&root, message);
        self.check_disk_changes();
        self.git_after_action(result)?;
        self.set_message(Message::info("Stashed your changes (Z puts them back)"));
        Ok(())
    }

    /// `Z`: a picker of the stashes, to pop one.
    pub fn git_stash_picker(&mut self) -> Result<(), String> {
        let root = self.git_root()?;
        let stashes = git::stashes(&root);
        if stashes.is_empty() {
            return Err("No stashes".into());
        }
        let items = stashes
            .into_iter()
            .map(|s| super::picker::PickerItem {
                action: super::picker::PickerAction::RunWith(
                    "git_stash_pop".into(),
                    vec![s.name.clone()],
                ),
                label: s.subject,
                detail: s.name,
            })
            .collect();
        // Labels start with what's useful ("On main: wip").
        let picker = super::picker::Picker::new("Stashes: put one back", items).keep_label_start();
        self.open_picker(picker);
        Ok(())
    }

    /// Puts stash `name`'s changes back, and drops it.
    pub fn git_stash_pop(&mut self, name: &str) -> Result<(), String> {
        let root = self.git_root()?;
        self.git_check_saved()?;
        let result = git::stash_pop(&root, name);
        self.check_disk_changes();
        self.git_after_action(result)?;
        self.set_message(Message::info(format!("Put back {name}")));
        Ok(())
    }

    /// `:git_branch`: a picker of the branches, to switch to one.
    pub fn git_branch_picker(&mut self) -> Result<(), String> {
        let root = self.git_root()?;
        let items = git::branches(&root)
            .into_iter()
            .map(|b| super::picker::PickerItem {
                detail: match (b.current, b.track.is_empty()) {
                    (true, _) => "current".into(),
                    (false, false) => b.track.clone(),
                    (false, true) => b.upstream.clone(),
                },
                action: super::picker::PickerAction::RunWith(
                    "git_switch".into(),
                    vec![b.name.clone()],
                ),
                label: b.name,
            })
            .collect();
        self.open_picker(super::picker::Picker::new("Branches", items));
        Ok(())
    }

    /// `n`: asks for a new branch's name (made where HEAD is).
    pub fn git_ask_new_branch(&mut self) -> Result<(), String> {
        self.git_root()?;
        let from = self.git_branch().unwrap_or("HEAD").to_string();
        let mut input = super::input_box::InputBox::new(
            &format!("New branch from {from}"),
            "",
            "git_new_branch",
        );
        input.placeholder = "Name".into();
        self.open_input_box(input);
        Ok(())
    }

    /// Makes branch `name` and switches to it.
    pub fn git_new_branch(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("A branch needs a name".into());
        }
        let root = self.git_root()?;
        let result = git::create_branch(&root, name);
        self.git_after_action(result)?;
        self.set_message(Message::info(format!("Made and switched to {name}")));
        Ok(())
    }

    /// `d` (`D`: even if unmerged): asks before deleting the branch
    /// selected in the git view.
    pub fn git_ask_delete_branch(&mut self, force: bool) -> Result<(), String> {
        let gui = self.git_gui().ok_or("The git view isn't open")?;
        if gui.panel != super::git_gui::GitPanel::Branches {
            return Err("Choose a branch (in [2] Branches) to delete".into());
        }
        let branch = gui
            .branches
            .get(gui.branch)
            .ok_or("No branch selected")?
            .clone();
        if branch.current {
            return Err(format!(
                "{} is checked out: switch to another branch first",
                branch.name
            ));
        }
        let what = if force {
            format!(
                "Delete {}, even if it isn't merged? Its commits may be lost.",
                branch.name
            )
        } else {
            format!("Delete branch {}?", branch.name)
        };
        self.git.deleting = Some((branch.name, force));
        let span = |text: &str, style: Option<&str>| super::popup::PopupSpan {
            text: text.to_string(),
            style: style.map(str::to_string),
        };
        self.open_popup(super::popup::Popup {
            name: "git-delete-branch".into(),
            title: "Delete branch".into(),
            lines: vec![
                vec![span(&what, None)],
                vec![],
                vec![
                    span("y", Some("ui.popup.title")),
                    span(" delete   ", None),
                    span("n", Some("ui.popup.title")),
                    span(" keep", None),
                ],
            ],
            keys: vec![
                ("y".into(), "git_delete_branch_confirmed".into()),
                ("n".into(), "popup_close".into()),
            ],
            focus: true,
            ..super::popup::Popup::default()
        });
        Ok(())
    }

    /// `y` in that popup: deletes it.
    pub fn git_delete_branch_confirmed(&mut self) -> Result<(), String> {
        self.close_popup();
        let (name, force) = self.git.deleting.take().ok_or("Nothing to delete")?;
        let root = self.git_root()?;
        let result = git::delete_branch(&root, &name, force).map_err(|e| {
            if e.contains("not fully merged") {
                format!("{name} isn't merged: D deletes it anyway")
            } else {
                e
            }
        });
        self.git_after_action(result)?;
        self.set_message(Message::info(format!("Deleted {name}")));
        Ok(())
    }

    /// `]c` / `[c`: to the `count`th next (or previous) change.
    pub fn goto_git_change(&mut self, forward: bool, count: usize) -> Result<(), String> {
        let row = self.document.cursor().row;
        let starts: Vec<usize> = self
            .git_hunks(self.document.id())
            .iter()
            .map(Hunk::first_row)
            .collect();
        let mut target = None;
        let mut from = row;
        for _ in 0..count.max(1) {
            let next = if forward {
                starts.iter().copied().find(|&r| r > from)
            } else {
                starts.iter().rev().copied().find(|&r| r < from)
            };
            match next {
                Some(r) => {
                    target = Some(r);
                    from = r;
                }
                None => break,
            }
        }
        let Some(row) = target else {
            return Err(if starts.is_empty() {
                "No changes".to_string()
            } else if forward {
                "No more changes below".to_string()
            } else {
                "No more changes above".to_string()
            });
        };
        self.push_jump();
        let col = crate::core::motion::first_non_blank(self.document.buffer(), row);
        self.document
            .set_cursor(crate::core::Position::new(row, col));
        self.reveal_cursor();
        let hunks = self.git_hunks(self.document.id()).len();
        let index = starts.iter().position(|&r| r == row).map_or(0, |i| i + 1);
        self.set_message(Message::info(format!("Change {index} of {hunks}")));
        Ok(())
    }
}

/// When the file or folder at `path` was last changed, if it's there.
fn modified(path: &std::path::Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::ChangeKind;

    #[test]
    fn changes_follow_edits_and_saves() {
        let Some(dir) = crate::git::tests_support::repo() else {
            eprintln!("git isn't available: skipped");
            return;
        };
        let mut editor = Editor::default();
        editor.open(&dir.path().join("file.txt")).unwrap();
        let id = editor.document.id();
        editor.git_refresh(id);
        editor.update_git_changes();
        assert_eq!(editor.git_hunks(id), []);
        assert_eq!(editor.git_branch(), Some("main"));

        let end = editor.document.buffer().line_end(1);
        editor.document.insert(end, "\nthree");
        editor.update_git_changes();
        let hunks = editor.git_hunks(id);
        assert_eq!(hunks.len(), 1);
        assert_eq!((hunks[0].kind, hunks[0].start), (ChangeKind::Added, 2));
        assert_eq!(editor.git_counts().unwrap().added, 1);

        editor.document.set_cursor(crate::core::Position::new(0, 0));
        editor.goto_git_change(true, 1).unwrap();
        assert_eq!(editor.document.cursor().row, 2);
        assert!(editor.goto_git_change(true, 1).is_err(), "no more below");
        assert!(editor.goto_git_change(false, 1).is_err(), "none above");
    }

    #[test]
    fn git_base_head_keeps_staged_changes_marked() {
        let Some(dir) = crate::git::tests_support::repo() else {
            eprintln!("git isn't available: skipped");
            return;
        };
        let root = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::write(root.join("file.txt"), "one\ntwo\nthree\n").unwrap();
        crate::git::stage(&root, &["file.txt"]).unwrap();
        let mut editor = Editor::default();
        editor.open(&root.join("file.txt")).unwrap();
        let id = editor.document.id();
        editor.git_refresh(id);
        editor.update_git_changes();
        assert_eq!(editor.git_hunks(id), [], "staged: no marks");

        editor
            .set_option("git-base", toml::Value::String("head".into()), false)
            .unwrap();
        editor.update_git_changes();
        let hunks = editor.git_hunks(id);
        assert_eq!(hunks.len(), 1, "against HEAD, read again when set");
        assert_eq!((hunks[0].kind, hunks[0].start), (ChangeKind::Added, 2));

        editor
            .set_option("git-base", toml::Value::String("staged".into()), false)
            .unwrap();
        editor.update_git_changes();
        assert_eq!(editor.git_hunks(id), []);
    }

    #[test]
    fn a_batch_of_saves_reads_each_base_and_the_status_once() {
        let Some(dir) = crate::git::tests_support::repo() else {
            eprintln!("git isn't available: skipped");
            return;
        };
        let root = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::write(root.join("two.txt"), "a\n").unwrap();
        crate::git::stage(&root, &["two.txt"]).unwrap();
        let mut editor = Editor::default();
        editor.open(&root.join("two.txt")).unwrap();
        let two = editor.document.id();
        editor.open(&root.join("file.txt")).unwrap();
        let file = editor.document.id();
        editor.git_refresh(two);
        editor.git_refresh(file);
        editor.update_git_changes();
        assert_eq!(editor.git_hunks(file), []);

        // Both changed and staged behind the editor's back, then "saved".
        for (name, text) in [("file.txt", "one\ntwo\nthree\n"), ("two.txt", "a\nb\n")] {
            std::fs::write(root.join(name), text).unwrap();
        }
        crate::git::stage(&root, &["file.txt", "two.txt"]).unwrap();
        editor.document.insert_str("zero\n");
        let runs = crate::git::STATUS_RUNS.with(|n| n.get());
        editor.git_saw(&[
            Event::AfterSave {
                path: root.join("file.txt"),
            },
            Event::BufferChanged,
            Event::AfterSave {
                path: root.join("two.txt"),
            },
        ]);
        assert_eq!(
            crate::git::STATUS_RUNS.with(|n| n.get()),
            runs + 1,
            "status once"
        );
        editor.update_git_changes();
        // The buffer's "zero\none\ntwo\n" against the new base: one line
        // added, one removed.
        assert_eq!(
            editor.git_hunks(file).len(),
            2,
            "file.txt's base read again"
        );
        assert!(
            !editor.git_hunks(two).is_empty(),
            "two.txt's base read again"
        );

        editor.git_saw(&[Event::BufferChanged]);
        assert_eq!(
            crate::git::STATUS_RUNS.with(|n| n.get()),
            runs + 1,
            "nothing saved"
        );
    }

    #[test]
    fn untracked_files_and_git_off_have_none() {
        let Some(dir) = crate::git::tests_support::repo() else {
            return;
        };
        std::fs::write(dir.path().join("new.txt"), "x\n").unwrap();
        let mut editor = Editor::default();
        editor.open(&dir.path().join("new.txt")).unwrap();
        let id = editor.document.id();
        editor.git_refresh(id);
        editor.update_git_changes();
        assert_eq!(editor.git_hunks(id), []);
        assert_eq!(editor.git_counts(), None);

        editor.open(&dir.path().join("file.txt")).unwrap();
        editor
            .set_option("git", toml::Value::Boolean(false), false)
            .unwrap();
        editor.git_refresh(editor.document.id());
        editor.document.insert_str("changed ");
        editor.update_git_changes();
        assert_eq!(editor.git_hunks(editor.document.id()), []);
    }
}
