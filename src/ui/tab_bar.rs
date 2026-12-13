//! The tab bar (`tab-bar`): along the top of each window, a tab for each
//! buffer opened in it, as VS Code's editor groups. The one it shows is
//! highlighted (marked `▎` in the active window); `●` marks unsaved
//! changes, `×` closes, and `[RO]` (a lock with Nerd Font icons) follows
//! the name of a file you may not write. With more tabs than fit, it scrolls so the shown
//! one shows.
//!
//! ```text
//!  ▎ main.rs × │  lib.rs ● │  Cargo.toml × │
//! ```

use std::collections::HashMap;
use std::path::Path;

use ratatui::{buffer::Buffer, layout::Rect, widgets::Widget};
use unicode_width::UnicodeWidthStr;

use super::screen_map::{ScreenMap, Target};
use crate::config::{Icons, Theme};
use crate::editor::{DocumentId, Editor, WindowId};

/// One tab: its buffer, label and width.
struct Tab {
    id: DocumentId,
    icon: Option<(String, ratatui::style::Color)>,
    label: String,
    /// `[RO]` or the lock icon, for a file you may not write.
    read_only: Option<&'static str>,
    modified: bool,
    /// The one the window shows.
    active: bool,
    /// ...in the active window.
    focused: bool,
}

impl Tab {
    /// `▎` (or a space), the icon and a space, the label, any ` [RO]`,
    /// ` ●`/` ×`, a space and the `│` after it.
    fn width(&self) -> u16 {
        let icon = self.icon.as_ref().map_or(0, |(g, _)| g.width() + 1);
        let read_only = self.read_only.map_or(0, |mark| mark.width() + 1);
        (1 + 1 + icon + self.label.width() + read_only + 2 + 1 + 1) as u16
    }
}

fn tabs(editor: &Editor, window: WindowId) -> Vec<Tab> {
    let all = editor.buffers();
    let shown = editor
        .window_view(window)
        .map(|(document, _)| document.id());
    let buffers: Vec<_> = editor
        .window_tabs(window)
        .into_iter()
        .filter_map(|id| all.iter().find(|b| b.id == id).cloned())
        .collect();
    let base = |name: &str| {
        Path::new(name)
            .file_name()
            .map_or_else(|| name.to_string(), |n| n.to_string_lossy().into_owned())
    };
    // Two buffers with the same file name show their folders too.
    let mut counts: HashMap<String, usize> = HashMap::new();
    for buffer in &buffers {
        *counts.entry(base(&buffer.name)).or_default() += 1;
    }
    let shown_active = editor.settings().is_none() && editor.keybindings().is_none();
    let focused = window == editor.windows().active() && shown_active;
    buffers
        .iter()
        .map(|buffer| {
            let name = base(&buffer.name);
            let label = if counts[&name] > 1 {
                let parent = Path::new(&buffer.name)
                    .parent()
                    .and_then(Path::file_name)
                    .map(|p| p.to_string_lossy().into_owned());
                match parent {
                    Some(parent) => format!("{parent}/{name}"),
                    None => name,
                }
            } else {
                name
            };
            let nerd = editor.options.icons == Icons::Nerd;
            let icon =
                nerd.then(|| super::icons::for_file(Path::new(&buffer.name), &editor.languages));
            // Codicon `lock`.
            let read_only = buffer
                .read_only
                .then_some(if nerd { "\u{ea75}" } else { "[RO]" });
            Tab {
                id: buffer.id,
                icon,
                label,
                read_only,
                modified: buffer.modified,
                active: Some(buffer.id) == shown && shown_active,
                focused,
            }
        })
        .collect()
}

/// The first tab to draw in `width` columns, so the active one fits.
fn first_shown(tabs: &[Tab], width: u16) -> usize {
    let Some(active) = tabs.iter().position(|t| t.active) else {
        return 0;
    };
    let mut first = 0;
    while first < active && tabs[first..=active].iter().map(Tab::width).sum::<u16>() > width {
        first += 1;
    }
    first
}

pub struct TabBar<'a> {
    editor: &'a Editor,
    theme: &'a Theme,
    window: WindowId,
}

impl<'a> TabBar<'a> {
    pub fn new(editor: &'a Editor, theme: &'a Theme, window: WindowId) -> Self {
        Self {
            editor,
            theme,
            window,
        }
    }

    /// Records window `window`'s tab row `row` and its tabs, for the mouse.
    pub fn record(editor: &Editor, row: Rect, window: WindowId, map: &mut ScreenMap) {
        map.add(row, Target::TabBar(window));
        let tabs = tabs(editor, window);
        let mut x = row.x;
        for tab in &tabs[first_shown(&tabs, row.width)..] {
            let width = tab.width();
            if x + width > row.right() {
                break;
            }
            let (document, y) = (tab.id, row.y);
            let tab = |close| Target::Tab {
                window,
                document,
                close,
            };
            map.add(Rect::new(x, y, width, 1), tab(false));
            // The `×` (or `●`) is three columns before the end.
            map.add(Rect::new(x + width - 3, y, 1, 1), tab(true));
            x += width;
        }
    }
}

impl Widget for TabBar<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let theme = self.theme;
        buf.set_style(area, theme.get("ui.tabbar"));
        let tabs = tabs(self.editor, self.window);
        let mut x = area.x;
        for tab in &tabs[first_shown(&tabs, area.width)..] {
            let width = tab.width();
            if x + width > area.right() {
                // There are more: say so at the end.
                if x < area.right() {
                    buf.set_string(area.right() - 1, area.y, "…", theme.get("ui.tabbar.tab"));
                }
                break;
            }
            let style = if tab.active {
                theme.get("ui.tabbar.active")
            } else {
                theme.get("ui.tabbar.tab")
            };
            buf.set_style(Rect::new(x, area.y, width - 1, 1), style);
            if tab.active && tab.focused {
                buf.set_string(x, area.y, "▎", style.patch(theme.get("ui.tabbar.marker")));
            }
            let mut at = x + 2;
            if let Some((glyph, color)) = &tab.icon {
                buf.set_string(at, area.y, glyph, style.fg(*color));
                at += glyph.width() as u16 + 1;
            }
            buf.set_string(at, area.y, &tab.label, style);
            at += tab.label.width() as u16 + 1;
            if let Some(mark) = tab.read_only {
                buf.set_string(at, area.y, mark, style.patch(theme.get("ui.tabbar.close")));
                at += mark.width() as u16 + 1;
            }
            let (mark, mark_style) = if tab.modified {
                ("●", style.patch(theme.get("ui.tabbar.modified")))
            } else {
                ("×", style.patch(theme.get("ui.tabbar.close")))
            };
            buf.set_string(at, area.y, mark, mark_style);
            buf.set_string(x + width - 1, area.y, "│", theme.get("ui.tabbar.border"));
            x += width;
        }
    }
}
