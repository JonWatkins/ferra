//! The sidebar, left of the windows: the file tree (`<Space>e`).
//!
//! ```text
//!  FERRA                │
//!                       │ fn main() {
//!  ▾ src                │
//!    ▸ ui               │
//!      main.rs      ●   │
//!    Cargo.toml         │
//! ```
//!
//! The selected row is highlighted while the sidebar has focus; the current
//! file's row is marked always, and unsaved files have a `●`. An open file
//! you may not write has `[RO]` (a lock with Nerd Font icons) before that:
//! only open files, whose buffers keep the flag up to date (a folder's
//! listing is kept until the folder changes, which a `chmod` doesn't do).
//! A file with
//! errors or warnings (open or not, as a language server reported them) has
//! its name in `ui.sidebar.diagnostic.error` or `.warning`, over git's
//! colour, and so does each folder above it: the worst inside. Infos and
//! hints don't count.
//!
//! `ui/sidebar.rs` draws it. `ui::draw` takes the sidebar's columns (plus a
//! `│`) from the left before the windows are laid out, so splits, resizing and
//! per-window status lines work within what's left. With per-window status
//! lines the sidebar runs down to the command line; with the global one, the
//! status line keeps the full width under it. Popups (the picker) are still
//! centred on the whole screen. The view scrolls (a `Cell` in the explorer) to
//! keep the selected row in sight, and the terminal cursor sits on that row's
//! name while the sidebar has focus.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    widgets::Widget,
};

use unicode_width::UnicodeWidthStr;

use super::icons;
use super::text::truncate_end;
use crate::config::Theme;
use crate::editor::diagnostics::Severity;
use crate::editor::explorer::Explorer;
use crate::editor::sidebar_views::PluginView;

pub struct SidebarView<'a> {
    explorer: &'a Explorer,
    theme: &'a Theme,
    focused: bool,
    current: Option<PathBuf>,
    modified: Vec<PathBuf>,
    /// Open files this user may not write.
    read_only: Vec<PathBuf>,
    /// Git's letters for changed files, and `•` for folders with changes.
    git: HashMap<PathBuf, char>,
    /// Files' worst errors and warnings, and their folders' worst inside.
    diagnostics: HashMap<PathBuf, Severity>,
    /// With a Nerd Font: the languages, for files' icons.
    icons: Option<&'a crate::config::Languages>,
}

/// The theme scope for a git status letter.
pub fn git_scope(letter: char) -> &'static str {
    match letter {
        'M' | 'T' => "ui.sidebar.git.modified",
        'A' | 'U' | '?' => "ui.sidebar.git.added",
        'D' => "ui.sidebar.git.deleted",
        'R' | 'C' => "ui.sidebar.git.renamed",
        '!' => "ui.sidebar.git.conflict",
        _ => "ui.sidebar.git.folder",
    }
}

/// Columns before a row's name: a space, two per level, then the folder
/// marker (or two spaces for a file).
fn name_column(depth: usize) -> usize {
    1 + 2 * depth + 2
}

impl<'a> SidebarView<'a> {
    pub fn new(explorer: &'a Explorer, theme: &'a Theme) -> Self {
        Self {
            explorer,
            theme,
            focused: false,
            current: None,
            modified: Vec::new(),
            read_only: Vec::new(),
            git: HashMap::new(),
            diagnostics: HashMap::new(),
            icons: None,
        }
    }

    /// Git's marks (`Editor::git_tree_marks`).
    pub fn git(mut self, marks: HashMap<PathBuf, char>) -> Self {
        self.git = marks;
        self
    }

    /// Files' worst errors and warnings (`Editor::diagnostic_files`),
    /// colouring their names; each folder in the tree takes the worst of
    /// what's inside it.
    pub fn diagnostics(mut self, files: HashMap<PathBuf, Severity>) -> Self {
        let root = self.explorer.root();
        for (path, severity) in files {
            let path = canonical(&path);
            if !path.starts_with(root) {
                continue;
            }
            for at in path.ancestors().take_while(|at| *at != root) {
                let worst = self.diagnostics.entry(at.to_path_buf()).or_insert(severity);
                *worst = (*worst).min(severity);
            }
        }
        self
    }

    /// Draws file and folder icons (`icons = "nerd"`) in place of the
    /// folder markers; `languages` give icons for files ferra's own table
    /// doesn't know.
    pub fn icons(mut self, languages: &'a crate::config::Languages) -> Self {
        self.icons = Some(languages);
        self
    }

    /// Whether the sidebar has focus (the selection is shown).
    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// The current file, marked in the tree.
    pub fn current(mut self, path: Option<&Path>) -> Self {
        self.current = path.map(canonical);
        self
    }

    /// Files with unsaved changes.
    pub fn modified<'p>(mut self, paths: impl IntoIterator<Item = &'p Path>) -> Self {
        self.modified = paths.into_iter().map(canonical).collect();
        self
    }

    /// Open files this user may not write (`Editor::read_only_paths`).
    pub fn read_only<'p>(mut self, paths: impl IntoIterator<Item = &'p Path>) -> Self {
        self.read_only = paths.into_iter().map(canonical).collect();
        self
    }

    /// The tree's rows: under the title, and the filter's field and a gap
    /// while it's open.
    pub fn list(explorer: &Explorer, area: Rect) -> Rect {
        let list = list_area(area);
        if explorer.filter().is_none() {
            return list;
        }
        below(list, 2)
    }

    /// The filter's field, under the title and its gap (while it's open).
    pub fn filter_field(area: Rect) -> Rect {
        let list = list_area(area);
        Rect::new(
            area.x + 1.min(area.width),
            list.y,
            area.width.saturating_sub(2),
            1.min(list.height),
        )
    }

    /// Where the terminal cursor goes while the filter's field has the keys.
    pub fn filter_cursor(explorer: &Explorer, area: Rect) -> Option<Position> {
        let field = &explorer.filter()?.query;
        let rect = Self::filter_field(area);
        if rect.height == 0 || rect.width < 3 {
            return None;
        }
        let width = rect.width.saturating_sub(2);
        let scroll = super::find::field_scroll(field, width);
        let before: String = field
            .text()
            .chars()
            .skip(scroll)
            .take(field.cursor() - scroll)
            .collect();
        Some(Position::new(rect.x + 1 + before.width() as u16, rect.y))
    }

    /// Where the terminal cursor goes while the sidebar has focus: at the
    /// selected row's name.
    pub fn cursor_position(explorer: &Explorer, area: Rect) -> Option<Position> {
        let list = Self::list(explorer, area);
        let row = explorer.selected().checked_sub(explorer.scroll.get())?;
        let selected = explorer.selected_row()?;
        if row >= list.height as usize {
            return None;
        }
        let x = (list.x as usize + name_column(selected.depth)).min(list.right() as usize - 1);
        Some(Position::new(x as u16, list.y + row as u16))
    }
}

fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// The rows under the title and the gap under it (every view has one, so
/// what's under the title has room).
fn list_area(area: Rect) -> Rect {
    below(area, 2)
}

/// `area` without its first `rows` rows.
fn below(area: Rect, rows: u16) -> Rect {
    let rows = rows.min(area.height);
    Rect::new(area.x, area.y + rows, area.width, area.height - rows)
}

impl Widget for SidebarView<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width == 0 || area.height == 0 {
            return;
        }
        let theme = self.theme;
        buf.set_style(area, theme.get("ui.sidebar"));

        // The title: the project folder's name.
        let root = self.explorer.root();
        let name = root
            .file_name()
            .map(|n| n.to_string_lossy().to_uppercase())
            .unwrap_or_else(|| root.display().to_string());
        let title = truncate_end(&format!(" {name}"), area.width as usize);
        buf.set_string(area.x, area.y, title, theme.get("ui.sidebar.title"));

        if let Some(filter) = self.explorer.filter() {
            let field = Self::filter_field(area);
            let typing = self.focused && filter.typing();
            super::search::draw_field(buf, field, &filter.query, "Filter files", typing, theme);
            // How many matched (… while the files are still being listed),
            // at the title's end if there's room.
            if filter.active() {
                let count = filter.matches();
                let label = match (filter.loading(), filter.truncated()) {
                    (true, _) => "…".to_string(),
                    (false, true) => format!("{count}+ found "),
                    (false, false) => format!("{count} found "),
                };
                let x = area.right().saturating_sub(label.width() as u16);
                if x > area.x + name.width() as u16 + 2 {
                    buf.set_string(x, area.y, label, theme.get("ui.find.count"));
                }
            }
        }
        let list = Self::list(self.explorer, area);
        if list.height == 0 {
            return;
        }
        let rows = self.explorer.rows();
        if rows.is_empty() {
            let empty = match self.explorer.filter() {
                Some(filter) if filter.active() && filter.loading() => " Listing files…",
                Some(filter) if filter.active() => " No files match",
                _ => " (no files)",
            };
            buf.set_string(
                list.x,
                list.y,
                truncate_end(empty, list.width as usize),
                theme.get("ui.sidebar.empty"),
            );
            return;
        }
        let first = self.explorer.scroll_to_selected(list.height as usize);
        let width = list.width as usize;
        for (offset, (i, row)) in rows
            .iter()
            .enumerate()
            .skip(first)
            .take(list.height as usize)
            .enumerate()
        {
            let y = list.y + offset as u16;
            let line = Rect::new(list.x, y, list.width, 1);
            let is_current = self.current.as_deref() == Some(row.path.as_path());
            let modified = !row.is_dir && self.modified.contains(&row.path);
            // Codicon `lock`.
            let read_only = (!row.is_dir && self.read_only.contains(&row.path)).then_some(
                if self.icons.is_some() {
                    "\u{ea75}"
                } else {
                    "[RO]"
                },
            );

            let mut style = if row.is_dir {
                theme.get("ui.sidebar.folder")
            } else {
                theme.get("ui.sidebar.file")
            };
            let git = self.git.get(&row.path).copied();
            if let Some(letter) = git {
                style = style.patch(theme.get(git_scope(letter)));
            }
            if let Some(severity) = self.diagnostics.get(&row.path) {
                style = style.patch(theme.get(&format!("ui.sidebar.diagnostic.{}", severity.id())));
            }
            if is_current {
                style = style.patch(theme.get("ui.sidebar.current"));
            }
            if self.focused && i == self.explorer.selected() {
                buf.set_style(line, theme.get("ui.sidebar.selected"));
            }

            let indent = " ".repeat(1 + 2 * row.depth);
            // The folder marker, or with icons, the icon in its place.
            let (marker, marker_style) = match (self.icons, row.is_dir, row.open) {
                (Some(_), true, open) => (
                    format!(
                        "{} ",
                        if open {
                            icons::FOLDER_OPEN
                        } else {
                            icons::FOLDER
                        }
                    ),
                    theme.get("ui.sidebar.folder.icon"),
                ),
                (Some(languages), false, _) => {
                    let (glyph, color) = icons::for_file(&row.path, languages);
                    (format!("{glyph} "), theme.get("ui.sidebar").fg(color))
                }
                (None, true, true) => ("▾ ".into(), theme.get("ui.sidebar.marker")),
                (None, true, false) => ("▸ ".into(), theme.get("ui.sidebar.marker")),
                (None, false, _) => ("  ".into(), theme.get("ui.sidebar.marker")),
            };
            // Room for the name, keeping two columns each for the unsaved
            // mark and git's letter, and the read-only mark's width and a
            // space either side if that leaves the name any.
            let letter = git.filter(|_| !row.is_dir);
            let reserved = 2 * (usize::from(modified) + usize::from(letter.is_some()));
            let room = width.saturating_sub(name_column(row.depth) + reserved);
            let read_only = read_only.filter(|mark| room > mark.width() + 2);
            let room = room - read_only.map_or(0, |mark| mark.width() + 2);
            let x = buf
                .set_stringn(list.x, y, &indent, width, theme.get("ui.sidebar.marker"))
                .0;
            let room_for_marker = (list.x + list.width).saturating_sub(x) as usize;
            let x = buf
                .set_stringn(x, y, &marker, room_for_marker, marker_style)
                .0;
            if room > 0 {
                let name = truncate_end(&row.name, room);
                buf.set_stringn(x, y, &name, room, style);
                if let Some((start, end)) = row.matched {
                    highlight_match(buf, (x, y), &row.name, &name, (start, end), theme);
                }
            }
            // In the last-but-one column (git's letter, then the unsaved
            // mark before it), if the name gets any room.
            let mut mark_x = list.x + list.width;
            if let Some(letter) = letter.filter(|_| room > 0) {
                mark_x -= 2;
                buf.set_string(mark_x, y, letter.to_string(), theme.get(git_scope(letter)));
            }
            if modified && room > 0 {
                mark_x -= 2;
                buf.set_string(mark_x, y, "●", theme.get("ui.sidebar.modified"));
            }
            if let Some(mark) = read_only.filter(|_| room > 0) {
                mark_x -= mark.width() as u16 + 1;
                buf.set_string(mark_x, y, mark, theme.get("ui.sidebar.marker"));
            }
        }
    }
}

/// The filter's text in a row's name (`shown`, the name as it fitted),
/// highlighted from column `x`: as much of it as was shown.
fn highlight_match(
    buf: &mut Buffer,
    (x, y): (u16, u16),
    name: &str,
    shown: &str,
    (start, end): (usize, usize),
    theme: &Theme,
) {
    let chars: Vec<char> = shown.chars().collect();
    // A cut name ends in `…`, which isn't the name's.
    let whole = if shown == name {
        chars.len()
    } else {
        chars.len().saturating_sub(1)
    };
    let end = end.min(whole);
    if start >= end {
        return;
    }
    let before: String = chars[..start].iter().collect();
    let part: String = chars[start..end].iter().collect();
    let style = theme.get("ui.sidebar.search.match");
    // Over what's drawn: the name's colours, the match's on top.
    let x = x + before.width() as u16;
    for cx in x..x + part.width() as u16 {
        if let Some(cell) = buf.cell_mut((cx, y)) {
            cell.set_style(cell.style().patch(style));
        }
    }
}

/// The row of tabs at the top of the sidebar, when plugins add views:
/// the one shown highlighted.
pub struct SidebarTabs<'a> {
    titles: &'a [&'a str],
    shown: usize,
    focused: bool,
    theme: &'a Theme,
}

/// Where each tab is drawn in a row starting at `x`: its columns.
pub fn tab_spans(titles: &[&str], shown: usize, x: u16, width: u16) -> Vec<(u16, u16)> {
    let mut x = x + 1;
    tab_labels(titles, shown, width)
        .iter()
        .map(|label| {
            let width = label.width() as u16;
            let span = (x, x + width);
            x += width + 1;
            span
        })
        .collect()
}

/// Each tab's label (` Files `): all of each title if they fit in
/// `width`, else the shown one's in full and the others' first letters.
fn tab_labels(titles: &[&str], shown: usize, width: u16) -> Vec<String> {
    // A space, then each ` title ` and a space (the last one's spaces can
    // run off the edge).
    let full = titles
        .iter()
        .map(|t| t.width() + 3)
        .sum::<usize>()
        .saturating_sub(1);
    titles
        .iter()
        .enumerate()
        .map(|(i, title)| {
            if full <= width as usize || i == shown {
                format!(" {title} ")
            } else {
                let first: String = title.chars().take(1).collect();
                format!(" {first} ")
            }
        })
        .collect()
}

/// The rows of a sidebar view's list (under its title row).
pub fn list_rows(area: Rect) -> Rect {
    list_area(area)
}

impl<'a> SidebarTabs<'a> {
    pub fn new(titles: &'a [&'a str], shown: usize, focused: bool, theme: &'a Theme) -> Self {
        Self {
            titles,
            shown,
            focused,
            theme,
        }
    }
}

impl Widget for SidebarTabs<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width == 0 || area.height == 0 {
            return;
        }
        let theme = self.theme;
        buf.set_style(
            Rect::new(area.x, area.y, area.width, 1),
            theme.get("ui.sidebar.tabs"),
        );
        let mut x = area.x + 1;
        let labels = tab_labels(self.titles, self.shown, area.width);
        for (i, label) in labels.iter().enumerate() {
            let style = match (i == self.shown, self.focused) {
                (true, true) => theme.get("ui.sidebar.tab.active"),
                (true, false) => theme.get("ui.sidebar.tab.shown"),
                _ => theme.get("ui.sidebar.tab"),
            };
            if x >= area.right() {
                break;
            }
            let room = (area.right() - x) as usize;
            x = buf.set_stringn(x, area.y, label, room, style).0 + 1;
        }
    }
}

/// A plugin's view: its title, then its lines, the selected one
/// highlighted while the sidebar has focus.
pub struct PluginViewWidget<'a> {
    view: &'a PluginView,
    focused: bool,
    theme: &'a Theme,
}

impl<'a> PluginViewWidget<'a> {
    pub fn new(view: &'a PluginView, focused: bool, theme: &'a Theme) -> Self {
        Self {
            view,
            focused,
            theme,
        }
    }

    /// Where the terminal cursor goes while the sidebar has focus: the
    /// start of the selected line.
    pub fn cursor_position(view: &PluginView, area: Rect) -> Option<Position> {
        let list = list_area(area);
        let row = view.selected()?.checked_sub(view.scroll.get())?;
        (row < list.height as usize && list.width > 1)
            .then(|| Position::new(list.x + 1, list.y + row as u16))
    }
}

impl Widget for PluginViewWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width == 0 || area.height == 0 {
            return;
        }
        let theme = self.theme;
        let base = theme.get("ui.sidebar");
        buf.set_style(area, base);
        let title = truncate_end(
            &format!(" {}", self.view.spec.title.to_uppercase()),
            area.width as usize,
        );
        buf.set_string(area.x, area.y, title, theme.get("ui.sidebar.title"));

        let list = list_area(area);
        if list.height == 0 {
            return;
        }
        if self.view.lines.is_empty() {
            buf.set_string(
                list.x,
                list.y,
                truncate_end(" (nothing here)", list.width as usize),
                theme.get("ui.sidebar.empty"),
            );
            return;
        }
        // One line of one span is a message ("No symbols yet..."): wrapped,
        // rather than cut at the sidebar's edge.
        if let [line] = self.view.lines.as_slice()
            && let [span] = line.as_slice()
        {
            let style = span.style.as_deref().map_or(base, |scope| theme.get(scope));
            let width = list.width.saturating_sub(2).max(1) as usize;
            for (row, text) in wrap_words(&span.text, width)
                .iter()
                .take(list.height as usize)
                .enumerate()
            {
                buf.set_stringn(list.x + 1, list.y + row as u16, text, width, style);
            }
            return;
        }
        let first = self.view.first_shown(list.height as usize);
        let width = list.width.saturating_sub(1) as usize;
        for (row, (index, line)) in self
            .view
            .lines
            .iter()
            .enumerate()
            .skip(first)
            .take(list.height as usize)
            .enumerate()
        {
            let y = list.y + row as u16;
            let line_style = if self.focused && self.view.selected() == Some(index) {
                let selected = base.patch(theme.get("ui.sidebar.selected"));
                buf.set_style(Rect::new(list.x, y, list.width, 1), selected);
                selected
            } else {
                base
            };
            let mut x = list.x + 1;
            let mut room = width;
            for span in line {
                if room == 0 {
                    break;
                }
                let style = match &span.style {
                    Some(scope) => line_style.patch(theme.get(scope)),
                    None => line_style,
                };
                let text = truncate_end(&span.text, room);
                let next = buf.set_stringn(x, y, &text, room, style).0;
                room = room.saturating_sub((next - x) as usize);
                x = next;
            }
        }
    }
}

/// `text` in lines of at most `width` columns, broken between words (a
/// word wider than that is cut).
fn wrap_words(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.width() + 1 + word.width() > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines.into_iter().map(|l| truncate_end(&l, width)).collect()
}

/// The Source Control view: what's staged, what's changed, and the keys.
///
/// ```text
///  SOURCE CONTROL      ⎇ main
///
///  STAGED (1)
///    M main.rs  src
///  CHANGES (2)
///    M app.rs  src/app
///    U notes.md
///
///  s stage  u unstage  x discard  c commit
/// ```
pub struct GitViewWidget<'a> {
    editor: &'a crate::editor::Editor,
    focused: bool,
    theme: &'a Theme,
}

impl<'a> GitViewWidget<'a> {
    pub fn new(editor: &'a crate::editor::Editor, focused: bool, theme: &'a Theme) -> Self {
        Self {
            editor,
            focused,
            theme,
        }
    }

    /// The rows of its list (the keys' hint rows, and a gap above them,
    /// left out).
    pub fn list(area: Rect) -> Rect {
        let list = list_area(area);
        let hint = if list.height > 6 { 3 } else { 0 };
        Rect::new(list.x, list.y, list.width, list.height - hint)
    }
}

impl Widget for GitViewWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        use crate::editor::GitRow;
        if area.width == 0 || area.height == 0 {
            return;
        }
        let theme = self.theme;
        let base = theme.get("ui.sidebar");
        buf.set_style(area, base);
        let width = area.width as usize;
        buf.set_string(
            area.x,
            area.y,
            truncate_end(" SOURCE CONTROL", width),
            theme.get("ui.sidebar.title"),
        );
        if let Some(branch) = self.editor.git_branch() {
            let text = format!("⎇ {branch} ");
            let w = text.width();
            if 16 + w < width {
                buf.set_string(
                    area.right() - w as u16,
                    area.y,
                    text,
                    theme.get("ui.sidebar.git.branch"),
                );
            }
        }
        let list = Self::list(area);
        if list.height == 0 {
            return;
        }
        let empty = |buf: &mut Buffer, text: &str| {
            buf.set_string(
                list.x,
                list.y,
                truncate_end(text, width),
                theme.get("ui.sidebar.empty"),
            );
        };
        if self.editor.git_status().is_none() {
            empty(buf, " Not in a git repository");
            return;
        }
        let rows = self.editor.git_rows();
        if rows.is_empty() {
            empty(buf, " No changes");
        }
        let first = self.editor.git_first_shown(list.height as usize);
        for (offset, (index, row)) in rows
            .iter()
            .enumerate()
            .skip(first)
            .take(list.height as usize)
            .enumerate()
        {
            let y = list.y + offset as u16;
            let line_style = if self.focused && index == self.editor.git_selected() {
                let selected = base.patch(theme.get("ui.sidebar.selected"));
                buf.set_style(Rect::new(list.x, y, list.width, 1), selected);
                selected
            } else {
                base
            };
            match row {
                GitRow::Header(text) => {
                    let text = truncate_end(&format!(" {}", text.to_uppercase()), width);
                    buf.set_string(
                        list.x,
                        y,
                        text,
                        line_style.patch(theme.get("ui.sidebar.git.header")),
                    );
                }
                GitRow::File { file, staged } => {
                    let letter = if *staged { file.staged } else { file.unstaged }.unwrap_or(' ');
                    let x = buf
                        .set_stringn(
                            list.x + 2,
                            y,
                            letter.to_string(),
                            width.saturating_sub(2),
                            line_style.patch(theme.get(git_scope(letter))),
                        )
                        .0;
                    let (dir, name) = match file.path.rsplit_once('/') {
                        Some((dir, name)) => (dir, name),
                        None => ("", file.path.as_str()),
                    };
                    let room = width.saturating_sub(5);
                    let x = buf
                        .set_stringn(
                            x + 1,
                            y,
                            truncate_end(name, room),
                            room,
                            line_style.patch(theme.get("ui.sidebar.file")),
                        )
                        .0;
                    let used = (x - list.x) as usize;
                    if !dir.is_empty() && used + 3 < width {
                        let room = width - used - 2;
                        buf.set_stringn(
                            x + 2,
                            y,
                            truncate_end(dir, room),
                            room,
                            line_style.patch(theme.get("ui.sidebar.marker")),
                        );
                    }
                }
            }
        }
        // The keys, at the bottom, over two lines (so they fit at the
        // sidebar's usual width).
        let list_full = list_area(area);
        if list_full.height > 6 {
            let style = theme.get("ui.sidebar.empty");
            for (i, hint) in [" s stage  u unstage", " x discard  c commit"]
                .iter()
                .enumerate()
            {
                let y = list_full.bottom() - 2 + i as u16;
                buf.set_string(list.x, y, truncate_end(hint, width), style);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("demo");
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src/main.rs"), "").unwrap();
        fs::write(root.join("a-rather-long-file-name.txt"), "").unwrap();
        dir
    }

    fn render(view: SidebarView, width: u16, height: u16) -> (Vec<String>, Buffer) {
        let area = Rect::new(0, 0, width, height);
        let mut buf = Buffer::empty(area);
        view.render(area, &mut buf);
        let rows = (0..height)
            .map(|y| (0..width).map(|x| buf[(x, y)].symbol()).collect())
            .collect();
        (rows, buf)
    }

    #[test]
    fn draws_the_title_and_the_tree_indented() {
        let dir = project();
        let root = dir.path().join("demo");
        let mut tree = Explorer::new(&root);
        tree.reveal(&root.join("src/main.rs"));
        let theme = Theme::default();
        let (rows, _) = render(SidebarView::new(&tree, &theme), 20, 6);
        assert_eq!(
            rows,
            [
                " DEMO               ",
                "                    ",
                " ▾ src              ",
                "     main.rs        ",
                "   a-rather-long-fi…",
                "                    ",
            ]
        );
    }

    #[test]
    fn marks_unsaved_files_and_highlights_the_selection_when_focused() {
        let dir = project();
        let root = dir.path().join("demo");
        let mut tree = Explorer::new(&root);
        tree.reveal(&root.join("src/main.rs"));
        let theme = crate::config::Config::default().theme;
        let main = root.join("src/main.rs");
        let view = SidebarView::new(&tree, &theme)
            .focused(true)
            .modified([main.as_path()]);
        let (rows, buf) = render(view, 20, 5);
        assert_eq!(rows[3], "     main.rs      ● ");
        let selected = theme.get("ui.sidebar.selected").bg;
        assert!(selected.is_some());
        assert_eq!(buf[(0, 3)].bg, selected.unwrap(), "the whole row");
        assert_ne!(buf[(0, 2)].bg, selected.unwrap());

        let position = SidebarView::cursor_position(&tree, Rect::new(0, 0, 20, 5));
        assert_eq!(position, Some(Position::new(5, 3)), "at the name");
    }

    #[test]
    fn marks_read_only_files_before_the_unsaved_mark() {
        let dir = project();
        let root = dir.path().join("demo");
        let mut tree = Explorer::new(&root);
        tree.reveal(&root.join("src/main.rs"));
        let theme = crate::config::Config::default().theme;
        let main = root.join("src/main.rs");
        let view = SidebarView::new(&tree, &theme).read_only([main.as_path()]);
        let (rows, _) = render(view, 20, 5);
        assert_eq!(rows[3], "     main.rs   [RO] ");
        let view = SidebarView::new(&tree, &theme)
            .read_only([main.as_path()])
            .modified([main.as_path()]);
        let (rows, _) = render(view, 20, 5);
        assert_eq!(rows[3], "     main.rs [RO] ● ");
        // Too narrow for the name and the mark: the name wins.
        let view = SidebarView::new(&tree, &theme).read_only([main.as_path()]);
        let (rows, _) = render(view, 10, 5);
        assert_eq!(rows[3], "     main…");
        let (rows, _) = render(
            SidebarView::new(&tree, &theme).read_only([main.as_path()]),
            13,
            5,
        );
        assert_eq!(rows[3], "     m… [RO] ");
    }

    #[test]
    fn plugin_views_draw_their_title_lines_and_tabs() {
        use crate::editor::popup::PopupSpan;
        use crate::editor::sidebar_views::ViewSpec;
        let mut editor = crate::editor::Editor::default();
        editor.add_sidebar_views(vec![ViewSpec {
            name: "todos".into(),
            title: "Todos".into(),
            ..ViewSpec::default()
        }]);
        editor.open_sidebar_view("todos").unwrap();
        let line = |text: &str, style: Option<&str>| {
            vec![PopupSpan {
                text: text.into(),
                style: style.map(String::from),
            }]
        };
        editor.set_plugin_view_lines(
            "todos",
            vec![line("first", None), line("second", Some("keyword"))],
        );
        editor.sidebar_move(1);
        let theme = crate::config::Config::default().theme;
        let view = editor.plugin_view().unwrap();

        let area = Rect::new(0, 0, 20, 5);
        let mut buf = Buffer::empty(area);
        PluginViewWidget::new(view, true, &theme).render(area, &mut buf);
        let row = |y: u16| -> String { (0..20).map(|x| buf[(x, y)].symbol()).collect() };
        assert_eq!(row(0).trim_end(), " TODOS");
        assert_eq!(row(1).trim_end(), "", "a gap under the title");
        assert_eq!(row(2).trim_end(), " first", "level with the title");
        assert_eq!(row(3).trim_end(), " second");
        assert_eq!(buf[(0, 3)].bg, theme.get("ui.sidebar.selected").bg.unwrap());
        assert_eq!(buf[(2, 3)].fg, theme.get("keyword").fg.unwrap());
        assert_eq!(
            PluginViewWidget::cursor_position(view, area),
            Some(Position::new(1, 3))
        );

        let (titles, shown) = editor.sidebar_tabs();
        let mut buf = Buffer::empty(Rect::new(0, 0, 30, 1));
        SidebarTabs::new(&titles, shown, true, &theme).render(Rect::new(0, 0, 30, 1), &mut buf);
        let tabs: String = (0..30).map(|x| buf[(x, 0)].symbol()).collect();
        assert_eq!(tabs.trim_end(), "  Files   Search   Git   Todos");
        assert_eq!(
            buf[(26, 0)].fg,
            theme.get("ui.sidebar.tab.active").fg.unwrap()
        );
    }

    #[test]
    fn a_views_one_message_is_wrapped() {
        use crate::editor::popup::PopupSpan;
        use crate::editor::sidebar_views::ViewSpec;
        let mut editor = crate::editor::Editor::default();
        editor.add_sidebar_views(vec![ViewSpec {
            name: "notes".into(),
            title: "Notes".into(),
            ..ViewSpec::default()
        }]);
        editor.open_sidebar_view("notes").unwrap();
        editor.set_plugin_view_lines(
            "notes",
            vec![vec![PopupSpan {
                text: "No symbols yet (they come from a language server)".into(),
                style: Some("ui.sidebar.empty".into()),
            }]],
        );
        let theme = crate::config::Config::default().theme;
        let area = Rect::new(0, 0, 24, 6);
        let mut buf = Buffer::empty(area);
        PluginViewWidget::new(editor.plugin_view().unwrap(), false, &theme).render(area, &mut buf);
        let row = |y: u16| -> String { (0..24).map(|x| buf[(x, y)].symbol()).collect() };
        assert_eq!(
            (2..5)
                .map(|y| row(y).trim_end().to_string())
                .collect::<Vec<_>>(),
            [" No symbols yet (they", " come from a language", " server)"]
        );
    }

    #[test]
    fn git_letters_and_colours_in_the_tree() {
        let dir = project();
        let root = std::fs::canonicalize(dir.path().join("demo")).unwrap();
        let mut tree = Explorer::new(&root);
        tree.reveal(&root.join("src/main.rs"));
        let theme = crate::config::Config::default().theme;
        let marks = HashMap::from([
            (root.join("src/main.rs"), 'M'),
            (root.join("src"), '•'),
            (root.join("a-rather-long-file-name.txt"), 'U'),
        ]);
        let view = SidebarView::new(&tree, &theme).git(marks);
        let (rows, buf) = render(view, 20, 5);
        assert_eq!(rows[3], "     main.rs      M ");
        assert_eq!(
            buf[(18, 3)].fg,
            theme.get("ui.sidebar.git.modified").fg.unwrap()
        );
        assert_eq!(
            buf[(5, 3)].fg,
            theme.get("ui.sidebar.git.modified").fg.unwrap(),
            "the name too"
        );
        assert_eq!(
            buf[(3, 2)].fg,
            theme.get("ui.sidebar.git.folder").fg.unwrap(),
            "src has changes"
        );
        assert!(rows[4].ends_with("U "), "{rows:?}");
    }

    #[test]
    fn errors_and_warnings_colour_files_and_their_folders() {
        let dir = project();
        let root = std::fs::canonicalize(dir.path().join("demo")).unwrap();
        let mut tree = Explorer::new(&root);
        tree.reveal(&root.join("src/main.rs"));
        let theme = crate::config::Config::default().theme;
        let files = HashMap::from([
            (root.join("src/main.rs"), Severity::Warning),
            (root.join("src/other.rs"), Severity::Error),
            (root.join("a-rather-long-file-name.txt"), Severity::Warning),
            (dir.path().join("elsewhere.rs"), Severity::Error),
        ]);
        let view = SidebarView::new(&tree, &theme)
            .git(HashMap::from([(root.join("src/main.rs"), 'M')]))
            .diagnostics(files);
        let (rows, buf) = render(view, 20, 5);
        let fg = |scope: &str| theme.get(scope).fg.unwrap();
        assert_eq!(
            buf[(3, 2)].fg,
            fg("ui.sidebar.diagnostic.error"),
            "src: the worst"
        );
        assert_eq!(
            buf[(5, 3)].fg,
            fg("ui.sidebar.diagnostic.warning"),
            "over git's colour"
        );
        assert_eq!(rows[3], "     main.rs      M ", "git's letter stays");
        assert_eq!(buf[(18, 3)].fg, fg("ui.sidebar.git.modified"));
        assert_eq!(buf[(3, 4)].fg, fg("ui.sidebar.diagnostic.warning"));
    }

    #[test]
    fn scrolls_to_keep_the_selection_in_view() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..10 {
            fs::write(dir.path().join(format!("f{i}.txt")), "").unwrap();
        }
        let mut tree = Explorer::new(dir.path());
        tree.move_by(8);
        let theme = Theme::default();
        let (rows, _) = render(SidebarView::new(&tree, &theme).focused(true), 12, 4);
        assert_eq!(rows[3].trim(), "f8.txt", "{rows:#?}");
        assert_eq!(
            SidebarView::cursor_position(&tree, Rect::new(0, 0, 12, 4)),
            Some(Position::new(3, 3))
        );
    }
}
