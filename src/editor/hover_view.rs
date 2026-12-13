//! A hover opened in a split (`hover_open`: `gK`, VS Code's keys
//! `Ctrl+K Ctrl+V`): its Markdown as a read-only [`Document::view`] beside
//! the code, so it can be searched, selected and copied like any buffer,
//! and stays while the code is edited.
//!
//! There's one such window: opening another hover replaces its text
//! rather than splitting again. Closing it is closing the window (`:q`,
//! `Ctrl+W`).

use super::windows::SplitDirection;
use super::{Document, Editor};

/// The language a hover's text is highlighted as.
const HOVER_LANGUAGE: &str = "markdown";

impl Editor {
    /// Opens the hover shown in a split beside the code (or in the split
    /// a hover was opened in before), and moves there.
    pub fn open_hover_in_split(&mut self) -> Result<(), String> {
        let hover = self
            .hover
            .take()
            .ok_or("No hover to open: show one first (K, or rest the pointer on a name)")?;
        self.mouse_hover = None;
        // Named for a name (not the `:` of `a::b` the cursor was on).
        let title = match hover.subject.as_deref() {
            Some(subject) if subject.chars().any(char::is_alphanumeric) => {
                format!("[hover] {subject}")
            }
            _ => "[hover]".to_string(),
        };
        let text = hover.document.buffer().text();

        let shown = self
            .windows
            .list()
            .iter()
            .find(|w| {
                self.document_by_id(w.document)
                    .is_some_and(Document::is_view)
            })
            .map(|w| w.id);
        if let Some(window) = shown {
            self.focus_window(window);
            self.document.set_view_text(&text, &title);
        } else {
            let mut view = Document::view(&text, &title, Some(HOVER_LANGUAGE));
            view.set_id(self.new_document_id());
            let code = self.document.id();
            self.split_window(SplitDirection::Vertical);
            self.activate(view);
            // The split's one tab is the hover's.
            self.forget_tab_here(code);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::editor::{Document, Editor};

    fn editor() -> Editor {
        Editor::with_document(Document::with_text("fn area(r: f64) -> f64 { r }"))
    }

    #[test]
    fn opens_the_hover_beside_the_code_as_a_read_only_buffer() {
        let mut e = editor();
        e.show_hover("```rust\nfn area(r: f64) -> f64\n```\nThe area.");
        e.open_hover_in_split().unwrap();

        assert_eq!(e.windows.count(), 2);
        assert!(e.hover().is_none(), "the popup went");
        assert_eq!(e.document.name(), "[hover] fn");
        assert!(e.document.is_read_only());
        assert_eq!(
            e.document.buffer().text(),
            "```rust\nfn area(r: f64) -> f64\n```\nThe area."
        );
        assert_eq!(e.language_of(&e.document), Some("markdown"));

        e.document.insert_char('x');
        assert!(e.refused_edit().unwrap().contains("read-only"));
        assert_eq!(e.document.buffer().line(3), "The area.");
    }

    #[test]
    fn names_it_after_the_word_the_hover_is_for() {
        let mut e = editor();
        e.document
            .set_cursor(crate::core::Position { row: 0, col: 4 });
        e.show_hover("docs");
        e.open_hover_in_split().unwrap();
        assert_eq!(e.document.name(), "[hover] area");

        e.focus_next_window();
        e.document
            .set_cursor(crate::core::Position { row: 0, col: 7 });
        e.show_hover("docs");
        e.open_hover_in_split().unwrap();
        assert_eq!(e.document.name(), "[hover]", "not `(`");
    }

    #[test]
    fn a_second_hover_replaces_the_first_one_s_text() {
        let mut e = editor();
        e.show_hover("first");
        e.open_hover_in_split().unwrap();
        let view = e.document.id();
        e.focus_next_window();
        assert!(!e.document.is_view());

        e.document
            .set_cursor(crate::core::Position { row: 0, col: 8 });
        e.show_hover("second");
        e.open_hover_in_split().unwrap();
        assert_eq!(e.windows.count(), 2, "no second split");
        assert_eq!(e.document.id(), view);
        assert_eq!(e.document.buffer().text(), "second");
        assert_eq!(e.document.name(), "[hover] r");
    }

    #[test]
    fn saving_it_writes_a_copy_and_it_stays_a_view() {
        let dir = tempfile::tempdir().unwrap();
        let mut e = editor();
        e.show_hover("docs");
        e.open_hover_in_split().unwrap();
        let copy = dir.path().join("notes.md");
        e.save(Some(&copy), false).unwrap();
        assert_eq!(std::fs::read_to_string(&copy).unwrap().trim_end(), "docs");
        assert!(e.document.is_view());
        assert_eq!(e.document.path(), None);
    }

    #[test]
    fn the_hover_has_its_own_window_and_tab_and_goes_with_it() {
        let mut e = editor();
        let code = e.document.id();
        e.show_hover("first");
        e.open_hover_in_split().unwrap();
        let (view, right) = (e.document.id(), e.windows.active());
        assert_eq!(e.window_tabs(right), [view], "only the hover's tab");
        e.focus_next_window();
        let left = e.windows.active();
        e.show_hover("second");
        e.open_hover_in_split().unwrap();
        assert_eq!(
            e.window_tabs(left),
            [code],
            "the code's window: {:?}",
            e.window_tabs(left)
        );
        assert_eq!(e.window_tabs(right), [view]);

        e.close_window().unwrap();
        assert_eq!(e.document.id(), code);
        assert!(
            e.buffers().iter().all(|b| b.id != view),
            "closing its window closes the hover"
        );
    }

    #[test]
    fn without_a_hover_it_says_how_to_get_one() {
        let mut e = editor();
        assert!(e.open_hover_in_split().unwrap_err().contains("K"));
        assert_eq!(e.windows.count(), 1);
    }
}
