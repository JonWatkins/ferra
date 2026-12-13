mod file;
mod folds;
mod marks;
mod virtual_text;

pub use virtual_text::{DisplayLine, RangeHighlight, VirtualText};

pub use file::{DiskState, OpenInfo, SaveInfo};

use std::borrow::Cow;
use std::path::PathBuf;

use crate::core::{Buffer, Change, History, IndentUnit, Position, Revision, TextFormat};

/// Identifies a document among the editor's open buffers. Shown to users
/// starting from 1.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DocumentId(pub u64);

impl std::fmt::Display for DocumentId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0 + 1)
    }
}

/// A buffer, the cursor editing it, its undo history, and the file it
/// belongs to (if any).
///
/// All text changes go through [`insert`](Self::insert) and
/// [`delete`](Self::delete), which record them in the history. Higher-level
/// behaviour (counts, modes, Vim semantics) lives in the commands. Opening
/// and saving live in the `file` submodule.
#[derive(Debug, Default, Clone)]
pub struct Document {
    id: DocumentId,
    buffer: Buffer,
    cursor: Position,
    /// The screen column vertical moves keep (Vim's `curswant`): where the
    /// cursor was drawn when they started, taken then (`None` until a
    /// vertical move after the cursor moved sideways). `usize::MAX` after
    /// `$`: the end of every line.
    sticky_col: Option<usize>,
    history: History,
    path: Option<PathBuf>,
    format: TextFormat,
    /// The history revision that matches the file on disk.
    saved_revision: Revision,
    /// The encoding the file on disk is in; a different one in `format`
    /// (from `:fileencoding`) is an unsaved change.
    saved_encoding: crate::core::FileEncoding,
    /// The line endings the file on disk has; others in `format` (from
    /// `:line_ending`) are an unsaved change.
    saved_line_ending: crate::core::LineEnding,
    /// The language chosen for it (`:language`), over the one its name
    /// and first line give.
    language: Option<String>,
    /// The file's stamp when last read or written, to detect changes made
    /// by other programs.
    disk_stamp: Option<crate::files::FileStamp>,
    /// How many times it has been saved to its own file (language servers
    /// are told of each).
    saves: u64,
    /// The file's stamp (or `None`: deleted) when a change on disk was
    /// last reported, so it's reported once.
    disk_acknowledged: Option<Option<crate::files::FileStamp>>,
    /// Counts edits made through `insert`/`delete` (not undo/redo), so the
    /// app can tell whether a command sequence changed the text.
    edit_count: u64,
    /// Local marks (`ma`), kept in place as the text changes.
    marks: marks::Marks,
    /// Where recent changes were, oldest first (`g;`, `g,`, `'.`).
    changes: Vec<Position>,
    /// Which change `g;`/`g,` is at; `None` until they're used after an edit.
    change_index: Option<usize>,
    /// Rows being followed through edits (`:g` visits them); `None` once
    /// a row's line is deleted.
    tracked_rows: Option<Vec<Option<usize>>>,
    /// `commit` is held (see `hold_commits`).
    commits_held: bool,
    /// A language server's diagnostics, moved along as the text is edited
    /// until it sends new ones.
    diagnostics: Vec<crate::editor::diagnostics::Diagnostic>,
    /// For each diagnostic, where text was deleted from inside it in this
    /// undo step: text put in there replaces it, so is inside it too.
    diagnostic_holes: Vec<Option<Position>>,
    /// Text drawn in lines that isn't in the file (inlay hints), moved
    /// along as the text is edited.
    virtual_text: Vec<VirtualText>,
    /// Ranges plugins have highlighted, moved along as the text is edited.
    highlights: Vec<RangeHighlight>,
    /// How the file was indented when read (see [`crate::core::indent`]).
    detected_indent: Option<IndentUnit>,
    /// The indentation chosen with `:indent`, over any detected one.
    chosen_indent: Option<IndentUnit>,
    /// Closed folds (`zc`), kept in step with edits.
    folds: folds::Folds,
    /// A terminal's scrollback (terminal-normal mode): edits are refused.
    read_only: bool,
    /// Its file exists but this user may not write it (Neovim's
    /// `'readonly'`): shown as `[RO]`. Editing still works; the check in
    /// `Document::save` is what protects the file, this only says so
    /// sooner. Kept up to date when the file is read, reloaded, saved or
    /// moved, and on every disk check.
    file_read_only: bool,
    /// An edit was refused since last asked (`take_refused_edit`).
    refused_edit: bool,
    /// What a read-only view of text that isn't a file is called (a hover
    /// opened in a split: `[hover] name`); `None` for buffers and files.
    title: Option<String>,
}

impl Document {
    /// How many times it has been saved to its own file.
    pub fn saves(&self) -> u64 {
        self.saves
    }

    pub fn with_text(text: &str) -> Self {
        Self {
            buffer: Buffer::from_text(text),
            ..Self::default()
        }
    }

    /// How the file was indented when it was read, if that could be told.
    pub fn detected_indent(&self) -> Option<IndentUnit> {
        self.detected_indent
    }

    /// The indentation picked with `:indent`, if any.
    pub fn chosen_indent(&self) -> Option<IndentUnit> {
        self.chosen_indent
    }

    /// `:indent`: indents this buffer with `unit` from now on, or `None` to
    /// go back to the detected or configured style.
    pub fn choose_indent(&mut self, unit: Option<IndentUnit>) {
        self.chosen_indent = unit;
    }

    /// Looks at the text again to see how it's indented.
    pub fn detect_indent(&mut self) {
        self.detected_indent = crate::core::indent::detect(&self.buffer);
    }

    /// Display name for the UI: the path as given, a view's title, or
    /// `[scratch]` (`[terminal]` for a terminal's scrollback).
    pub fn name(&self) -> Cow<'_, str> {
        match &self.path {
            Some(path) => path.to_string_lossy(),
            None if self.title.is_some() => {
                Cow::Borrowed(self.title.as_deref().unwrap_or_default())
            }
            None if self.read_only => Cow::Borrowed("[terminal]"),
            None => Cow::Borrowed("[scratch]"),
        }
    }

    /// A terminal's scrollback, for terminal-normal mode: its text can't
    /// be changed.
    pub fn scrollback(text: &str) -> Self {
        Self {
            read_only: true,
            ..Self::with_text(text)
        }
    }

    /// Text to read, not edit, that isn't a file (a hover opened in a
    /// split), called `title` and highlighted as `language`.
    pub fn view(text: &str, title: &str, language: Option<&str>) -> Self {
        Self {
            read_only: true,
            title: Some(title.to_string()),
            language: language.map(str::to_string),
            ..Self::with_text(text)
        }
    }

    /// A view's text and title replaced (another hover opened in its
    /// split), the cursor back at the start.
    pub fn set_view_text(&mut self, text: &str, title: &str) {
        debug_assert!(self.is_view());
        self.buffer = Buffer::from_text(text);
        self.cursor = Position::default();
        self.title = Some(title.to_string());
    }

    /// Whether it's a [`Document::view`].
    pub fn is_view(&self) -> bool {
        self.title.is_some()
    }

    /// Whether its text can't be changed (a terminal's scrollback, a view).
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Whether its file is one this user may not write (permissions or a
    /// read-only mount), as last looked: `[RO]`. Unlike
    /// [`Document::is_read_only`], the text can still be edited.
    pub fn file_is_read_only(&self) -> bool {
        self.file_read_only
    }

    /// Whether an edit was refused (the text being read-only) since last
    /// asked.
    pub fn take_refused_edit(&mut self) -> bool {
        std::mem::take(&mut self.refused_edit)
    }

    /// Whether there are changes not yet saved. Undoing back to the saved
    /// state counts as unmodified again.
    pub fn is_modified(&self) -> bool {
        self.history.has_pending()
            || self.history.revision() != self.saved_revision
            || self.format.encoding != self.saved_encoding
            || self.format.line_ending != self.saved_line_ending
    }

    pub fn id(&self) -> DocumentId {
        self.id
    }

    /// Gives the document its identity among the editor's buffers.
    pub(in crate::editor) fn set_id(&mut self, id: DocumentId) {
        self.id = id;
    }

    /// An unnamed, unmodified, empty document: nothing would be lost by
    /// replacing it.
    pub fn is_pristine_scratch(&self) -> bool {
        self.path.is_none()
            && !self.is_modified()
            && self.buffer.line_count() == 1
            && self.buffer.line_len(0) == 0
    }

    pub fn buffer(&self) -> &Buffer {
        &self.buffer
    }

    pub fn cursor(&self) -> Position {
        self.cursor
    }

    /// Remembers where a change happened. Changes on the same line as the
    /// last one (typing a word, say) update it rather than adding another.
    fn record_change(&mut self, at: Position) {
        match self.changes.last_mut() {
            Some(last) if last.row == at.row => *last = at,
            _ => {
                self.changes.push(at);
                if self.changes.len() > 100 {
                    self.changes.remove(0);
                }
            }
        }
        self.change_index = None;
    }

    /// Where the last change was (`'.`).
    pub fn last_change(&self) -> Option<Position> {
        self.changes.last().map(|&p| self.clamp(p))
    }

    /// Where the last `n` changes were, newest first, one per line.
    pub fn recent_changes(&self, n: usize) -> Vec<Position> {
        let mut found: Vec<Position> = Vec::new();
        for &at in self.changes.iter().rev() {
            let at = self.clamp(at);
            if !found.iter().any(|p| p.row == at.row) {
                found.push(at);
            }
            if found.len() == n {
                break;
            }
        }
        found
    }

    /// `g;` (`older`) / `g,`: the next change position in that direction,
    /// clamped into the buffer. `None` at either end of the list.
    pub fn step_change(&mut self, older: bool, count: usize) -> Option<Position> {
        let last = self.changes.len().checked_sub(1)?;
        let index = match (self.change_index, older) {
            // The first `g;` goes to the newest change itself.
            (None, true) => last.checked_sub(count.max(1) - 1)?,
            (None, false) => return None,
            (Some(i), true) => i.checked_sub(count.max(1))?,
            (Some(i), false) => i.checked_add(count.max(1)).filter(|&i| i <= last)?,
        };
        self.change_index = Some(index);
        Some(self.clamp(self.changes[index]))
    }

    fn clamp(&self, position: Position) -> Position {
        let row = position.row.min(self.buffer.line_count() - 1);
        Position::new(row, position.col.min(self.buffer.line_len(row)))
    }

    /// Sets mark `name` at the cursor.
    pub fn set_mark(&mut self, name: char) {
        self.marks.set(name, self.cursor);
    }

    /// Where mark `name` is, clamped into the buffer.
    pub fn mark(&self, name: char) -> Option<Position> {
        Some(self.clamp(self.marks.get(name)?))
    }

    /// Before an edit: if it starts a new undo step, the marks keep where
    /// they are now, for undo to put them back.
    fn begin_step_if_new(&mut self) {
        if !self.history.has_pending() {
            self.marks
                .begin_step(self.history.next_revision(), self.history.revision());
        }
    }

    /// Increases with every edit; undo and redo don't count as edits.
    pub fn edit_count(&self) -> u64 {
        self.edit_count
    }

    // --- Cursor -----------------------------------------------------------

    /// Moves the cursor, clamping it into the buffer. Allows the end-of-line slot.
    pub fn set_cursor(&mut self, pos: Position) {
        let row = pos.row.min(self.buffer.line_count() - 1);
        let col = pos.col.min(self.buffer.line_len(row));
        self.cursor = Position::new(row, col);
        self.sticky_col = None;
    }

    /// Moves the cursor `delta` lines, keeping its column on screen as
    /// Vim does: lines with tabs, wide chars or inlay hints in front of it
    /// don't move it sideways. On each line it goes to the char covering
    /// that column (the char after it, in a hint), or the line's end.
    ///
    /// The column is where the cursor is drawn as the moves start: on its
    /// char, after any hint in front of it, or with `caret` (insert mode)
    /// before the hint, where typing goes. Moving sideways forgets it.
    pub fn move_vertical(&mut self, delta: isize, tab_width: usize, caret: bool) {
        let max_row = self.buffer.line_count() - 1;
        let row = self.cursor.row.saturating_add_signed(delta).min(max_row);
        let target = match self.sticky_col {
            Some(target) => target,
            None => {
                let cells = self.line_cells(self.cursor.row, tab_width);
                let drawn_at = if caret {
                    cells.gap(self.cursor.col)
                } else {
                    cells.start(self.cursor.col)
                };
                *self.sticky_col.insert(drawn_at)
            }
        };
        let col = if target == usize::MAX {
            self.buffer.line_len(row)
        } else {
            self.line_cells(row, tab_width).char_at(target)
        };
        self.cursor = Position::new(row, col);
    }

    /// After `$`: vertical moves go to the end of each line until the
    /// cursor moves sideways.
    pub fn stick_to_line_end(&mut self) {
        self.sticky_col = Some(usize::MAX);
    }

    /// Keeps the cursor on a character, as required in normal mode.
    pub fn clamp_to_last_char(&mut self) {
        let max = self.buffer.line_len(self.cursor.row).saturating_sub(1);
        self.cursor.col = self.cursor.col.min(max);
    }

    // --- Recorded edits ---------------------------------------------------

    /// Inserts `text` at `at`, returning the position just after it.
    /// Doesn't move the cursor.
    pub fn insert(&mut self, at: Position, text: &str) -> Position {
        if text.is_empty() {
            return at;
        }
        if self.read_only {
            self.refused_edit = true;
            return at;
        }
        self.begin_step_if_new();
        let end = self.buffer.insert_text(at, text);
        self.marks.after_insert(at, end);
        self.track_insert(at, end);
        self.diagnostics_after_insert(at, end);
        self.record_change(at);
        self.edit_count += 1;
        self.history.record(Change::Insert {
            at,
            text: text.to_string(),
        });
        end
    }

    /// Deletes from `start` (inclusive) to `end` (exclusive), returning the
    /// removed text. Doesn't move the cursor.
    pub fn delete(&mut self, start: Position, end: Position) -> String {
        if start == end {
            return String::new();
        }
        if self.read_only {
            self.refused_edit = true;
            return String::new();
        }
        self.begin_step_if_new();
        let text = self.buffer.delete_range(start, end);
        self.marks.after_delete(start, end);
        self.track_delete(start, end);
        self.diagnostics_after_delete(start, end);
        self.record_change(start);
        self.edit_count += 1;
        self.history.record(Change::Delete {
            at: start,
            text: text.clone(),
        });
        text
    }

    /// Deletes whole lines `first..=last` (including their line breaks) and
    /// returns their text. Deleting every line leaves one empty line.
    pub fn delete_lines(&mut self, first: usize, last: usize) -> String {
        let text = self.buffer.lines_text(first, last);
        let (start, end) = if last + 1 < self.buffer.line_count() {
            (Position::new(first, 0), Position::new(last + 1, 0))
        } else if first > 0 {
            (self.buffer.line_end(first - 1), self.buffer.line_end(last))
        } else {
            (Position::new(0, 0), self.buffer.line_end(last))
        };
        self.delete(start, end);
        text
    }

    // --- Insert-mode conveniences (operate at the cursor) -----------------

    pub fn insert_char(&mut self, c: char) {
        self.insert_str(c.encode_utf8(&mut [0; 4]));
    }

    /// Inserts `s` at the cursor and moves the cursor past it.
    pub fn insert_str(&mut self, s: &str) {
        let end = self.insert(self.cursor, s);
        self.set_cursor(end);
    }

    /// Deletes the char before the cursor, joining lines at the line start.
    pub fn delete_backward(&mut self) {
        let Position { row, col } = self.cursor;
        let start = if col > 0 {
            Position::new(row, col - 1)
        } else if row > 0 {
            self.buffer.line_end(row - 1)
        } else {
            return;
        };
        self.delete(start, self.cursor);
        self.set_cursor(start);
    }

    /// Deletes the char under the cursor, joining lines at the line end.
    pub fn delete_forward(&mut self) {
        let Position { row, col } = self.cursor;
        let end = if col < self.buffer.line_len(row) {
            Position::new(row, col + 1)
        } else if row + 1 < self.buffer.line_count() {
            Position::new(row + 1, 0)
        } else {
            return;
        };
        self.delete(self.cursor, end);
    }

    /// Inserts an empty line below (or above) the cursor and moves onto it.
    pub fn open_line(&mut self, below: bool) {
        let row = self.cursor.row;
        if below {
            let end = self.insert(self.buffer.line_end(row), "\n");
            self.set_cursor(end);
        } else {
            self.insert(Position::new(row, 0), "\n");
            self.set_cursor(Position::new(row, 0));
        }
    }

    // --- Diagnostics -------------------------------------------------------

    /// A language server's diagnostics for the text, in order.
    pub fn diagnostics(&self) -> &[crate::editor::diagnostics::Diagnostic] {
        &self.diagnostics
    }

    /// Replaces the diagnostics (sorted here).
    pub fn set_diagnostics(
        &mut self,
        mut diagnostics: Vec<crate::editor::diagnostics::Diagnostic>,
    ) {
        diagnostics.sort_by_key(|d| (d.start, d.severity));
        self.diagnostic_holes = vec![None; diagnostics.len()];
        self.diagnostics = diagnostics;
    }

    /// Text went in at `at`, ending at `end`: what's after it moves along.
    /// A diagnostic's start moves with text put in right at it (it's still
    /// on the same word), its end doesn't (typing after a word doesn't
    /// stretch its underline), unless the text goes where some of the
    /// diagnostic's was deleted this undo step: then it's a replacement
    /// (`ciw`, a rename, a paste over a selection) and is inside it.
    fn diagnostics_after_insert(&mut self, at: Position, end: Position) {
        self.virtual_text_after_insert(at, end);
        let shift = |p: Position| {
            if p.row == at.row {
                Position::new(end.row, end.col + (p.col - at.col))
            } else {
                Position::new(p.row + (end.row - at.row), p.col)
            }
        };
        self.diagnostic_holes.resize(self.diagnostics.len(), None);
        for (d, hole) in self.diagnostics.iter_mut().zip(&mut self.diagnostic_holes) {
            let replacing = *hole == Some(at);
            if d.start > at || (d.start == at && !replacing) {
                d.start = shift(d.start);
            }
            if d.end > at || (d.end == at && replacing) {
                d.end = shift(d.end);
            }
            d.end = d.end.max(d.start);
            // Typing on in the replacement stays in it.
            *hole = hole.map(|h| if h >= at { shift(h) } else { h });
        }
    }

    /// `start..end` was deleted: what's after it moves back, and what was
    /// in it goes to `start`.
    fn diagnostics_after_delete(&mut self, start: Position, end: Position) {
        self.virtual_text_after_delete(start, end);
        let shift = |p: Position| {
            if p <= start {
                p
            } else if p < end {
                start
            } else if p.row == end.row {
                Position::new(start.row, start.col + (p.col - end.col))
            } else {
                Position::new(p.row - (end.row - start.row), p.col)
            }
        };
        self.diagnostic_holes.resize(self.diagnostics.len(), None);
        for (d, hole) in self.diagnostics.iter_mut().zip(&mut self.diagnostic_holes) {
            // Some of its own text went, not just text beside it.
            let inside = d.start < end && d.end > start;
            d.start = shift(d.start);
            d.end = shift(d.end);
            *hole = if inside { Some(start) } else { hole.map(shift) };
        }
    }

    /// Follows changes made other than by `insert` and `delete` (undo).
    fn diagnostics_after_changes(&mut self, changes: &[Change]) {
        for change in changes {
            match change {
                Change::Insert { at, text } => {
                    self.diagnostics_after_insert(*at, crate::core::end_of(*at, text));
                }
                Change::Delete { at, text } => {
                    self.diagnostics_after_delete(*at, crate::core::end_of(*at, text));
                }
            }
        }
    }

    // --- Tracked rows -----------------------------------------------------

    /// Starts following `rows` through edits: they shift as lines are
    /// added or removed above them, and are forgotten when their line is
    /// deleted. Used by `:g`, which runs a command on each matching line.
    pub fn track_rows(&mut self, rows: Vec<usize>) {
        self.tracked_rows = Some(rows.into_iter().map(Some).collect());
    }

    /// Where tracked row `index` is now, or `None` if its line was deleted.
    pub fn tracked_row(&self, index: usize) -> Option<usize> {
        self.tracked_rows.as_ref()?.get(index).copied().flatten()
    }

    pub fn is_tracking_rows(&self) -> bool {
        self.tracked_rows.is_some()
    }

    pub fn stop_tracking_rows(&mut self) {
        self.tracked_rows = None;
    }

    fn track_insert(&mut self, at: Position, end: Position) {
        let added = end.row - at.row;
        if added == 0 {
            return;
        }
        for row in self.tracked_rows.iter_mut().flatten().flatten() {
            if *row > at.row {
                *row += added;
            }
        }
    }

    fn track_delete(&mut self, start: Position, end: Position) {
        let removed = end.row - start.row;
        if removed == 0 {
            return;
        }
        // Deleting from a line start to a line start removes whole lines;
        // otherwise the end row's remainder joins the start row, so it's the
        // later rows that go.
        let gone = if start.col == 0 && end.col == 0 {
            start.row..end.row
        } else {
            start.row + 1..end.row + 1
        };
        for slot in self.tracked_rows.iter_mut().flatten() {
            match *slot {
                Some(row) if gone.contains(&row) => *slot = None,
                Some(row) if row > start.row => *slot = Some(row - removed),
                _ => {}
            }
        }
    }

    // --- History ----------------------------------------------------------

    /// Ends the current undo step.
    pub fn commit(&mut self) {
        if !self.commits_held {
            self.history.commit();
            // Text put in later isn't replacing what this step deleted.
            self.diagnostic_holes.fill(None);
        }
    }

    /// While held, `commit` waits: an edit made at several cursors is one
    /// undo step.
    pub fn hold_commits(&mut self, hold: bool) {
        self.commits_held = hold;
    }

    /// Undoes one step. Returns `false` if there was nothing to undo.
    pub fn undo(&mut self) -> bool {
        self.history.commit();
        let step = self.history.revision();
        let mut made = Vec::new();
        let undone = self.history.undo_noting(&mut self.buffer, &mut made);
        if undone.is_some() {
            self.marks.undone_or_redone(step, &made);
        }
        self.diagnostics_after_changes(&made);
        self.diagnostic_holes.fill(None);
        if let Some(pos) = undone {
            self.set_cursor(pos);
        }
        undone.is_some()
    }

    /// Redoes one step. Returns `false` if there was nothing to redo.
    pub fn redo(&mut self) -> bool {
        let mut made = Vec::new();
        let redone = self.history.redo_noting(&mut self.buffer, &mut made);
        if redone.is_some() {
            self.marks.undone_or_redone(self.history.revision(), &made);
        }
        self.diagnostics_after_changes(&made);
        self.diagnostic_holes.fill(None);
        if let Some(pos) = redone {
            self.set_cursor(pos);
        }
        redone.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos(row: usize, col: usize) -> Position {
        Position::new(row, col)
    }

    fn diagnostic(
        start: (usize, usize),
        end: (usize, usize),
    ) -> crate::editor::diagnostics::Diagnostic {
        crate::editor::diagnostics::Diagnostic {
            start: pos(start.0, start.1),
            end: pos(end.0, end.1),
            severity: crate::editor::diagnostics::Severity::Error,
            message: "x".into(),
            source: None,
        }
    }

    fn spans(doc: &Document) -> Vec<((usize, usize), (usize, usize))> {
        doc.diagnostics()
            .iter()
            .map(|d| ((d.start.row, d.start.col), (d.end.row, d.end.col)))
            .collect()
    }

    #[test]
    fn diagnostics_follow_their_text_through_edits() {
        // `bad` on the second line.
        let mut doc = Document::with_text("one\nlet bad = 1;\nthree");
        doc.set_diagnostics(vec![diagnostic((1, 4), (1, 7))]);
        doc.insert(pos(1, 0), "    ");
        assert_eq!(spans(&doc), [((1, 8), (1, 11))], "along the line");
        doc.insert(pos(0, 0), "zero\n");
        assert_eq!(spans(&doc), [((2, 8), (2, 11))], "down a line");
        doc.insert(pos(2, 11), "ly");
        assert_eq!(
            spans(&doc),
            [((2, 8), (2, 11))],
            "typing after it doesn't stretch it"
        );
        doc.insert(pos(2, 8), "very");
        assert_eq!(
            spans(&doc),
            [((2, 12), (2, 15))],
            "typing right before it moves it"
        );
        doc.delete(pos(0, 0), pos(2, 4));
        assert_eq!(spans(&doc), [((0, 8), (0, 11))], "lines above deleted");
        doc.delete(pos(0, 9), pos(0, 15));
        assert_eq!(
            spans(&doc),
            [((0, 8), (0, 9))],
            "partly deleted: what's left"
        );
        doc.delete(pos(0, 0), pos(0, 12));
        assert_eq!(spans(&doc), [((0, 0), (0, 0))], "all deleted: where it was");
    }

    #[test]
    fn text_that_replaces_a_diagnostics_text_is_inside_it() {
        // `bad` on the second line, as `ciw` changes it.
        let mut doc = Document::with_text("one\nlet bad = 1;");
        doc.set_diagnostics(vec![diagnostic((1, 4), (1, 7))]);
        doc.delete(pos(1, 4), pos(1, 7));
        for (i, c) in "good".chars().enumerate() {
            doc.insert(pos(1, 4 + i), &c.to_string());
        }
        assert_eq!(spans(&doc), [((1, 4), (1, 8))], "typed in a char at a time");
        doc.commit();
        doc.insert(pos(1, 8), "s");
        assert_eq!(
            spans(&doc),
            [((1, 4), (1, 8))],
            "a later step doesn't stretch it"
        );

        // Its start replaced (a rename of `bad` in `bad_name`), then its end.
        let mut doc = Document::with_text("let bad_name = 1;");
        doc.set_diagnostics(vec![diagnostic((0, 4), (0, 12))]);
        doc.delete(pos(0, 4), pos(0, 7));
        doc.insert(pos(0, 4), "good");
        assert_eq!(spans(&doc), [((0, 4), (0, 13))], "start replaced");
        doc.commit();
        doc.delete(pos(0, 9), pos(0, 13));
        doc.insert(pos(0, 9), "id");
        assert_eq!(spans(&doc), [((0, 4), (0, 11))], "end replaced");

        // Text beside it deleted and put back isn't its own.
        let mut doc = Document::with_text("a bad b");
        doc.set_diagnostics(vec![diagnostic((0, 2), (0, 5))]);
        doc.delete(pos(0, 5), pos(0, 6));
        doc.insert(pos(0, 5), "-");
        doc.delete(pos(0, 1), pos(0, 2));
        doc.insert(pos(0, 1), "-");
        assert_eq!(spans(&doc), [((0, 2), (0, 5))]);

        // Undo puts the text back where it was.
        let mut doc = Document::with_text("let bad = 1;");
        doc.set_diagnostics(vec![diagnostic((0, 4), (0, 7))]);
        doc.delete(pos(0, 4), pos(0, 7));
        doc.insert(pos(0, 4), "good");
        doc.commit();
        doc.undo();
        assert_eq!(spans(&doc), [((0, 4), (0, 7))], "undone");
    }

    #[test]
    fn diagnostics_follow_undo_and_redo() {
        let mut doc = Document::with_text("a\nbad");
        doc.set_diagnostics(vec![diagnostic((1, 0), (1, 3))]);
        doc.insert(pos(0, 0), "x\ny\n");
        doc.commit();
        assert_eq!(spans(&doc), [((3, 0), (3, 3))]);
        doc.undo();
        assert_eq!(spans(&doc), [((1, 0), (1, 3))]);
        doc.redo();
        assert_eq!(spans(&doc), [((3, 0), (3, 3))]);
    }

    #[test]
    fn set_cursor_clamps_into_buffer() {
        let mut doc = Document::with_text("ab\nc");
        doc.set_cursor(pos(9, 9));
        assert_eq!(doc.cursor(), pos(1, 1));
    }

    #[test]
    fn vertical_movement_remembers_column() {
        let mut doc = Document::with_text("long line\nab\nlong line");
        doc.set_cursor(pos(0, 6));
        doc.move_vertical(1, 4, false);
        assert_eq!(doc.cursor(), pos(1, 2));
        doc.move_vertical(1, 4, false);
        assert_eq!(doc.cursor(), pos(2, 6));
    }

    #[test]
    fn vertical_movement_clamps_rows() {
        let mut doc = Document::with_text("a\nb");
        doc.move_vertical(-5, 4, false);
        assert_eq!(doc.cursor().row, 0);
        doc.move_vertical(5, 4, false);
        assert_eq!(doc.cursor().row, 1);
    }

    // What Vim 9.0.1894 and Neovim 0.11 do, checked in each (#107).

    #[test]
    fn vertical_movement_keeps_the_screen_column_over_tabs_and_wide_chars() {
        let mut doc = Document::with_text("\tx\nabcdx\n日本x");
        doc.set_cursor(pos(0, 1));
        doc.move_vertical(1, 4, false);
        assert_eq!(doc.cursor(), pos(1, 4), "the x under the x");
        doc.move_vertical(1, 4, false);
        assert_eq!(doc.cursor(), pos(2, 2), "and the x after two wide chars");
        doc.set_cursor(pos(1, 3));
        doc.move_vertical(1, 4, false);
        assert_eq!(doc.cursor(), pos(2, 1), "a wide char partly under it");
        doc.move_vertical(-2, 4, false);
        assert_eq!(doc.cursor(), pos(0, 0), "a tab partly under it");
        doc.move_vertical(1, 4, false);
        assert_eq!(doc.cursor(), pos(1, 3), "the column's kept, not the tab's");
    }

    fn hint(doc: &mut Document, at: Position, text: &str) {
        doc.set_virtual_text(
            "test",
            vec![VirtualText {
                source: "test".into(),
                at,
                text: text.into(),
                style: String::new(),
                end_of_line: false,
            }],
        );
    }

    #[test]
    fn vertical_movement_keeps_the_screen_column_over_inlay_hints() {
        // The second line is drawn `f(x: 1, 2)`.
        let mut doc = Document::with_text("abcdefgh\nf(1, 2)");
        hint(&mut doc, pos(1, 2), "x: ");
        doc.set_cursor(pos(0, 6));
        doc.move_vertical(1, 4, false);
        assert_eq!(doc.cursor(), pos(1, 3), "the `,` drawn under it");
        doc.set_cursor(pos(0, 3));
        doc.move_vertical(1, 4, false);
        assert_eq!(doc.cursor(), pos(1, 2), "in the hint: the char after it");
        doc.move_vertical(-1, 4, false);
        assert_eq!(doc.cursor(), pos(0, 3), "and back where it was");
        // From the `1`: where it's drawn, after the hint.
        doc.set_cursor(pos(1, 2));
        doc.move_vertical(-1, 4, false);
        assert_eq!(doc.cursor(), pos(0, 5));
        // A caret (insert mode) is drawn before the hint.
        doc.set_cursor(pos(1, 2));
        doc.move_vertical(-1, 4, true);
        assert_eq!(doc.cursor(), pos(0, 2));
    }

    #[test]
    fn after_line_end_vertical_movement_goes_to_each_end() {
        let mut doc = Document::with_text("abcdefgh\nab\nabcdefgh");
        doc.set_cursor(pos(0, 8));
        doc.stick_to_line_end();
        doc.move_vertical(1, 4, false);
        assert_eq!(doc.cursor(), pos(1, 2));
        doc.move_vertical(1, 4, false);
        assert_eq!(doc.cursor(), pos(2, 8));
        doc.set_cursor(pos(2, 1));
        doc.move_vertical(-1, 4, false);
        assert_eq!(doc.cursor(), pos(1, 1), "moving sideways forgets it");
    }

    #[test]
    fn clamp_to_last_char_moves_off_line_end() {
        let mut doc = Document::with_text("abc");
        doc.set_cursor(pos(0, 3));
        doc.clamp_to_last_char();
        assert_eq!(doc.cursor().col, 2);
    }

    #[test]
    fn insert_str_advances_cursor_by_chars_and_lines() {
        let mut doc = Document::default();
        doc.insert_str("éé");
        assert_eq!(doc.cursor(), pos(0, 2));
        doc.insert_str("\nx");
        assert_eq!(doc.cursor(), pos(1, 1));
    }

    #[test]
    fn delete_backward_joins_lines() {
        let mut doc = Document::with_text("ab\ncd");
        doc.set_cursor(pos(1, 0));
        doc.delete_backward();
        assert_eq!(doc.buffer().text(), "abcd");
        assert_eq!(doc.cursor(), pos(0, 2));
    }

    #[test]
    fn delete_backward_at_start_is_noop() {
        let mut doc = Document::with_text("ab");
        doc.delete_backward();
        assert_eq!(doc.buffer().text(), "ab");
    }

    #[test]
    fn delete_forward_joins_lines_at_end() {
        let mut doc = Document::with_text("ab\ncd");
        doc.set_cursor(pos(0, 2));
        doc.delete_forward();
        assert_eq!(doc.buffer().text(), "abcd");
    }

    #[test]
    fn delete_lines_in_middle_at_end_and_all() {
        let mut doc = Document::with_text("a\nb\nc\nd");
        assert_eq!(doc.delete_lines(1, 2), "b\nc");
        assert_eq!(doc.buffer().text(), "a\nd");
        assert_eq!(doc.delete_lines(1, 1), "d");
        assert_eq!(doc.buffer().text(), "a");
        assert_eq!(doc.delete_lines(0, 0), "a");
        assert_eq!(doc.buffer().text(), "");
    }

    #[test]
    fn open_line_above_and_below() {
        let mut doc = Document::with_text("x");
        doc.open_line(true);
        assert_eq!(doc.cursor(), pos(1, 0));
        doc.open_line(false);
        assert_eq!(doc.buffer().text(), "x\n\n");
        assert_eq!(doc.cursor(), pos(1, 0));
    }

    #[test]
    fn edits_are_undoable_as_one_step_until_commit() {
        let mut doc = Document::with_text("abc");
        doc.set_cursor(pos(0, 3));
        doc.insert_str("de");
        doc.insert_str("\nf");
        doc.commit();
        doc.delete_lines(0, 0);
        doc.commit();

        assert!(doc.undo());
        assert_eq!(doc.buffer().text(), "abcde\nf");
        assert!(doc.undo());
        assert_eq!(doc.buffer().text(), "abc");
        assert_eq!(doc.cursor(), pos(0, 3));
        assert!(!doc.undo());

        assert!(doc.redo());
        assert_eq!(doc.buffer().text(), "abcde\nf");
    }

    #[test]
    fn modified_until_undone_back_to_saved_state() {
        let mut doc = Document::with_text("abc");
        assert!(!doc.is_modified());
        doc.insert_str("x");
        assert!(doc.is_modified(), "pending changes count");
        doc.commit();
        assert!(doc.is_modified());
        doc.undo();
        assert!(!doc.is_modified());
        doc.redo();
        assert!(doc.is_modified());
    }

    #[test]
    fn scratch_document_name() {
        assert_eq!(Document::default().name(), "[scratch]");
    }

    #[test]
    fn marks_follow_edits() {
        let mut doc = Document::with_text("a\nb\nc");
        doc.set_cursor(Position::new(2, 0));
        doc.set_mark('m');
        doc.set_cursor(Position::new(0, 0));
        doc.insert_str("new\n");
        assert_eq!(doc.mark('m'), Some(Position::new(3, 0)));
        doc.delete_lines(0, 1);
        assert_eq!(doc.mark('m'), Some(Position::new(1, 0)));
        assert_eq!(doc.mark('x'), None);
    }

    #[test]
    fn marks_follow_undo_and_redo() {
        let mut doc = Document::with_text("a\nbee\nc\nd");
        doc.set_cursor(pos(1, 2));
        doc.set_mark('b');
        doc.set_cursor(pos(3, 0));
        doc.set_mark('d');
        doc.delete_lines(1, 1);
        doc.commit();
        assert_eq!(
            (doc.mark('b'), doc.mark('d')),
            (Some(pos(1, 0)), Some(pos(2, 0)))
        );

        doc.undo();
        assert_eq!(doc.mark('b'), Some(pos(1, 2)), "back on its line");
        assert_eq!(doc.mark('d'), Some(pos(3, 0)), "moved down again");

        doc.set_cursor(pos(0, 0));
        doc.insert_str("x\n");
        doc.commit();
        doc.undo();
        assert_eq!(doc.mark('d'), Some(pos(3, 0)), "an undone insert");

        doc.redo();
        assert_eq!(doc.mark('d'), Some(pos(4, 0)), "redone");
    }

    #[test]
    fn change_list_records_and_steps() {
        let mut doc = Document::with_text("a\nb\nc\nd");
        assert_eq!(doc.step_change(true, 1), None, "no changes yet");
        for row in [0, 2, 3] {
            doc.set_cursor(Position::new(row, 0));
            doc.insert_str("x");
        }
        doc.insert_str("y");
        assert_eq!(
            doc.last_change(),
            Some(Position::new(3, 1)),
            "same line: updated"
        );
        assert_eq!(doc.step_change(true, 1), Some(Position::new(3, 1)));
        assert_eq!(doc.step_change(true, 1), Some(Position::new(2, 0)));
        assert_eq!(doc.step_change(true, 5), None, "past the oldest");
        assert_eq!(doc.step_change(false, 1), Some(Position::new(3, 1)));
        assert_eq!(doc.step_change(false, 1), None, "past the newest");
    }

    #[test]
    fn edit_count_ignores_undo_and_empty_edits() {
        let mut doc = Document::with_text("abc");
        doc.insert(Position::new(0, 0), "");
        assert_eq!(doc.edit_count(), 0);
        doc.insert_str("x");
        doc.delete_backward();
        assert_eq!(doc.edit_count(), 2);
        doc.undo();
        doc.redo();
        assert_eq!(doc.edit_count(), 2);
    }

    #[test]
    fn empty_edits_are_not_recorded() {
        let mut doc = Document::with_text("abc");
        doc.insert(pos(0, 0), "");
        doc.delete(pos(0, 1), pos(0, 1));
        assert!(!doc.undo());
    }

    #[test]
    fn tracked_rows_follow_edits_and_forget_deleted_lines() {
        let mut doc = Document::with_text("0\n1\n2\n3\n4");
        doc.track_rows(vec![1, 2, 4]);
        doc.delete_lines(2, 2);
        assert_eq!(
            (doc.tracked_row(0), doc.tracked_row(1), doc.tracked_row(2)),
            (Some(1), None, Some(3))
        );
        doc.insert(Position::new(0, 1), "\nnew");
        assert_eq!((doc.tracked_row(0), doc.tracked_row(2)), (Some(2), Some(4)));
        // Deleting the last line deletes from the previous line's end.
        doc.delete_lines(4, 4);
        assert_eq!(doc.tracked_row(2), None);
        // Joining lines: the joined line goes.
        doc.track_rows(vec![0, 1]);
        doc.delete(Position::new(0, 1), Position::new(1, 0));
        assert_eq!((doc.tracked_row(0), doc.tracked_row(1)), (Some(0), None));
        doc.stop_tracking_rows();
        assert!(!doc.is_tracking_rows());
    }
}
