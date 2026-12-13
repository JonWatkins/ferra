//! Snippet sessions: moving between a snippet's tab stops after a language
//! server's snippet completion is taken (`printf(${1:fmt}, ${2:args})$0`).
//!
//! Taking the item puts its text in (placeholders' text kept) and starts a
//! session at its first stop. `Tab` goes on to the next stop and `Shift+Tab`
//! back to the one before (`insert_tab` and `indent_or_tab`, `outdent_lines`
//! and `insert_shift_tab` ask `snippet_jump` first; `snippet_next` and
//! `snippet_prev` are the same on their own). Reaching `$0` (the parser adds
//! one at the end when a snippet has none) ends the session there.
//!
//! On a stop with a placeholder, VS Code's keys select it, so typing
//! replaces it as any selection. Vim's keys rest in insert mode at its
//! start with the placeholder drawn as selected, as Neovim's select mode:
//! the first character typed, `<BS>` or `<Del>` replaces it, as long as
//! nothing's changed and the cursor hasn't moved since the stop was entered
//! (`fresh_placeholder`). Every stop's text is drawn with
//! `ui.snippet.placeholder` (under the selection).
//!
//! **Tracking.** Stops are byte ranges, valid as of the buffer's edit
//! `seq`, moved along with each edit in the buffer's log since
//! (`Buffer::edits_since`) whenever they're read. The stop being edited
//! grows with text typed at either of its ends, as do its mirrors; other
//! stops don't (text typed at a neighbour's edge isn't theirs). A stop
//! mirrored elsewhere (`${1:x} = $1`) has its other places made the same
//! as the one with the cursor after each command (`snippet_sync`), in the
//! same undo step.
//!
//! **Ending.** A session ends when the cursor leaves the snippet, the
//! buffer changes (another one shown, or a new text), its edits are no
//! longer logged, `Esc` (with VS Code's keys) or leaving insert mode (with
//! Vim's), a new snippet, or on reaching its end.
//!
//! **Repeating.** With Vim's keys, `.` puts in the snippet as it was when
//! the session ended: after each key in it, the snippet's text from the
//! completion's start becomes the last completion step (`Completed` with
//! `continues`), which the recorder puts in place of the step that took the
//! item and the keys typed since.

use super::completion::Completed;
use super::selection::{Selection, SelectionKind};
use super::{DocumentId, Editor, Mode};
use crate::core::{Buffer, Position, TextEdit};

/// A snippet being filled in.
#[derive(Debug, Clone)]
pub struct SnippetSession {
    document: DocumentId,
    buffer: u64,
    /// The buffer's edit seq the byte offsets are as of.
    seq: u64,
    /// Each stop's ranges (bytes), in the order they're visited; the last
    /// is `$0` (the snippet's end).
    stops: Vec<Vec<(usize, usize)>>,
    /// The whole snippet, from the completion's start.
    whole: (usize, usize),
    current: usize,
    /// With Vim's keys: the edit seq when the current stop was entered
    /// (its placeholder is replaced by typing until anything changes).
    entered: u64,
    /// What the completion took out before its start, for `.`.
    removed: usize,
}

/// Moves byte offset `at` along with `edit`. `grows`: text put in right at
/// `at` goes before it (an end that grows, a start pushed along); else
/// after it.
fn moved(at: usize, edit: &TextEdit, grows: bool) -> usize {
    if at < edit.start_byte || (at == edit.start_byte && !grows) {
        at
    } else if at >= edit.old_end_byte {
        at + edit.new_end_byte - edit.old_end_byte
    } else {
        edit.start_byte.min(edit.new_end_byte)
    }
}

impl SnippetSession {
    /// The ranges and the whole moved along with the buffer's edits since
    /// `seq` (`None`: it's not the same buffer, or they're not all logged).
    fn mapped(&self, buffer: &Buffer) -> Option<Self> {
        if buffer.id() != self.buffer {
            return None;
        }
        let edits = buffer.edits_since(self.seq)?;
        let mut next = self.clone();
        for edit in edits {
            for (i, stop) in next.stops.iter_mut().enumerate() {
                let active = i == self.current;
                for (start, end) in stop.iter_mut() {
                    *start = moved(*start, edit, !active);
                    *end = moved(*end, edit, active).max(*start);
                }
            }
            next.whole = (
                moved(next.whole.0, edit, false),
                moved(next.whole.1, edit, true),
            );
        }
        next.seq = buffer.edit_seq();
        Some(next)
    }
}

/// `(start, end)` bytes as positions.
fn positions(buffer: &Buffer, (start, end): (usize, usize)) -> (Position, Position) {
    (buffer.position_at_byte(start), buffer.position_at_byte(end))
}

impl Editor {
    /// The session, moved up to date with the buffer shown, if it's in it.
    fn snippet_now(&self) -> Option<SnippetSession> {
        let session = self.snippet.as_ref()?;
        if session.document != self.document.id() {
            return None;
        }
        session.mapped(self.document.buffer())
    }

    /// Whether a snippet's being filled in, in the buffer shown.
    pub fn snippet_active(&self) -> bool {
        self.snippet_now().is_some()
    }

    pub fn end_snippet(&mut self) {
        self.snippet = None;
    }

    /// Starts a session for a snippet just put in from `start`: `text`, with
    /// its `stops` (char ranges in it, `$0` last), going to its first stop
    /// (only `$0`: the cursor goes there, and that's all).
    pub(super) fn start_snippet(
        &mut self,
        start: Position,
        text: &str,
        stops: Vec<Vec<(usize, usize)>>,
    ) {
        let buffer = self.document.buffer();
        let base = buffer.byte_of(start);
        let bytes = |chars: usize| -> usize {
            base + text
                .char_indices()
                .nth(chars)
                .map_or(text.len(), |(i, _)| i)
        };
        let stops: Vec<Vec<(usize, usize)>> = stops
            .iter()
            .map(|ranges| ranges.iter().map(|&(s, e)| (bytes(s), bytes(e))).collect())
            .collect();
        self.snippet = Some(SnippetSession {
            document: self.document.id(),
            buffer: buffer.id(),
            seq: buffer.edit_seq(),
            whole: (base, base + text.len()),
            current: 0,
            entered: buffer.edit_seq(),
            removed: 0,
            stops,
        });
        self.enter_snippet_stop();
    }

    /// The `removed` of the completion step that put the snippet in (for
    /// the steps that continue it, for `.`).
    pub(super) fn note_snippet_removed(&mut self, removed: usize) {
        if let Some(session) = &mut self.snippet {
            session.removed = removed;
        }
    }

    /// Puts the cursor on the current stop: its placeholder selected (VS
    /// Code's keys), or the cursor at its start (Vim's). The last stop
    /// (`$0`) ends the session.
    fn enter_snippet_stop(&mut self) {
        let Some(mut session) = self.snippet_now() else {
            self.snippet = None;
            return;
        };
        session.current = session.current.min(session.stops.len() - 1);
        let last = session.current + 1 == session.stops.len();
        let (start, end) = session.stops[session.current][0];
        let (from, to) = positions(self.document.buffer(), (start, end));
        self.clear_extra_cursors();
        if self.modeless() && from != to {
            self.document.set_cursor(to);
            self.selection = Some(Selection {
                anchor: from,
                kind: SelectionKind::Char,
                exclusive: true,
            });
            self.mode = Mode::Visual;
        } else {
            self.selection = None;
            self.mode = Mode::Insert;
            self.document.set_cursor(from);
        }
        session.entered = self.document.buffer().edit_seq();
        self.snippet = (!last).then_some(session);
    }

    /// `Tab` (`forward`) or `Shift+Tab` in a snippet: on to the next stop
    /// or back to the one before. Returns whether there was a session.
    pub fn snippet_jump(&mut self, forward: bool) -> bool {
        let Some(mut session) = self.snippet_now() else {
            self.snippet = None;
            return false;
        };
        self.snippet_sync();
        if let Some(synced) = self.snippet_now() {
            session = synced;
        }
        if forward {
            session.current += 1;
        } else if session.current == 0 {
            return true;
        } else {
            session.current -= 1;
        }
        self.snippet = Some(session.clone());
        self.enter_snippet_stop();
        // Noted even if that was its end.
        self.note_snippet_completed(&session);
        true
    }

    /// Whether the cursor is where entering the current stop put it, with
    /// its placeholder selected if it was (so edits elsewhere, an import
    /// put in at the top, can put it back there after).
    pub(super) fn on_snippet_stop(&self) -> bool {
        let Some(session) = self.snippet_now() else {
            return false;
        };
        let Some(&range) = session.stops.get(session.current).and_then(|r| r.first()) else {
            return false;
        };
        let (from, to) = positions(self.document.buffer(), range);
        let cursor = self.document.cursor();
        match (self.mode, self.selection) {
            (Mode::Visual, Some(selection)) => selection.anchor == from && cursor == to,
            (Mode::Insert, _) => cursor == from,
            _ => false,
        }
    }

    /// Puts the cursor back on the current stop (see `on_snippet_stop`).
    pub(super) fn reenter_snippet_stop(&mut self) {
        self.enter_snippet_stop();
    }

    /// With Vim's keys, the current stop's placeholder while typing still
    /// replaces it (see the module docs).
    fn fresh_placeholder(&self) -> Option<(Position, Position)> {
        if self.modeless() || self.mode != Mode::Insert {
            return None;
        }
        let session = self.snippet_now()?;
        if session.entered != self.document.buffer().edit_seq() {
            return None;
        }
        let &range = session.stops.get(session.current)?.first()?;
        let (from, to) = positions(self.document.buffer(), range);
        (from != to && self.document.cursor() == from).then_some((from, to))
    }

    /// The placeholder drawn as selected (Vim's keys): typing replaces it.
    pub fn snippet_selected(&self) -> Option<(Position, Position)> {
        self.fresh_placeholder()
    }

    /// Takes out the current stop's placeholder before a character typed
    /// over it (Vim's keys). Returns whether there was one.
    pub(super) fn replace_snippet_placeholder(&mut self) -> bool {
        let Some((from, to)) = self.fresh_placeholder() else {
            return false;
        };
        self.document.delete(from, to);
        self.document.set_cursor(from);
        true
    }

    /// `<BS>` or `<Del>` on a placeholder that typing would replace (Vim's
    /// keys): takes it out. Returns whether there was one.
    pub fn delete_snippet_placeholder(&mut self) -> bool {
        let deleted = self.replace_snippet_placeholder();
        if deleted {
            self.snippet_sync();
        }
        deleted
    }

    /// The stops' text (not `$0`'s), for drawing.
    pub fn snippet_placeholders(&self) -> Vec<(Position, Position)> {
        let Some(session) = self.snippet_now() else {
            return Vec::new();
        };
        let buffer = self.document.buffer();
        session.stops[..session.stops.len() - 1]
            .iter()
            .flatten()
            .filter(|(s, e)| s < e)
            .map(|&range| positions(buffer, range))
            .collect()
    }

    /// After each command: the session moved along with its edits, the
    /// current stop's mirrors made the same as it, and the session ended if
    /// the cursor's left the snippet (or the buffer or mode's changed).
    pub fn snippet_sync(&mut self) {
        if self.snippet.is_none() {
            return;
        }
        let Some(session) = self.snippet_now() else {
            self.snippet = None;
            return;
        };
        let editing = match self.mode {
            Mode::Insert => true,
            Mode::Visual => self.modeless(),
            _ => false,
        };
        let cursor = self.document.buffer().byte_of(self.document.cursor());
        if !editing || cursor < session.whole.0 || cursor > session.whole.1 {
            self.snippet = None;
            return;
        }
        self.snippet = Some(session);
        self.sync_mirrors();
    }

    /// Makes the current stop's other places the same as the one with the
    /// cursor (or its first).
    fn sync_mirrors(&mut self) {
        let Some(session) = self.snippet_now() else {
            return;
        };
        let Some(ranges) = session.stops.get(session.current) else {
            return;
        };
        if ranges.len() < 2 {
            self.snippet = Some(session);
            return;
        }
        let buffer = self.document.buffer();
        let cursor = buffer.byte_of(self.document.cursor());
        let source = ranges
            .iter()
            .position(|&(s, e)| s <= cursor && cursor <= e)
            .unwrap_or(0);
        let (s, e) = ranges[source];
        let text = buffer.byte_text(s..e);
        let mut others: Vec<(usize, usize)> = ranges
            .iter()
            .enumerate()
            .filter(|&(i, &(s, e))| i != source && buffer.byte_text(s..e) != text)
            .map(|(_, &range)| range)
            .collect();
        self.snippet = Some(session);
        if others.is_empty() {
            return;
        }
        // From the bottom up, so the ranges above stay where they are.
        others.sort_unstable_by(|a, b| b.cmp(a));
        let cursor = self.document.cursor();
        let anchor = self.selection.map(|s| s.anchor);
        let before = self.document.buffer().edit_seq();
        for (s, e) in others {
            let (from, to) = positions(self.document.buffer(), (s, e));
            self.document.delete(from, to);
            self.document.insert(from, &text);
        }
        // The cursor (and a selection's anchor) moved along with them.
        let buffer = self.document.buffer();
        let edits = buffer.edits_since(before).unwrap_or_default();
        let follow = |p: Position| {
            let at = edits
                .iter()
                .fold(buffer.byte_of(p), |at, edit| moved(at, edit, true));
            buffer.position_at_byte(at)
        };
        let (cursor, anchor) = (follow(cursor), anchor.map(follow));
        self.document.set_cursor(cursor);
        if let (Some(selection), Some(anchor)) = (&mut self.selection, anchor) {
            selection.anchor = anchor;
        }
    }

    /// With Vim's keys, `session`'s snippet as it is now becomes the last
    /// completion step (for `.`: see the module docs).
    fn note_snippet_completed(&mut self, session: &SnippetSession) {
        if self.modeless() || self.mode != Mode::Insert || session.document != self.document.id() {
            return;
        }
        let Some(session) = session.mapped(self.document.buffer()) else {
            return;
        };
        let buffer = self.document.buffer();
        let cursor = buffer.byte_of(self.document.cursor());
        let (start, end) = session.whole;
        if cursor < start || cursor > end {
            return;
        }
        let text = buffer.byte_text(start..end);
        let cursor = buffer.byte_text(start..cursor).chars().count();
        self.completed = Some(Completed {
            removed: session.removed,
            text,
            cursor,
            continues: true,
        });
    }

    /// After each key: `snippet_sync`, then (Vim's keys) the snippet noted
    /// for `.`.
    pub fn snippet_after_key(&mut self) {
        if self.snippet.is_none() {
            return;
        }
        self.snippet_sync();
        if let Some(session) = self.snippet.clone() {
            self.note_snippet_completed(&session);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::KeymapPreset;

    /// An editor with `before` + `text` + `after` on one line, as if
    /// `text` had just been put in with `stops`, with Vim's keys
    /// (`modeless`: VS Code's).
    fn snippet(
        before: &str,
        text: &str,
        after: &str,
        stops: &[&[(usize, usize)]],
        modeless: bool,
    ) -> Editor {
        let mut editor = Editor::default();
        if modeless {
            editor.options.keymap = KeymapPreset::Vscode;
        }
        let line = format!("{before}{text}{after}");
        editor.document.insert(Position::new(0, 0), &line);
        editor.set_mode(Mode::Insert);
        let start = Position::new(0, before.chars().count());
        let stops = stops.iter().map(|s| s.to_vec()).collect();
        editor.start_snippet(start, text, stops);
        editor
    }

    fn text(editor: &Editor) -> String {
        editor.document.buffer().text()
    }

    fn typed(editor: &mut Editor, s: &str) {
        for c in s.chars() {
            editor.insert_text_char(c);
            editor.snippet_after_key();
        }
    }

    fn at(editor: &Editor) -> usize {
        editor.document.cursor().col
    }

    const PAIR: &[&[(usize, usize)]] = &[&[(5, 6), (14, 15)], &[(8, 9)], &[(15, 15)]];

    #[test]
    fn typing_replaces_the_placeholder_and_its_mirrors_follow() {
        let mut e = snippet("", "pair(a, b) -> a", "", PAIR, false);
        assert_eq!(at(&e), 5);
        assert_eq!(
            e.snippet_selected(),
            Some((Position::new(0, 5), Position::new(0, 6)))
        );
        typed(&mut e, "xy");
        assert_eq!(text(&e), "pair(xy, b) -> xy");
        assert_eq!(e.snippet_selected(), None, "typed over");
        assert!(e.snippet_jump(true));
        assert_eq!(at(&e), 9, "on to `b`");
        typed(&mut e, "z");
        assert_eq!(text(&e), "pair(xy, z) -> xy");
        assert!(e.snippet_jump(false));
        assert_eq!(at(&e), 5, "back to the first, its text selected");
        assert_eq!(
            e.snippet_selected(),
            Some((Position::new(0, 5), Position::new(0, 7)))
        );
        typed(&mut e, "q");
        assert_eq!(text(&e), "pair(q, z) -> q");
        assert!(e.snippet_jump(true));
        assert!(e.snippet_jump(true));
        assert_eq!(at(&e), 15, "$0, the end");
        assert!(!e.snippet_active(), "which ends it");
        assert!(!e.snippet_jump(true));
    }

    #[test]
    fn a_neighbours_edge_isnt_part_of_the_stop() {
        // `${1:a}${2:b}`: typing after `a` adds to the first, not `b`.
        let mut e = snippet("", "ab", "", &[&[(0, 1)], &[(1, 2)], &[(2, 2)]], false);
        e.snippet_jump(true);
        e.snippet_jump(false);
        e.document.set_cursor(Position::new(0, 1));
        typed(&mut e, "c");
        assert_eq!(text(&e), "acb");
        assert!(e.snippet_jump(true));
        assert_eq!(
            e.snippet_selected(),
            Some((Position::new(0, 2), Position::new(0, 3)))
        );
        assert_eq!(
            e.snippet_placeholders(),
            [
                (Position::new(0, 0), Position::new(0, 2)),
                (Position::new(0, 2), Position::new(0, 3))
            ]
        );
    }

    #[test]
    fn edits_before_the_snippet_move_it() {
        let mut e = snippet("x = ", "f(a)", ";", &[&[(2, 3)], &[(4, 4)]], false);
        e.document.insert(Position::new(0, 0), "use f;\n");
        e.reenter_snippet_stop();
        assert_eq!(e.document.cursor(), Position::new(1, 6));
        typed(&mut e, "1");
        assert!(e.snippet_jump(true));
        assert_eq!(text(&e), "use f;\nx = f(1);");
        assert_eq!(e.document.cursor(), Position::new(1, 8));
    }

    #[test]
    fn leaving_the_snippet_or_insert_mode_ends_it() {
        let mut e = snippet("ab ", "f(a)", " cd", PAIR_SHORT, false);
        e.document.set_cursor(Position::new(0, 0));
        e.snippet_after_key();
        assert!(!e.snippet_active(), "the cursor left");
        let mut e = snippet("", "f(a)", "", PAIR_SHORT, false);
        e.set_mode(Mode::Normal);
        e.snippet_after_key();
        assert!(!e.snippet_active(), "normal mode");
    }

    const PAIR_SHORT: &[&[(usize, usize)]] = &[&[(2, 3)], &[(4, 4)]];

    #[test]
    fn vs_code_keys_select_the_placeholder() {
        let mut e = snippet("", "pair(a, b) -> a", "", PAIR, true);
        assert_eq!(e.mode(), Mode::Visual);
        assert_eq!(e.selection.map(|s| s.anchor), Some(Position::new(0, 5)));
        assert_eq!(at(&e), 6);
        assert_eq!(e.snippet_selected(), None, "a real selection instead");
        typed(&mut e, "x");
        assert_eq!(text(&e), "pair(x, b) -> x");
        assert!(e.snippet_jump(true));
        assert_eq!(e.selection.map(|s| s.anchor), Some(Position::new(0, 8)));
        e.modeless_escape();
        assert!(!e.snippet_active(), "Esc ends it");
    }

    #[test]
    fn only_an_end_puts_the_cursor_there_and_nothing_more() {
        let e = snippet("", "area()", "", &[&[(6, 6)]], false);
        assert_eq!(at(&e), 6);
        assert!(!e.snippet_active());
    }

    #[test]
    fn dot_gets_the_snippet_as_it_is() {
        let mut e = snippet("", "pair(a, b) -> a", "", PAIR, false);
        e.note_snippet_removed(2);
        typed(&mut e, "x");
        assert_eq!(
            e.completed,
            Some(Completed {
                removed: 2,
                text: "pair(x, b) -> x".into(),
                cursor: 6,
                continues: true,
            })
        );
    }
}
