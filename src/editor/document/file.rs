//! Opening and saving a document's file.
//!
//! - `Document` holds the path, format and two pieces of save state:
//!   - **Modified tracking:** `History` gives each committed state a
//!     `Revision`. The document is modified when its revision differs from the
//!     saved one, so undoing back to the save clears `[+]`.
//!   - **External changes:** the file's `FileStamp` at read/write time (its
//!     times, size and identity, and while those are too recent to trust, a
//!     hash of the contents: see `files::stamp`). A save refuses to overwrite
//!     a file that `files::recheck` finds changed since, an existing file
//!     the document never read, or a file whose permissions make it
//!     read-only (`files::is_read_only`), unless forced with `!`.
//! - **Read-only files:** a file this user can't write is flagged when it's
//!   read, reloaded, saved or moved (`Document::file_is_read_only`, `[RO]`
//!   in the status line, tab and tree), and looked at again by every
//!   `disk_state` (a `chmod` doesn't always move the change time: it may
//!   land in the same clock tick as the last write). Editing still works:
//!   the save check above is what protects the file, the flag only says so
//!   sooner.
//! - Noticing external changes: `Document::disk_state` rechecks the file
//!   against the stamp it last read or wrote (`Changed`, `Deleted`).
//!   `Editor::check_disk_changes` runs on `FocusGained` (the app turns on
//!   terminal focus reporting) and `:checktime`, and `switch_to` checks the
//!   buffer it switches to. With `watch-files` (on by default), the folders
//!   holding open files are watched with the system's notifications
//!   (`files::FolderWatch`), and a change heard there runs it through
//!   `App::check_files_while_idle` (see `app/watch_files.rs`), which does
//!   nothing unless the app is idle (normal mode, no keys pending), so a
//!   reload never lands mid-insert or under a pending operator. While a folder
//!   can't be watched, the files are looked at once a second instead. Each
//!   of the agent's tool calls checks first, whatever `watch-files` says
//!   (`Editor::check_disk_changes_for_agent`), but leaves the active buffer
//!   while the app couldn't reload it (`Editor::hold_active_reload`), and
//!   only reports problems, not reloads. An
//!   unmodified buffer reloads with
//!   `Document::reload_in_place`, which replaces only the part of the text
//!   between the common prefix and suffix, as one undo step, so the cursor and
//!   marks outside it stay put and `u` undoes it. `:e!` uses the same reload. A
//!   modified buffer (or a deleted file) gets one warning;
//!   `acknowledge_disk_state` stops it repeating until the file changes again.
//! - On the `:` line, a trailing `!` sets `Invocation::bang`, which file

use std::path::{Path, PathBuf};

use super::Document;
use crate::core::{Buffer, DEFAULT_FALLBACK, Encoding, FileEncoding, Position, TextFormat, indent};
use crate::files::{self, FileError};

/// What was found when opening a file, for the status message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenInfo {
    pub path: PathBuf,
    /// The file didn't exist; it will be created on save.
    pub new_file: bool,
    /// This user may not write it (`[readonly]`, as Neovim says).
    pub read_only: bool,
    pub lines: usize,
    pub bytes: usize,
    pub format: TextFormat,
}

/// How the file on disk compares with what the document last read or wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskState {
    /// Nothing new (or no file to compare with, or already reported).
    Unchanged,
    /// Another program changed (or created) the file.
    Changed,
    /// The file is gone.
    Deleted,
}

/// What was written by a save, for the status message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveInfo {
    pub path: PathBuf,
    pub lines: usize,
    pub bytes: usize,
}

impl Document {
    /// Opens `path`. A path that doesn't exist yet gives an empty document
    /// that will create the file when saved. Files that aren't UTF-8 (and
    /// have no byte-order mark) are read as Windows-1252.
    pub fn open(path: &Path) -> Result<(Document, OpenInfo), FileError> {
        Self::open_with(path, DEFAULT_FALLBACK)
    }

    /// [`Document::open`], reading files that aren't UTF-8 (and have no
    /// byte-order mark) as `fallback`.
    pub fn open_with(
        path: &Path,
        fallback: &'static Encoding,
    ) -> Result<(Document, OpenInfo), FileError> {
        let path = path.to_path_buf();
        let Some(contents) = files::read(&path)? else {
            let document = Document {
                path: Some(path.clone()),
                ..Document::default()
            };
            let info = OpenInfo {
                path,
                new_file: true,
                read_only: false,
                lines: 0,
                bytes: 0,
                format: TextFormat::default(),
            };
            return Ok((document, info));
        };

        let (text, format) = decode(&path, &contents.bytes, fallback)?;
        let buffer = Buffer::from_text(&text);
        let document = Document {
            detected_indent: indent::detect(&buffer),
            buffer,
            path: Some(path.clone()),
            format,
            saved_encoding: format.encoding,
            saved_line_ending: format.line_ending,
            disk_stamp: contents.stamp,
            file_read_only: files::is_read_only(&path),
            ..Document::default()
        };
        let info = OpenInfo {
            path,
            new_file: false,
            read_only: document.file_read_only,
            lines: line_count(contents.bytes.is_empty(), &document),
            bytes: contents.bytes.len(),
            format,
        };
        Ok((document, info))
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Its file was moved to `path` (renamed in the file tree).
    pub(in crate::editor) fn moved_to(&mut self, path: PathBuf) {
        self.file_read_only = files::is_read_only(&path);
        self.path = Some(path);
    }

    /// Whether another program changed or deleted the file since it was
    /// read or written. A state already reported with
    /// [`Document::acknowledge_disk_state`] reads as unchanged until the
    /// file changes again. (`&mut`: a stamp that keeps a hash of the
    /// contents is swapped for one without once that's safe; see
    /// [`files::recheck`].)
    pub fn disk_state(&mut self) -> DiskState {
        let Some(path) = self.path.clone() else {
            return DiskState::Unchanged;
        };
        // Looked at every time, not only when the stamp changed: a `chmod`
        // in the same clock tick as the last write leaves the change time
        // as it was (Linux's is coarse).
        self.file_read_only = files::is_read_only(&path);
        let now = match self.disk_stamp {
            Some(known) => match files::recheck(&path, &known) {
                files::Recheck::Same(fresher) => {
                    self.disk_stamp = Some(fresher);
                    return DiskState::Unchanged;
                }
                files::Recheck::Changed(now) => now,
            },
            None => match files::stamp(&path) {
                None => return DiskState::Unchanged,
                now => now,
            },
        };
        match self.disk_acknowledged {
            Some(None) if now.is_none() => return DiskState::Unchanged,
            Some(Some(acknowledged)) if now.is_some() => {
                if let files::Recheck::Same(fresher) = files::recheck(&path, &acknowledged) {
                    self.disk_acknowledged = Some(Some(fresher));
                    return DiskState::Unchanged;
                }
            }
            _ => {}
        }
        match now {
            Some(_) => DiskState::Changed,
            None => DiskState::Deleted,
        }
    }

    /// Stops [`Document::disk_state`] reporting the file's current state, so
    /// a warning about it is shown once.
    pub fn acknowledge_disk_state(&mut self) {
        self.disk_acknowledged = self.path.as_deref().map(files::stamp);
    }

    /// Takes its file's current state as the one it was read from: for a
    /// file whose metadata changed (its permissions fixed) but whose
    /// contents are known to be the same. Neither [`Document::disk_state`]
    /// nor a save counts that as a change then.
    pub(in crate::editor) fn adopt_disk_state(&mut self) {
        if let Some(path) = &self.path {
            self.disk_stamp = files::stamp(path);
            self.disk_acknowledged = None;
            self.file_read_only = files::is_read_only(path);
        }
    }

    /// Brings in the file's current contents as one undoable change, so
    /// `u` gets the old text back. Only the changed part of the text is
    /// replaced, so the cursor and marks outside it stay put. Returns
    /// `None` if the file no longer exists (the document is left alone).
    pub fn reload_in_place(
        &mut self,
        fallback: &'static Encoding,
    ) -> Result<Option<OpenInfo>, FileError> {
        let path = self.path.clone().ok_or(FileError::NoFileName)?;
        let Some(contents) = files::read(&path)? else {
            return Ok(None);
        };
        let (text, format) = decode(&path, &contents.bytes, fallback)?;
        let cursor = self.cursor;

        self.history.commit();
        let old: Vec<char> = self.buffer.text().chars().collect();
        let new: Vec<char> = text.chars().collect();
        let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let room = old.len().min(new.len()) - prefix;
        let suffix = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take(room)
            .take_while(|(a, b)| a == b)
            .count();
        if old != new {
            let start = position_at(&old, prefix);
            let end = position_at(&old, old.len() - suffix);
            let replacement: String = new[prefix..new.len() - suffix].iter().collect();
            self.delete(start, end);
            self.insert(start, &replacement);
        }
        self.history.commit();

        self.saved_revision = self.history.revision();
        self.disk_stamp = contents.stamp;
        self.disk_acknowledged = None;
        self.file_read_only = files::is_read_only(&path);
        self.format = format;
        self.saved_encoding = format.encoding;
        self.saved_line_ending = format.line_ending;
        self.detected_indent = indent::detect(&self.buffer);
        self.set_cursor(cursor);
        Ok(Some(OpenInfo {
            new_file: false,
            read_only: self.file_read_only,
            lines: line_count(contents.bytes.is_empty(), self),
            bytes: contents.bytes.len(),
            format,
            path,
        }))
    }

    pub fn format(&self) -> TextFormat {
        self.format
    }

    /// `:fileencoding`: saves in `encoding` from now on. Like Vim, that's a
    /// change: the document is modified until it's saved.
    pub fn set_encoding(&mut self, encoding: FileEncoding) {
        self.format.encoding = encoding;
    }

    /// `:line_ending`: saves with `ending` from now on (an unsaved change
    /// until it's saved).
    pub fn set_line_ending(&mut self, ending: crate::core::LineEnding) {
        self.format.line_ending = ending;
    }

    /// The language chosen for it (`:language`), if any.
    pub fn language_override(&self) -> Option<&str> {
        self.language.as_deref()
    }

    /// `:language name`: highlights and treats it as `name` (`None`: as its
    /// name and first line say).
    pub fn set_language(&mut self, language: Option<String>) {
        self.language = language;
    }

    /// The bytes saving would write (as plain UTF-8 if the file's
    /// encoding can't hold the text).
    pub fn contents(&self) -> Vec<u8> {
        let text = self.buffer.text();
        self.format
            .encode_bytes(&text)
            .unwrap_or_else(|_| text.into_bytes())
    }

    /// Saves to `target`, or to the document's own path if `None`.
    ///
    /// Like Vim's `:w`:
    /// - A document without a path adopts `target` as its path.
    /// - Saving to a different path writes a copy; the document keeps its path
    ///   and stays modified.
    /// - Unless `force` is set, refuses to overwrite a file that changed on
    ///   disk since it was read, an existing file this document never read,
    ///   or a file its permissions don't let us write (as Neovim's E505:
    ///   saving renames over it, which the folder alone would allow).
    pub fn save(&mut self, target: Option<&Path>, force: bool) -> Result<SaveInfo, FileError> {
        let (path, is_own_file) = match (target, &self.path) {
            (None, None) => return Err(FileError::NoFileName),
            (None, Some(own)) => (own.clone(), true),
            (Some(target), None) => (target.to_path_buf(), true),
            (Some(target), Some(own)) => (target.to_path_buf(), target == own),
        };

        if !force {
            if files::is_read_only(&path) {
                return Err(FileError::ReadOnly { path });
            }
            let known = if is_own_file { self.disk_stamp } else { None };
            match known {
                Some(known) => {
                    if let files::Recheck::Changed(Some(_)) = files::recheck(&path, &known) {
                        return Err(FileError::ChangedOnDisk { path });
                    }
                }
                None if files::stamp(&path).is_some() => {
                    return Err(FileError::AlreadyExists { path });
                }
                None => {}
            }
        }

        self.history.commit();
        let contents = self
            .format
            .encode_bytes(&self.buffer.text())
            .map_err(|message| FileError::Encoding {
                path: path.clone(),
                message,
            })?;
        let stamp = files::write(&path, &contents)?;

        if is_own_file {
            self.path = Some(path.clone());
            self.saved_revision = self.history.revision();
            self.saved_encoding = self.format.encoding;
            self.saved_line_ending = self.format.line_ending;
            self.disk_stamp = stamp;
            self.disk_acknowledged = None;
            self.file_read_only = files::is_read_only(&path);
            self.saves += 1;
        }
        Ok(SaveInfo {
            lines: line_count(contents.is_empty(), self),
            bytes: contents.len(),
            path,
        })
    }
}

/// The position of char `index` in `text`.
fn position_at(text: &[char], index: usize) -> Position {
    let before = &text[..index];
    let row = before.iter().filter(|&&c| c == '\n').count();
    let col = before.iter().rev().take_while(|&&c| c != '\n').count();
    Position::new(row, col)
}

/// Lines as Vim counts them: an empty file has none.
/// Decodes a file's bytes, as a file error naming `path`.
fn decode(
    path: &Path,
    bytes: &[u8],
    fallback: &'static Encoding,
) -> Result<(String, TextFormat), FileError> {
    TextFormat::decode_bytes(bytes, fallback).map_err(|message| FileError::Encoding {
        path: path.to_path_buf(),
        message,
    })
}

fn line_count(empty: bool, document: &Document) -> usize {
    if empty {
        0
    } else {
        document.buffer.line_count()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::core::LineEnding;

    struct Fixture {
        dir: tempfile::TempDir,
    }

    impl Fixture {
        fn new() -> Self {
            Self {
                dir: tempfile::tempdir().unwrap(),
            }
        }

        fn path(&self, name: &str) -> PathBuf {
            self.dir.path().join(name)
        }

        fn file(&self, name: &str, contents: &str) -> PathBuf {
            let path = self.path(name);
            fs::write(&path, contents).unwrap();
            path
        }
    }

    /// Changes a file behind the document's back, with a distinct mtime.
    fn touch_externally(path: &Path, contents: &str) {
        fs::write(path, contents).unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(later)
            .unwrap();
    }

    #[test]
    fn opens_existing_file() {
        let fx = Fixture::new();
        let path = fx.file("a.txt", "one\ntwo\n");
        let (doc, info) = Document::open(&path).unwrap();
        assert_eq!(doc.buffer().text(), "one\ntwo");
        assert_eq!(doc.path(), Some(path.as_path()));
        assert!(!doc.is_modified());
        assert_eq!((info.new_file, info.lines, info.bytes), (false, 2, 8));
    }

    #[test]
    fn opens_missing_file_as_new() {
        let fx = Fixture::new();
        let (doc, info) = Document::open(&fx.path("new.txt")).unwrap();
        assert!(info.new_file);
        assert_eq!(doc.buffer().text(), "");
        assert!(!doc.is_modified());
    }

    #[test]
    fn save_round_trips_untouched_file_exactly() {
        let fx = Fixture::new();
        for (name, contents) in [("lf", "a\nb\n"), ("crlf", "a\r\nb\r\n"), ("noeol", "a\nb")] {
            let path = fx.file(name, contents);
            let (mut doc, _) = Document::open(&path).unwrap();
            doc.save(None, false).unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap(), contents, "{name}");
        }
    }

    #[test]
    fn edits_are_saved_in_the_files_format() {
        let fx = Fixture::new();
        let path = fx.file("a.txt", "a\r\nb\r\n");
        let (mut doc, _) = Document::open(&path).unwrap();
        doc.insert_str("x\n");
        let info = doc.save(None, false).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "x\r\na\r\nb\r\n");
        assert_eq!((info.lines, info.bytes), (3, 9));
        assert_eq!(doc.format().line_ending, LineEnding::Crlf);
    }

    #[test]
    fn saving_clears_modified() {
        let fx = Fixture::new();
        let (mut doc, _) = Document::open(&fx.path("a.txt")).unwrap();
        doc.insert_str("hi");
        assert!(doc.is_modified());
        doc.save(None, false).unwrap();
        assert!(!doc.is_modified());
        doc.undo();
        assert!(doc.is_modified(), "undoing past the save is a change");
    }

    #[cfg(unix)]
    #[test]
    fn a_read_only_file_is_saved_only_with_bang() {
        use std::os::unix::fs::PermissionsExt;
        // Root may write anything (as in Neovim), so there's nothing to see.
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let fx = Fixture::new();
        let path = fx.file("ro.txt", "one\n");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        let (mut doc, _) = Document::open(&path).unwrap();
        doc.insert_str("x");
        let refused = doc.save(None, false).unwrap_err();
        assert!(matches!(refused, FileError::ReadOnly { .. }), "{refused:?}");
        assert!(
            refused
                .to_string()
                .ends_with("is read-only (add ! to override)")
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "one\n");
        assert!(doc.is_modified());

        doc.save(None, true).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "xone\n");
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o444, "still read-only");
    }

    #[cfg(unix)]
    #[test]
    fn a_read_only_file_is_flagged_when_opened_and_still_edits() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let fx = Fixture::new();
        let path = fx.file("ro.txt", "one\n");
        let (doc, _) = Document::open(&path).unwrap();
        assert!(!doc.file_is_read_only());
        assert!(
            !Document::open(&fx.path("new.txt"))
                .unwrap()
                .0
                .file_is_read_only()
        );

        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        let (mut doc, _) = Document::open(&path).unwrap();
        assert!(doc.file_is_read_only());
        assert!(!doc.is_read_only(), "its text isn't");
        doc.insert_str("x");
        assert_eq!(doc.buffer().text(), "xone");
        doc.save(None, true).unwrap();
        assert!(
            doc.file_is_read_only(),
            "a forced save keeps the permissions"
        );
    }

    #[cfg(unix)]
    #[test]
    fn permissions_changed_while_open_are_noticed_by_the_disk_check() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let fx = Fixture::new();
        let path = fx.file("ro.txt", "one\n");
        let (mut doc, _) = Document::open(&path).unwrap();
        let mode = |m| fs::set_permissions(&path, fs::Permissions::from_mode(m)).unwrap();

        // Whether the stamp shows it depends on the clock tick (Linux's
        // change time is coarse): the flag mustn't.
        mode(0o444);
        doc.disk_state();
        assert!(doc.file_is_read_only());
        doc.reload_in_place(DEFAULT_FALLBACK).unwrap();
        assert!(doc.file_is_read_only());
        assert_eq!(doc.disk_state(), DiskState::Unchanged);

        // With unsaved changes too, and after the change was reported.
        doc.insert_str("x");
        doc.acknowledge_disk_state();
        mode(0o644);
        doc.disk_state();
        assert!(!doc.file_is_read_only());
    }

    #[cfg(unix)]
    #[test]
    fn saving_as_a_read_only_file_flags_it() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let fx = Fixture::new();
        let ro = fx.file("ro.txt", "old\n");
        fs::set_permissions(&ro, fs::Permissions::from_mode(0o444)).unwrap();
        let mut doc = Document::with_text("new\n");
        doc.save(Some(&ro), true).unwrap();
        assert!(doc.file_is_read_only());
    }

    #[test]
    fn new_file_is_created_with_final_newline() {
        let fx = Fixture::new();
        let path = fx.path("new.txt");
        let (mut doc, _) = Document::open(&path).unwrap();
        doc.insert_str("hello");
        doc.save(None, false).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "hello\n");
    }

    #[test]
    fn scratch_needs_a_file_name() {
        let mut doc = Document::with_text("x");
        assert!(matches!(doc.save(None, false), Err(FileError::NoFileName)));
    }

    #[test]
    fn scratch_adopts_path_on_save() {
        let fx = Fixture::new();
        let path = fx.path("named.txt");
        let mut doc = Document::with_text("x");
        doc.save(Some(&path), false).unwrap();
        assert_eq!(doc.path(), Some(path.as_path()));
        assert!(!doc.is_modified());
    }

    #[test]
    fn saving_a_copy_keeps_path_and_modified_state() {
        let fx = Fixture::new();
        let original = fx.file("a.txt", "a\n");
        let copy = fx.path("copy.txt");
        let (mut doc, _) = Document::open(&original).unwrap();
        doc.insert_str("b");
        doc.save(Some(&copy), false).unwrap();

        assert_eq!(fs::read_to_string(&copy).unwrap(), "ba\n");
        assert_eq!(fs::read_to_string(&original).unwrap(), "a\n");
        assert_eq!(doc.path(), Some(original.as_path()));
        assert!(doc.is_modified());
    }

    #[test]
    fn refuses_to_overwrite_external_changes_unless_forced() {
        let fx = Fixture::new();
        let path = fx.file("a.txt", "mine\n");
        let (mut doc, _) = Document::open(&path).unwrap();
        touch_externally(&path, "theirs\n");

        let err = doc.save(None, false).unwrap_err();
        assert!(matches!(err, FileError::ChangedOnDisk { .. }), "{err}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "theirs\n");

        doc.save(None, true).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "mine\n");
    }

    #[test]
    fn refuses_to_clobber_existing_file_it_never_read() {
        let fx = Fixture::new();
        let existing = fx.file("taken.txt", "keep\n");
        let mut doc = Document::with_text("x");
        let err = doc.save(Some(&existing), false).unwrap_err();
        assert!(matches!(err, FileError::AlreadyExists { .. }), "{err}");
        doc.save(Some(&existing), true).unwrap();
        assert_eq!(fs::read_to_string(&existing).unwrap(), "x\n");
    }

    #[test]
    fn saving_twice_does_not_trip_change_detection() {
        let fx = Fixture::new();
        let path = fx.file("a.txt", "a\n");
        let (mut doc, _) = Document::open(&path).unwrap();
        doc.insert_str("1");
        doc.save(None, false).unwrap();
        doc.insert_str("2");
        doc.save(None, false).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "12a\n");
    }

    #[test]
    fn file_deleted_on_disk_is_recreated() {
        let fx = Fixture::new();
        let path = fx.file("a.txt", "a\n");
        let (mut doc, _) = Document::open(&path).unwrap();
        fs::remove_file(&path).unwrap();
        doc.save(None, false).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "a\n");
    }

    #[test]
    fn disk_state_notices_changes_once_acknowledged() {
        let fx = Fixture::new();
        let path = fx.file("a.txt", "one\n");
        let (mut doc, _) = Document::open(&path).unwrap();
        assert_eq!(doc.disk_state(), DiskState::Unchanged);
        touch_externally(&path, "two\n");
        assert_eq!(doc.disk_state(), DiskState::Changed);
        doc.acknowledge_disk_state();
        assert_eq!(doc.disk_state(), DiskState::Unchanged, "reported once");
        fs::remove_file(&path).unwrap();
        assert_eq!(doc.disk_state(), DiskState::Deleted, "a new state is new");
        assert_eq!(Document::with_text("x").disk_state(), DiskState::Unchanged);
    }

    #[test]
    fn a_change_keeping_the_modified_time_and_size_is_noticed() {
        let fx = Fixture::new();
        let path = fx.file("a.txt", "one\n");
        let (mut doc, _) = Document::open(&path).unwrap();
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        fs::write(&path, "two\n").unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        assert_eq!(doc.disk_state(), DiskState::Changed);
        assert!(matches!(
            doc.save(None, false),
            Err(FileError::ChangedOnDisk { .. })
        ));
    }

    #[test]
    fn a_change_with_the_same_modified_time_is_noticed_by_its_size() {
        let fx = Fixture::new();
        let path = fx.file("a.txt", "one\n");
        let (mut doc, _) = Document::open(&path).unwrap();
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        fs::write(&path, "one more\n").unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        assert_eq!(doc.disk_state(), DiskState::Changed);
    }

    #[test]
    fn reload_in_place_replaces_only_the_changed_middle() {
        let fx = Fixture::new();
        let path = fx.file("a.txt", "keep\nold line\nkeep too\n");
        let (mut doc, _) = Document::open(&path).unwrap();
        doc.set_cursor(Position::new(2, 3));
        touch_externally(&path, "keep\nnew\nkeep too\n");
        let info = doc.reload_in_place(DEFAULT_FALLBACK).unwrap().unwrap();
        assert_eq!(doc.buffer().text(), "keep\nnew\nkeep too");
        assert_eq!(doc.cursor(), Position::new(2, 3));
        assert!(!doc.is_modified());
        assert_eq!(doc.disk_state(), DiskState::Unchanged);
        assert_eq!(info.lines, 3);
        assert!(doc.undo());
        assert_eq!(doc.buffer().text(), "keep\nold line\nkeep too");
    }

    #[test]
    fn reload_in_place_of_a_deleted_file_leaves_the_text() {
        let fx = Fixture::new();
        let path = fx.file("a.txt", "text\n");
        let (mut doc, _) = Document::open(&path).unwrap();
        fs::remove_file(&path).unwrap();
        assert!(doc.reload_in_place(DEFAULT_FALLBACK).unwrap().is_none());
        assert_eq!(doc.buffer().text(), "text");
    }

    #[test]
    fn position_at_counts_rows_and_columns() {
        let text: Vec<char> = "ab\ncd".chars().collect();
        assert_eq!(position_at(&text, 0), Position::new(0, 0));
        assert_eq!(position_at(&text, 2), Position::new(0, 2));
        assert_eq!(position_at(&text, 4), Position::new(1, 1));
    }
}
