//! Status lines. The active window's shows the mode, document name, pending
//! keys and position; other windows' (with `statusline = "windows"`) show
//! just their document's name and their cursor's position, dimmed.
//!
//! By default there's one status bar along the bottom (`statusline =
//! "global"`), the full width: the activity bar and sidebar stop above it. With
//! `statusline = "windows"`, status lines are drawn per window. A window's
//! status line goes in the row right below it, which is always either the
//! horizontal separator under it or the screen's status row, so the layout is
//! the same in both modes: the UI just draws status lines where it would draw
//! `─` separators. Windows side by side share the bottom row, each drawing in
//! its own columns. `StatusLine::new` draws the active window's and
//! `StatusLine::inactive` the others' (name, `[+]`, their own cursor), in
//! `ui.statusline.inactive`.
//!
//! The active status line is built from `[editor.statusline-layout]`: lists of
//! `StatusElement`s for the left, center and right (Helix's design rather than
//! Vim's `%`-format strings). Each element renders to one styled span, possibly
//! empty. A file name gets the width all the other elements leave, shortened
//! from the left, so everything else always stays visible; the center is
//! centred between the other two when there's room. The `vscode` style
//! (`statusline-style`) draws the whole bar in `ui.statusbar` and words some
//! elements as VS Code does (`StatusLine::vscode_element`: `Ln 12, Col 5`,
//! `Spaces: 4`, always the encoding, problem counts with icons, the language's
//! display name), the mode keeping its own colours; `classic` is the terse
//! wording in `ui.statusline.*`. Integration tests use the classic, per-window
//! lines (`tests/common`); `tests/status_bar.rs` tests the bar as shipped.

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    text::{Line, Span},
    widgets::Widget,
};

use unicode_width::UnicodeWidthStr;

use super::text::truncate_start;
use crate::config::{Icons, StatusElement, StatuslineStyle, Theme};
use crate::core::{LineEnding, Position};
use crate::editor::{Document, Editor, Mode, SelectionKind};

pub struct StatusLine<'a> {
    theme: &'a Theme,
    kind: Kind<'a>,
}

enum Kind<'a> {
    Active {
        editor: &'a Editor,
        /// Partially typed count/key sequence, e.g. `"2g"`.
        pending: &'a str,
    },
    Inactive {
        document: &'a Document,
        cursor: Position,
    },
}

impl<'a> StatusLine<'a> {
    /// The active window's status line.
    pub fn new(editor: &'a Editor, theme: &'a Theme, pending: &'a str) -> Self {
        Self {
            theme,
            kind: Kind::Active { editor, pending },
        }
    }

    /// Where each item of the active status line is, drawn in `area`: its
    /// columns, for clicks.
    pub fn places(
        editor: &Editor,
        theme: &Theme,
        pending: &str,
        area: Rect,
    ) -> Vec<(StatusElement, u16, u16)> {
        Active {
            editor,
            theme,
            pending,
        }
        .places(area)
    }

    /// Another window's status line: its document and cursor.
    pub fn inactive(document: &'a Document, cursor: Position, theme: &'a Theme) -> Self {
        Self {
            theme,
            kind: Kind::Inactive { document, cursor },
        }
    }
}

impl Widget for StatusLine<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        match self.kind {
            Kind::Active { editor, pending } => Active {
                editor,
                theme: self.theme,
                pending,
            }
            .render(area, buf),
            Kind::Inactive { document, cursor } => {
                render_inactive(document, cursor, self.theme, area, buf);
            }
        }
    }
}

/// ` name [+] [RO]` on the left and `row:col` on the right, dimmed.
fn render_inactive(
    document: &Document,
    cursor: Position,
    theme: &Theme,
    area: Rect,
    buf: &mut Buffer,
) {
    let style = theme.get("ui.statusline.inactive");
    buf.set_style(area, style);
    let right = Line::from(format!(" {}:{} ", cursor.row + 1, cursor.col + 1)).right_aligned();
    let flags = format!(
        "{}{}",
        if document.is_modified() { " [+]" } else { "" },
        if document.file_is_read_only() {
            " [RO]"
        } else {
            ""
        }
    );
    let budget = (area.width as usize).saturating_sub(right.width() + flags.width() + 2);
    let name = truncate_start(&document.name(), budget);
    Line::from(format!(" {name}{flags} ")).render(area, buf);
    right.render(area, buf);
}

/// The fields the active status line reads.
struct Active<'a> {
    editor: &'a Editor,
    theme: &'a Theme,
    pending: &'a str,
}

impl Active<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let bar = if self.vscode() {
            "ui.statusbar"
        } else {
            "ui.statusline"
        };
        buf.set_style(area, self.theme.get(bar));
        let layout = &self.editor.options.statusline_layout;
        let sections = [&layout.left, &layout.center, &layout.right];

        // File names get whatever the other elements leave, so a long path
        // is shortened from the left and everything else stays visible.
        let others: usize = sections
            .iter()
            .flat_map(|section| section.iter())
            .filter(|&e| *e != StatusElement::FileName)
            .map(|e| self.element(e, 0).width())
            .sum();
        let names = sections
            .iter()
            .flat_map(|section| section.iter())
            .filter(|&e| *e == StatusElement::FileName)
            .count();
        let budget = (area.width as usize).saturating_sub(others + 2 * names) / names.max(1);

        let line = |section: &[StatusElement]| {
            Line::from(
                section
                    .iter()
                    .map(|e| self.element(e, budget))
                    .collect::<Vec<_>>(),
            )
        };
        let (left, center, right) = (
            line(&layout.left),
            line(&layout.center),
            line(&layout.right),
        );
        let (lw, cw, rw) = (left.width(), center.width(), right.width());
        left.render(area, buf);
        right.right_aligned().render(area, buf);
        // The center section only when it fits between the other two.
        if cw > 0 && lw + cw + rw <= area.width as usize {
            let x = (area.width as usize - cw) / 2;
            let x = x.clamp(lw, area.width as usize - rw - cw) as u16;
            center.render(Rect::new(area.x + x, area.y, cw as u16, 1), buf);
        }
    }

    fn vscode(&self) -> bool {
        self.editor.options.statusline_style == StatuslineStyle::Vscode
    }

    /// Each element's columns, laid out as `render` lays them out.
    fn places(&self, area: Rect) -> Vec<(StatusElement, u16, u16)> {
        let layout = &self.editor.options.statusline_layout;
        let sections = [&layout.left, &layout.center, &layout.right];
        let others: usize = sections
            .iter()
            .flat_map(|section| section.iter())
            .filter(|&e| *e != StatusElement::FileName)
            .map(|e| self.element(e, 0).width())
            .sum();
        let names = sections
            .iter()
            .flat_map(|section| section.iter())
            .filter(|&e| *e == StatusElement::FileName)
            .count();
        let budget = (area.width as usize).saturating_sub(others + 2 * names) / names.max(1);
        let widths = |section: &[StatusElement]| -> Vec<(StatusElement, usize)> {
            section
                .iter()
                .map(|e| (e.clone(), self.element(e, budget).width()))
                .collect()
        };
        let (left, center, right) = (
            widths(&layout.left),
            widths(&layout.center),
            widths(&layout.right),
        );
        let total = |w: &[(StatusElement, usize)]| w.iter().map(|(_, n)| n).sum::<usize>();
        let (lw, cw, rw) = (total(&left), total(&center), total(&right));
        let mut out = Vec::new();
        let mut put = |items: Vec<(StatusElement, usize)>, mut x: usize| {
            for (element, width) in items {
                if width > 0 {
                    let from = (area.x as usize + x).min(area.right() as usize) as u16;
                    let to = (area.x as usize + x + width).min(area.right() as usize) as u16;
                    out.push((element, from, to));
                }
                x += width;
            }
        };
        put(left, 0);
        put(right, (area.width as usize).saturating_sub(rw));
        if cw > 0 && lw + cw + rw <= area.width as usize {
            let x = (area.width as usize - cw) / 2;
            put(center, x.clamp(lw, area.width as usize - rw - cw));
        }
        out
    }

    /// An icon: the Nerd Font one (a VS Code codicon) with `icons =
    /// "nerd"`, else the plain one.
    fn icon(&self, plain: &'static str, codicon: &'static str) -> &'static str {
        if self.editor.options.icons == Icons::Nerd {
            codicon
        } else {
            plain
        }
    }

    /// One element's text and style. `name_budget` is the room for the
    /// file name's text.
    fn element(&self, element: &StatusElement, name_budget: usize) -> Span<'static> {
        let editor = self.editor;
        let document = &editor.document;
        let cursor = document.cursor();
        // On VS Code's bar everything is the bar's colours (but the mode).
        let vscode = self.vscode();
        let styled = |text: String, scope: &str| {
            if vscode {
                Span::raw(text)
            } else {
                Span::styled(text, self.theme.get(scope))
            }
        };
        if vscode && let Some(span) = self.vscode_element(element) {
            return span;
        }
        match element {
            // VS Code's keys have no modes to show, only the views'.
            StatusElement::Mode
                if editor.modeless()
                    && matches!(editor.mode(), Mode::Insert | Mode::Visual)
                    && !editor.replacing() =>
            {
                Span::raw("")
            }
            StatusElement::Mode => {
                let mode = editor.mode();
                let label = match editor.selection() {
                    _ if mode == Mode::Command && editor.command_line.prompt().is_search() => {
                        "SEARCH".to_string()
                    }
                    Some(s) if s.kind == SelectionKind::Line => "V-LINE".to_string(),
                    Some(s) if s.kind == SelectionKind::Block => "V-BLOCK".to_string(),
                    _ if editor.replacing() => "REPLACE".to_string(),
                    _ => mode.to_string(),
                };
                let scope = if editor.replacing() {
                    "replace"
                } else {
                    mode.id()
                };
                Span::styled(
                    format!(" {label} "),
                    self.theme.get(&format!("ui.statusline.{scope}")),
                )
            }
            StatusElement::FileName => Span::raw(format!(
                " {} ",
                truncate_start(&document.name(), name_budget)
            )),
            StatusElement::FileBaseName => {
                let name = document.name();
                let base = std::path::Path::new(name.as_ref())
                    .file_name()
                    .map_or_else(|| name.to_string(), |n| n.to_string_lossy().into_owned());
                Span::raw(format!(" {base} "))
            }
            StatusElement::Modified => {
                let mut text = String::new();
                if document.is_modified() {
                    text.push_str("[+] ");
                }
                if document.file_is_read_only() {
                    text.push_str("[RO] ");
                }
                styled(text, "ui.statusline.modified")
            }
            StatusElement::Position => {
                Span::raw(format!(" {}:{} ", cursor.row + 1, cursor.col + 1))
            }
            StatusElement::PositionPercentage => {
                let lines = document.buffer().line_count();
                let percent = (cursor.row + 1) * 100 / lines.max(1);
                Span::raw(format!(" {percent}% "))
            }
            StatusElement::TotalLines => {
                Span::raw(format!(" {} lines ", document.buffer().line_count()))
            }
            StatusElement::FileType => Span::raw(
                editor
                    .language_of(document)
                    .map(|name| format!(" {name} "))
                    .unwrap_or_default(),
            ),
            StatusElement::FileEncoding => {
                let encoding = document.format().encoding;
                Span::raw(if encoding.is_plain_utf8() {
                    String::new()
                } else {
                    format!(" {} ", encoding.name())
                })
            }
            StatusElement::FileLineEnding => Span::raw(match document.format().line_ending {
                LineEnding::Lf => " LF ".to_string(),
                LineEnding::Crlf => " CRLF ".to_string(),
            }),
            StatusElement::Indent => Span::raw(format!(" {} ", editor.indent_style())),
            StatusElement::Diagnostics => {
                use crate::editor::diagnostics::Severity;
                let all = editor.diagnostics(document.id());
                let count = |s: Severity| all.iter().filter(|d| d.severity == s).count();
                let (errors, warnings) = (count(Severity::Error), count(Severity::Warning));
                let mut text = String::new();
                if errors > 0 {
                    text.push_str(&format!(" E{errors}"));
                }
                if warnings > 0 {
                    text.push_str(&format!(" W{warnings}"));
                }
                let scope = if errors > 0 {
                    "ui.statusline.diagnostic.error"
                } else {
                    "ui.statusline.diagnostic.warning"
                };
                if text.is_empty() {
                    Span::raw("")
                } else {
                    styled(format!("{text} "), scope)
                }
            }
            StatusElement::Git => {
                let mut text = String::new();
                if let Some(branch) = editor.git_branch() {
                    text.push_str(&format!(" ⎇ {branch}"));
                    match editor.git_ahead_behind() {
                        Some((ahead, behind)) if ahead + behind > 0 => {
                            if ahead > 0 {
                                text.push_str(&format!(" ↑{ahead}"));
                            }
                            if behind > 0 {
                                text.push_str(&format!(" ↓{behind}"));
                            }
                        }
                        _ => {}
                    }
                    if editor.git_merging().is_some() {
                        text.push_str(" merging");
                    }
                }
                let conflicts = editor.git_conflicts(editor.document.id()).len();
                if conflicts > 0 {
                    text.push_str(&format!(" !{conflicts}"));
                }
                if let Some(counts) = editor.git_counts() {
                    for (n, sign) in [
                        (counts.added, '+'),
                        (counts.changed, '~'),
                        (counts.removed, '-'),
                    ] {
                        if n > 0 {
                            text.push_str(&format!(" {sign}{n}"));
                        }
                    }
                }
                if text.is_empty() {
                    Span::raw("")
                } else {
                    styled(format!("{text} "), "ui.statusline.branch")
                }
            }
            StatusElement::LspProgress => match editor.lsp_progress() {
                Some(progress) => styled(format!(" {progress} "), "ui.statusline.lsp"),
                None => Span::raw(""),
            },
            StatusElement::Plugin(name) => Span::styled(
                editor
                    .plugin_status(name)
                    .filter(|text| !text.is_empty())
                    .map(|text| format!(" {text} "))
                    .unwrap_or_default(),
                self.theme.get(&format!("ui.statusline.plugin.{name}")),
            ),
            StatusElement::PendingKeys => {
                styled(format!("{} ", self.pending), "ui.statusline.pending")
            }
            StatusElement::Recording => styled(
                editor
                    .recording_macro()
                    .map(|r| format!("recording @{r}  "))
                    .unwrap_or_default(),
                "ui.statusline.recording",
            ),
            StatusElement::Separator => Span::raw("│"),
            StatusElement::Spacer => Span::raw(" "),
        }
    }

    /// The elements VS Code's bar words its own way; `None` for the rest.
    fn vscode_element(&self, element: &StatusElement) -> Option<Span<'static>> {
        let editor = self.editor;
        let document = &editor.document;
        let cursor = document.cursor();
        let text = match element {
            StatusElement::Position => {
                format!(" Ln {}, Col {} ", cursor.row + 1, cursor.col + 1)
            }
            StatusElement::Indent => match editor.indent_style() {
                crate::core::IndentUnit::Spaces(n) => format!(" Spaces: {n} "),
                crate::core::IndentUnit::Tabs { .. } => {
                    format!(" Tab Size: {} ", editor.options.tab_width)
                }
            },
            StatusElement::FileEncoding => {
                let encoding = document.format().encoding;
                if encoding.is_plain_utf8() {
                    " UTF-8 ".to_string()
                } else {
                    format!(" {} ", encoding.name())
                }
            }
            StatusElement::FileLineEnding => match document.format().line_ending {
                LineEnding::Lf => " LF ".to_string(),
                LineEnding::Crlf => " CRLF ".to_string(),
            },
            StatusElement::FileType => match editor.language_of(document) {
                Some(name) => format!(" {} ", display_name(name)),
                None => " Plain Text ".to_string(),
            },
            StatusElement::Modified => {
                let mut text = String::new();
                if document.is_modified() {
                    text.push_str("● ");
                }
                if document.file_is_read_only() {
                    // Codicon `lock`.
                    text.push_str(self.icon("[RO] ", "\u{ea75} "));
                }
                text
            }
            StatusElement::Diagnostics => {
                use crate::editor::diagnostics::Severity;
                let all = editor.diagnostics(document.id());
                let count = |s: Severity| all.iter().filter(|d| d.severity == s).count();
                format!(
                    " {} {}  {} {} ",
                    self.icon("⊗", "\u{ea87}"),
                    count(Severity::Error),
                    self.icon("⚠", "\u{ea6c}"),
                    count(Severity::Warning)
                )
            }
            StatusElement::Git => {
                let branch = editor.git_branch()?;
                let mut text = format!(" {} {branch}", self.icon("⎇", "\u{ea68}"));
                if let Some((ahead, behind)) = editor.git_ahead_behind()
                    && ahead + behind > 0
                {
                    text.push_str(&format!(" {behind}↓ {ahead}↑"));
                }
                if editor.git_merging().is_some() {
                    text.push_str(" (merging)");
                }
                let conflicts = editor.git_conflicts(editor.document.id()).len();
                if conflicts > 0 {
                    text.push_str(&format!(" !{conflicts}"));
                }
                text.push(' ');
                text
            }
            _ => return None,
        };
        Some(Span::raw(text))
    }
}

/// How VS Code names a language (`TypeScript`, `C++`), from ferra's name.
fn display_name(language: &str) -> String {
    match language {
        "javascript" => "JavaScript".into(),
        "typescript" => "TypeScript".into(),
        "tsx" => "TypeScript JSX".into(),
        "cpp" => "C++".into(),
        "csharp" | "c-sharp" => "C#".into(),
        "html" | "css" | "json" | "toml" | "yaml" | "php" | "sql" => language.to_uppercase(),
        "markdown" => "Markdown".into(),
        "git-commit" => "Git Commit Message".into(),
        "make" => "Makefile".into(),
        "bash" => "Shell Script".into(),
        "dockerfile" => "Dockerfile".into(),
        _ => {
            let mut chars = language.chars();
            chars.next().map_or_else(String::new, |c| {
                c.to_uppercase()
                    .chain(chars)
                    .collect::<String>()
                    .replace('-', " ")
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Position;
    use crate::editor::{Document, Mode};

    /// The classic style and layout these tests check.
    fn classic_editor(mut editor: Editor) -> Editor {
        editor.options.statusline_style = StatuslineStyle::Classic;
        editor.options.statusline_layout = toml::Value::Table(
            r#"
            left = ["mode", "file-name", "modified"]
            center = []
            right = ["recording", "pending-keys", "lsp-progress", "diagnostics", "git", "file-encoding", "file-type", "position"]
            "#
            .parse()
            .unwrap(),
        )
        .try_into()
        .unwrap();
        editor
    }

    fn render(editor: &Editor, pending: &str) -> String {
        let area = Rect::new(0, 0, 40, 1);
        let mut buf = Buffer::empty(area);
        StatusLine::new(editor, &Theme::default(), pending).render(area, &mut buf);
        (0..area.width).map(|x| buf[(x, 0)].symbol()).collect()
    }

    #[test]
    fn shows_mode_name_and_position() {
        let mut editor = classic_editor(Editor::with_document(Document::with_text("abc\ndef")));
        editor.document.set_cursor(Position::new(1, 2));
        let text = render(&editor, "");
        assert!(text.starts_with(" NORMAL  [scratch]"), "{text:?}");
        assert!(text.ends_with(" 2:3 "), "{text:?}");
    }

    #[test]
    fn shows_current_mode() {
        let mut editor = classic_editor(Editor::default());
        editor.set_mode(Mode::Insert);
        assert!(render(&editor, "").starts_with(" INSERT "));
    }

    #[test]
    fn shows_modified_marker() {
        let mut editor = classic_editor(Editor::default());
        assert!(!render(&editor, "").contains("[+]"));
        editor.document.insert_str("x");
        assert!(render(&editor, "").contains(" [scratch] [+] "));
    }

    #[cfg(unix)]
    #[test]
    fn shows_read_only_marker() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ro.txt");
        std::fs::write(&path, "one\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).unwrap();
        let (document, _) = Document::open(&path).unwrap();
        let mut editor = classic_editor(Editor::with_document(document));
        assert!(render(&editor, "").contains("/ro.txt [RO] "));
        editor.document.insert_str("x");
        assert!(render(&editor, "").contains("/ro.txt [+] [RO] "));
    }

    #[test]
    fn long_names_are_shortened_from_the_left() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deeply/nested/directory/structure/file.rs");
        let (document, _) = Document::open(&path).unwrap();
        let mut editor = classic_editor(Editor::with_document(document));
        editor.document.insert_str("x");

        let text = render(&editor, "");
        assert!(text.contains("…"), "{text:?}");
        assert!(text.contains("/file.rs [+]"), "{text:?}");
        assert!(text.contains(" rust "), "language shown: {text:?}");
        assert!(text.ends_with(" 1:2 "), "{text:?}");
    }

    #[test]
    fn shows_visual_and_visual_line() {
        let mut editor = classic_editor(Editor::default());
        editor.toggle_visual(SelectionKind::Char);
        assert!(render(&editor, "").starts_with(" VISUAL "));
        editor.toggle_visual(SelectionKind::Line);
        assert!(render(&editor, "").starts_with(" V-LINE "));
    }

    #[test]
    fn shows_search_label() {
        let mut editor = classic_editor(Editor::default());
        editor.open_search(true);
        assert!(render(&editor, "").starts_with(" SEARCH "));
    }

    #[test]
    fn shows_macro_recording() {
        let mut editor = classic_editor(Editor::default());
        editor.set_recording_macro(Some('q'));
        assert!(render(&editor, "").contains("recording @q"));
    }

    #[test]
    fn shows_pending_keys() {
        let text = render(&classic_editor(Editor::default()), "3g");
        assert!(text.contains("3g"), "{text:?}");
    }

    fn layout(
        left: &[StatusElement],
        center: &[StatusElement],
        right: &[StatusElement],
    ) -> crate::config::StatuslineLayout {
        crate::config::StatuslineLayout {
            left: left.to_vec(),
            center: center.to_vec(),
            right: right.to_vec(),
        }
    }

    #[test]
    fn a_custom_layout_shows_its_elements_in_order() {
        use StatusElement::*;
        let mut editor = classic_editor(Editor::with_document(Document::with_text("a\nb\nc\nd")));
        editor.document.set_cursor(crate::core::Position::new(1, 0));
        editor.options.statusline_layout = layout(
            &[FileLineEnding, Separator, TotalLines],
            &[],
            &[PositionPercentage, Mode],
        );
        let text = render(&editor, "");
        assert!(text.starts_with(" LF │ 4 lines "), "{text:?}");
        assert!(text.ends_with(" 50%  NORMAL "), "{text:?}");
    }

    #[test]
    fn indent_shows_the_buffers_indent_style() {
        use StatusElement::*;
        let mut editor = classic_editor(Editor::default());
        editor.options.statusline_layout = layout(&[Indent], &[], &[]);
        assert!(render(&editor, "").starts_with(" 4 spaces "));
        editor
            .document
            .choose_indent(Some(crate::core::IndentUnit::TABS));
        assert!(render(&editor, "").starts_with(" tabs "));
    }

    #[test]
    fn the_center_is_centered_and_long_names_make_room_for_it() {
        use StatusElement::*;
        let mut editor = classic_editor(Editor::default());
        editor.options.statusline_layout = layout(&[Mode], &[FileBaseName], &[Position]);
        let text = render(&editor, "");
        let center = text.find("[scratch]").unwrap();
        assert!((15..=17).contains(&center), "{text:?}");

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a/very/long/path/that/fills/the/line.rs");
        let (document, _) = Document::open(&path).unwrap();
        let mut editor = classic_editor(Editor::with_document(document));
        editor.options.statusline_layout = layout(&[FileName], &[Mode], &[Position]);
        let text = render(&editor, "");
        assert!(
            text.contains("…") && text.contains("line.rs") && text.contains("NORMAL"),
            "a long name is shortened to leave room for the rest: {text:?}"
        );
    }

    #[test]
    fn an_empty_layout_is_a_blank_line() {
        let mut editor = classic_editor(Editor::default());
        editor.options.statusline_layout = layout(&[], &[], &[]);
        assert_eq!(render(&editor, "").trim(), "");
    }
}
