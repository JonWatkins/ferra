//! The file tree in the sidebar (the explorer): the project folder's files
//! and folders, folders opened and closed in place, as in VS Code's.
//!
//! Folders are listed as they're opened (`files::list_dir`: `.gitignore`d
//! files left out, as in the file picker) and kept until `refresh`. The
//! rows shown are the open folders' contents, depth first.
//!
//! `editor/explorer.rs` holds the file tree: the root (the starting folder,
//! canonicalised), the set of open folders, each folder's listing (from
//! `files::list_dir`, cached until `refresh`) and the rows, rebuilt depth first
//! from the open folders whenever one opens or closes, keeping the selected
//! path selected. `reveal` opens the folders down to a file (how `<Space>e`
//! starts at the current file), and a save calls `saw_file`, which lists the
//! file's folder again if the file is new to it. While the tree is shown it
//! follows buffer switches (`Editor::follow_in_tree`, one of the app's
//! sources; off with `tree-follows-buffer = false`): a different active
//! buffer is revealed, focus left alone.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::tree_filter::TreeFilter;
use crate::files::{DirEntry, RACY_WINDOW, list_dir};

/// One row of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeRow {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    /// How deep in the tree (0: in the root folder).
    pub depth: usize,
    /// For a folder: whether it's open.
    pub open: bool,
    /// While the tree's filtered: where in the name the filter's text is
    /// (chars).
    pub matched: Option<(usize, usize)>,
}

/// What choosing a row does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeAction {
    /// A folder was opened or closed.
    Toggled,
    /// A file to open in the editor.
    Open(PathBuf),
    Nothing,
}

#[derive(Debug, Clone, Default)]
pub struct Explorer {
    root: PathBuf,
    open: HashSet<PathBuf>,
    listings: HashMap<PathBuf, Vec<DirEntry>>,
    /// Each listed folder's modified time when it was listed: a file made,
    /// deleted or renamed in it (by the agent, a command, git) changes it.
    stamps: HashMap<PathBuf, DirStamp>,
    rows: Vec<TreeRow>,
    selected: usize,
    /// Filtering by typing (`editor/tree_filter.rs`), while it's open.
    pub(super) filter: Option<TreeFilter>,
    /// The first row shown (the view scrolls to keep the selected one in
    /// sight as it draws).
    pub scroll: std::cell::Cell<usize>,
}

impl Explorer {
    /// The tree of `root`, with its contents listed.
    pub fn new(root: &Path) -> Self {
        let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        let mut explorer = Self {
            open: HashSet::from([root.clone()]),
            root,
            ..Self::default()
        };
        explorer.rebuild();
        explorer
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn rows(&self) -> &[TreeRow] {
        &self.rows
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn selected_row(&self) -> Option<&TreeRow> {
        self.rows.get(self.selected)
    }

    /// The filter, while it's open.
    pub fn filter(&self) -> Option<&TreeFilter> {
        self.filter.as_ref()
    }

    pub(super) fn filter_mut(&mut self) -> Option<&mut TreeFilter> {
        self.filter.as_mut()
    }

    /// Whether the rows are the filter's (it has text).
    pub fn filtering(&self) -> bool {
        self.filter.as_ref().is_some_and(TreeFilter::active)
    }

    /// The filter's text changed: its rows, the first that matched selected.
    pub(super) fn filter_changed(&mut self) {
        self.rebuild();
        self.selected = self
            .rows
            .iter()
            .position(|r| r.matched.is_some())
            .unwrap_or(0);
        self.scroll.set(0);
    }

    /// More of the project's files arrived for the filter: its rows again,
    /// the selection kept (or the first match, if there was none).
    pub(super) fn filter_listed_more(&mut self) {
        let had = self.selected_row().is_some();
        self.rebuild();
        if !had && self.filtering() {
            self.filter_changed();
        }
    }

    /// The filter gone: the whole tree, the selected path selected (the
    /// folders down to it opened).
    pub(super) fn close_filter(&mut self) {
        let selected = self.selected_row().map(|r| r.path.clone());
        if self.filter.take().is_none() {
            return;
        }
        self.rebuild();
        if let Some(path) = selected {
            self.reveal(&path);
        }
    }

    fn listing(&mut self, dir: &Path) -> Vec<DirEntry> {
        if !self.listings.contains_key(dir) {
            self.stamps.insert(dir.to_path_buf(), DirStamp::now(dir));
        }
        self.listings
            .entry(dir.to_path_buf())
            .or_insert_with(|| list_dir(dir))
            .clone()
    }

    /// The folders listed, whose contents are shown.
    pub fn listed(&self) -> impl Iterator<Item = &Path> {
        self.stamps.keys().map(PathBuf::as_path)
    }

    /// Lists again the folders whose contents changed on disk since they
    /// were listed. Returns whether any had.
    pub fn refresh_if_changed(&mut self) -> bool {
        let mut changed = Vec::new();
        for (dir, stamp) in &mut self.stamps {
            if modified(dir) != stamp.modified {
                changed.push(dir.clone());
            } else if stamp.is_racy() {
                // A change in the tick the folder was listed in leaves its
                // modified time as it was: only its contents tell.
                if self.listings.get(dir) != Some(&list_dir(dir)) {
                    changed.push(dir.clone());
                } else {
                    *stamp = DirStamp::now(dir);
                }
            }
        }
        if changed.is_empty() {
            return false;
        }
        if let Some(filter) = self.filter.as_mut() {
            filter.mark_stale();
        }
        for dir in &changed {
            self.listings.remove(dir);
            self.stamps.remove(dir);
        }
        self.open.retain(|p| p.is_dir());
        self.rebuild();
        true
    }

    /// Lists the rows again from the open folders, keeping the selected path
    /// selected if it's still there.
    fn rebuild(&mut self) {
        let selected = self.selected_row().map(|r| r.path.clone());
        let root = self.root.clone();
        self.rows = match self.filter.as_mut().filter(|f| f.active()) {
            Some(filter) => filter.rows(&root),
            None => {
                let mut rows = Vec::new();
                self.add_rows(&root, 0, &mut rows);
                rows
            }
        };
        if let Some(path) = selected {
            self.select_path(&path);
        }
        self.selected = self.selected.min(self.rows.len().saturating_sub(1));
    }

    fn add_rows(&mut self, dir: &Path, depth: usize, rows: &mut Vec<TreeRow>) {
        for entry in self.listing(dir) {
            let open = entry.is_dir && self.open.contains(&entry.path);
            rows.push(TreeRow {
                path: entry.path.clone(),
                name: entry.name.clone(),
                is_dir: entry.is_dir,
                depth,
                open,
                matched: None,
            });
            if open {
                self.add_rows(&entry.path, depth + 1, rows);
            }
        }
    }

    /// Selects the row for `path`, if it's shown. Returns whether it is.
    fn select_path(&mut self, path: &Path) -> bool {
        match self.rows.iter().position(|r| r.path == path) {
            Some(i) => {
                self.selected = i;
                true
            }
            None => false,
        }
    }

    /// Moves the selection `delta` rows, stopping at the ends.
    pub fn move_by(&mut self, delta: isize) {
        let last = self.rows.len().saturating_sub(1) as isize;
        self.selected = (self.selected as isize + delta).clamp(0, last.max(0)) as usize;
    }

    pub fn select_first(&mut self) {
        self.selected = 0;
    }

    /// Selects row `index` (clamped to the rows there are).
    pub fn select(&mut self, index: usize) {
        self.selected = index.min(self.rows.len().saturating_sub(1));
    }

    pub fn select_last(&mut self) {
        self.selected = self.rows.len().saturating_sub(1);
    }

    /// Whether `row` (a folder) has rows under it while filtering: one that
    /// only matched itself doesn't.
    fn filtered_folder_is_empty(&self, row: &TreeRow) -> bool {
        let filter = self.filter.as_ref().expect("filtering");
        !row.open && !filter.closed().contains(&row.path)
    }

    /// Opens (`open`) or closes a folder while filtering. A folder with
    /// nothing under it shown is opened in the whole tree instead, the
    /// filter gone (as choosing it in VS Code's filtered tree does).
    fn filtered_folder(&mut self, row: &TreeRow, open: bool) {
        if open && self.filtered_folder_is_empty(row) {
            self.close_filter();
            self.open.insert(row.path.clone());
            self.rebuild();
            self.select_path(&row.path);
            return;
        }
        let closed = self.filter.as_mut().expect("filtering").closed_mut();
        if open {
            closed.remove(&row.path);
        } else {
            closed.insert(row.path.clone());
        }
        self.rebuild();
    }

    /// Enter / `l`: opens or closes the selected folder, or gives the file
    /// to open.
    pub fn choose(&mut self) -> TreeAction {
        let Some(row) = self.selected_row().cloned() else {
            return TreeAction::Nothing;
        };
        if !row.is_dir {
            return TreeAction::Open(row.path);
        }
        if self.filtering() {
            self.filtered_folder(&row, !row.open);
            return TreeAction::Toggled;
        }
        if !self.open.remove(&row.path) {
            self.open.insert(row.path);
        }
        self.rebuild();
        TreeAction::Toggled
    }

    /// `l` / `→` on a folder: opens it (or, if it's open, goes into it).
    /// On a file: gives it to open.
    pub fn expand(&mut self) -> TreeAction {
        let Some(row) = self.selected_row().cloned() else {
            return TreeAction::Nothing;
        };
        if !row.is_dir {
            return TreeAction::Open(row.path);
        }
        if row.open {
            // Into it, if it has anything.
            if self
                .rows
                .get(self.selected + 1)
                .is_some_and(|r| r.depth > row.depth)
            {
                self.selected += 1;
            }
        } else if self.filtering() {
            self.filtered_folder(&row, true);
        } else {
            self.open.insert(row.path);
            self.rebuild();
        }
        TreeAction::Toggled
    }

    /// `h` / `←`: closes the selected folder if it's open, else goes to the
    /// folder it's in.
    pub fn collapse(&mut self) {
        let Some(row) = self.selected_row().cloned() else {
            return;
        };
        if row.is_dir && row.open && self.filtering() {
            self.filtered_folder(&row, false);
        } else if row.is_dir && row.open {
            self.open.remove(&row.path);
            self.rebuild();
        } else if let Some(parent) = row.path.parent() {
            self.select_path(parent);
        }
    }

    /// Closes every folder.
    pub fn collapse_all(&mut self) {
        if let Some(filter) = self.filter.as_mut().filter(|f| f.active()) {
            let folders = self
                .rows
                .iter()
                .filter(|r| r.is_dir)
                .map(|r| r.path.clone());
            filter.closed_mut().extend(folders);
            self.selected = 0;
            self.rebuild();
            return;
        }
        self.open.retain(|p| *p == self.root);
        self.selected = 0;
        self.rebuild();
    }

    /// Opens the folders down to `path` (a file in the tree) and selects it.
    /// Returns whether it's in the tree (under the root, not ignored).
    pub fn reveal(&mut self, path: &Path) -> bool {
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if !path.starts_with(&self.root) {
            return false;
        }
        // Filtered, it's selected if it's shown; no folders open.
        if self.filtering() {
            return self.select_path(&path);
        }
        let mut changed = false;
        for ancestor in path.ancestors().skip(1) {
            if !ancestor.starts_with(&self.root) {
                break;
            }
            changed |= self.open.insert(ancestor.to_path_buf());
        }
        if changed {
            self.rebuild();
        }
        self.select_path(&path)
    }

    /// Lists the open folders again from disk (`R`, and after file changes).
    pub fn refresh(&mut self) {
        if let Some(filter) = self.filter.as_mut() {
            filter.mark_stale();
        }
        self.listings.clear();
        self.stamps.clear();
        self.open.retain(|p| p.is_dir());
        self.rebuild();
    }

    /// A file was written: lists its folder again if it's open and the file
    /// is new to it.
    pub fn saw_file(&mut self, path: &Path) {
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let Some(dir) = path.parent() else { return };
        let known = self
            .listings
            .get(dir)
            .is_none_or(|entries| entries.iter().any(|e| e.path == path));
        if !known {
            self.listings.remove(dir);
            self.stamps.remove(dir);
            self.rebuild();
        }
    }

    /// The first row to show in a view `height` rows tall, scrolled (and
    /// remembered) so the selected row is in it.
    pub fn scroll_to_selected(&self, height: usize) -> usize {
        let mut scroll = self.scroll.get();
        if height > 0 {
            if self.selected < scroll {
                scroll = self.selected;
            } else if self.selected >= scroll + height {
                scroll = self.selected + 1 - height;
            }
        }
        scroll = scroll.min(self.rows.len().saturating_sub(height.max(1)));
        self.scroll.set(scroll);
        scroll
    }
}

use super::{Editor, Message, Mode};

impl Editor {
    /// The file tree, if the sidebar is open.
    pub fn sidebar(&self) -> Option<&Explorer> {
        self.explorer.as_ref().filter(|_| self.sidebar_open)
    }

    pub(super) fn explorer_mut(&mut self) -> &mut Explorer {
        let root = std::env::current_dir().unwrap_or_default();
        self.explorer.get_or_insert_with(|| Explorer::new(&root))
    }

    /// `<Space>e`: opens the sidebar and gives it focus, the current file
    /// selected; from the sidebar, back to the editor (leaving it open).
    pub fn toggle_sidebar_focus(&mut self) {
        if self.mode() == Mode::Sidebar {
            self.set_mode(Mode::Normal);
            return;
        }
        self.sidebar_open = true;
        self.tree_filter_stop_typing();
        let path = self.document.path().map(Path::to_path_buf);
        let explorer = self.explorer_mut();
        if let Some(path) = path {
            explorer.reveal(&path);
        }
        self.set_mode(Mode::Sidebar);
    }

    /// The file tree follows buffer switches (`tree-follows-buffer`): when
    /// the active buffer isn't the one it last followed, it reveals that
    /// buffer's file, leaving focus where it is. Only a switch moves it, so moving about in the
    /// tree isn't undone. Returns whether the tree changed.
    pub fn follow_in_tree(&mut self) -> bool {
        let id = self.document.id();
        if !self.options.tree_follows_buffer
            || !self.file_tree_shown()
            || self.tree_followed == Some(id)
        {
            return false;
        }
        self.tree_followed = Some(id);
        let Some(path) = self.document.path().map(Path::to_path_buf) else {
            return false;
        };
        let explorer = self.explorer_mut();
        let before = explorer.selected_row().map(|r| r.path.clone());
        explorer.reveal(&path);
        explorer.selected_row().map(|r| &r.path) != before.as_ref()
    }

    /// Opens or closes the sidebar (`:explorer`, `q` in it).
    pub fn toggle_sidebar(&mut self) {
        if self.sidebar_open {
            self.sidebar_open = false;
            if self.mode() == Mode::Sidebar {
                self.set_mode(Mode::Normal);
            }
        } else {
            self.toggle_sidebar_focus();
        }
    }

    pub fn sidebar_move(&mut self, delta: isize) {
        if self.search_view_shown() {
            self.search_move(delta);
            return;
        }
        if self.git_view_shown() {
            self.git_select_file(delta);
            return;
        }
        if !self.plugin_view_move(delta) {
            self.explorer_mut().move_by(delta);
        }
    }

    pub fn sidebar_first(&mut self) {
        if self.search_view_shown() {
            self.search_move(isize::MIN / 2);
            return;
        }
        if self.git_view_shown() {
            self.git_select_file(isize::MIN / 2);
            return;
        }
        if !self.plugin_view_move(isize::MIN / 2) {
            self.explorer_mut().select_first();
        }
    }

    pub fn sidebar_last(&mut self) {
        if self.search_view_shown() {
            self.search_move(isize::MAX / 2);
            return;
        }
        if self.git_view_shown() {
            self.git_select_file(isize::MAX / 2);
            return;
        }
        if !self.plugin_view_move(isize::MAX / 2) {
            self.explorer_mut().select_last();
        }
    }

    /// Enter: opens or closes the selected folder, or opens the file (and
    /// goes to it).
    pub fn sidebar_choose(&mut self) -> Result<(), String> {
        if self.search_view_shown() {
            return self.search_choose();
        }
        if self.git_view_shown() {
            return self.git_side_selected();
        }
        if self.plugin_view().is_some() {
            return Ok(());
        }
        let action = self.explorer_mut().choose();
        self.sidebar_act(action)
    }

    /// `l` / `→`: opens the folder (or goes into it), or opens the file.
    pub fn sidebar_expand(&mut self) -> Result<(), String> {
        if self.search_view_shown() {
            return self.search_choose();
        }
        if self.git_view_shown() {
            return Ok(());
        }
        if self.plugin_view().is_some() {
            return Ok(());
        }
        let action = self.explorer_mut().expand();
        self.sidebar_act(action)
    }

    fn sidebar_act(&mut self, action: TreeAction) -> Result<(), String> {
        if let TreeAction::Open(path) = action {
            // Named relative to the current folder, as the file picker does.
            let here = std::env::current_dir()
                .ok()
                .and_then(|d| std::fs::canonicalize(d).ok());
            let shown = here
                .and_then(|dir| path.strip_prefix(dir).ok().map(Path::to_path_buf))
                .unwrap_or(path);
            self.set_mode(Mode::Normal);
            self.open(&shown).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// A click on the sidebar's list, `row` rows down from its top: gives
    /// the sidebar focus and selects that line; in the file tree, opens the
    /// file or opens or closes the folder, as in VS Code.
    pub fn sidebar_click(&mut self, row: usize) -> Result<(), String> {
        self.sidebar_click_times(row, 1)
    }

    /// A click on the sidebar's list (`_clicks` 2 for a double click; a
    /// single one does). In Source Control a click selects the file and
    /// shows its change side by side, as VS Code does.
    /// The file tree's row `row` down from the top of its list, if the
    /// sidebar shows the tree (for dragging).
    pub fn tree_row_on_screen(&self, row: usize) -> Option<TreeRow> {
        if self.search_view_shown() || self.git_view_shown() || self.plugin_view().is_some() {
            return None;
        }
        let explorer = self.sidebar()?;
        explorer.rows().get(explorer.scroll.get() + row).cloned()
    }

    /// Selects the tree's row `row` down (showing where a drag would drop).
    pub fn tree_select_on_screen(&mut self, row: usize) {
        if self.tree_row_on_screen(row).is_some() {
            let explorer = self.explorer_mut();
            let index = explorer.scroll.get() + row;
            explorer.select(index);
        }
    }

    pub fn sidebar_click_times(&mut self, row: usize, _clicks: u8) -> Result<(), String> {
        if self.search_view_shown() {
            return self.search_click(row);
        }
        self.set_mode(Mode::Sidebar);
        self.tree_filter_stop_typing();
        if self.git_view_shown() {
            let index = self.git.scroll.get() + row;
            self.git_select_row(index);
            if self.git_selected() == index
                && matches!(self.git_rows().get(index), Some(super::GitRow::File { .. }))
            {
                return self.git_side_selected();
            }
            return Ok(());
        }
        if self.plugin_view().is_some() {
            self.select_plugin_view_line_on_screen(row);
            // In the Outline, a click goes to the symbol.
            if self.outline_shown() {
                return self.outline_go();
            }
            return Ok(());
        }
        let explorer = self.explorer_mut();
        let index = explorer.scroll.get() + row;
        if index >= explorer.rows().len() {
            return Ok(());
        }
        explorer.select(index);
        self.sidebar_choose()
    }

    /// Shows `path` (a file or folder) in the file tree, selected, with
    /// focus (a breadcrumb clicked).
    pub fn reveal_in_tree(&mut self, path: &Path) {
        self.sidebar_open = true;
        if !self.file_tree_shown() {
            let _ = self.open_sidebar_view("files");
        }
        self.explorer_mut().reveal(path);
        self.set_mode(Mode::Sidebar);
    }

    /// A right-click on the file tree's line `row` (down from the top of
    /// what's shown): selects it, with focus, without opening it. Returns
    /// whether there's an entry there.
    pub fn tree_select_line(&mut self, row: usize) -> bool {
        if self.search_view_shown() || self.git_view_shown() || self.plugin_view().is_some() {
            return false;
        }
        self.set_mode(Mode::Sidebar);
        let explorer = self.explorer_mut();
        let index = explorer.scroll.get() + row;
        if index >= explorer.rows().len() {
            return false;
        }
        explorer.select(index);
        true
    }

    /// `h` / `←`: closes the folder, or goes to the one it's in.
    pub fn sidebar_collapse(&mut self) {
        if self.plugin_view().is_none() && !self.git_view_shown() && !self.search_view_shown() {
            self.explorer_mut().collapse();
        }
    }

    pub fn sidebar_collapse_all(&mut self) {
        if self.plugin_view().is_none() && !self.git_view_shown() && !self.search_view_shown() {
            self.explorer_mut().collapse_all();
        }
    }

    /// The files open with unsaved changes (marked in the tree).
    pub fn modified_paths(&self) -> Vec<&Path> {
        std::iter::once(&self.document)
            .chain(&self.background)
            .filter(|doc| doc.is_modified())
            .filter_map(|doc| doc.path())
            .collect()
    }

    /// The open files this user may not write (marked in the tree, as in
    /// the status line: kept up to date by the buffers' disk checks, so
    /// only open files are known).
    pub fn read_only_paths(&self) -> Vec<&Path> {
        std::iter::once(&self.document)
            .chain(&self.background)
            .filter(|doc| doc.file_is_read_only())
            .filter_map(|doc| doc.path())
            .collect()
    }

    /// After a save: lists the saved file's folder again, so a new file
    /// shows up.
    pub(super) fn sidebar_saw_save(&mut self, path: &Path) {
        if let Some(explorer) = self.explorer.as_mut() {
            explorer.saw_file(path);
        }
    }

    /// `R`: lists the files again.
    pub fn sidebar_refresh(&mut self) {
        if self.search_view_shown() {
            self.search_changed();
            return;
        }
        if self.git_view_shown() {
            self.git_refresh_all();
            self.set_message(Message::info("Git status read again"));
            return;
        }
        if self.plugin_view().is_some() {
            self.refresh_plugin_view(None);
            return;
        }
        self.explorer_mut().refresh();
        self.set_message(Message::info("Files listed again"));
    }
}

/// A folder's modified time (`None` if it can't be read, or is gone).
fn modified(dir: &Path) -> Option<SystemTime> {
    std::fs::metadata(dir).and_then(|m| m.modified()).ok()
}

/// A folder's modified time, and when its contents were last known to
/// match the listing. Times only tell changes apart at the clock's
/// resolution (Linux's ticks every few milliseconds, HFS+'s every second),
/// so a file made or deleted in the same tick the folder was listed in
/// leaves its modified time as it was. While the time is that recent
/// (within [`RACY_WINDOW`] of when the listing was checked), the folder is
/// listed again to compare; once it isn't, any later change has a later
/// time, and checking is a `stat` again. As `files::stamp` does for files.
#[derive(Debug, Clone, Copy)]
struct DirStamp {
    modified: Option<SystemTime>,
    checked: SystemTime,
}

impl DirStamp {
    /// Taken just before the folder is listed, or just after it was
    /// compared with its listing.
    fn now(dir: &Path) -> Self {
        let checked = SystemTime::now();
        Self {
            modified: modified(dir),
            checked,
        }
    }

    fn is_racy(&self) -> bool {
        self.modified
            .is_some_and(|time| match self.checked.duration_since(time) {
                Ok(age) => age < RACY_WINDOW,
                // Modified after it was checked (a clock set back).
                Err(_) => true,
            })
    }
}

impl Editor {
    /// The folders the file tree lists.
    pub fn tree_folders(&self) -> impl Iterator<Item = &Path> {
        self.explorer.iter().flat_map(Explorer::listed)
    }

    /// The file tree, listed again where folders changed on disk. Returns
    /// whether any had.
    pub fn refresh_tree_if_changed(&mut self) -> bool {
        self.explorer
            .as_mut()
            .is_some_and(Explorer::refresh_if_changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("src/ui")).unwrap();
        fs::write(root.join("src/main.rs"), "").unwrap();
        fs::write(root.join("src/ui/view.rs"), "").unwrap();
        fs::write(root.join("Cargo.toml"), "").unwrap();
        fs::create_dir(root.join("docs")).unwrap();
        dir
    }

    fn shown(explorer: &Explorer) -> Vec<String> {
        explorer
            .rows()
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let mark = if i == explorer.selected() { ">" } else { " " };
                let icon = match (r.is_dir, r.open) {
                    (true, true) => "v ",
                    (true, false) => "> ",
                    _ => "",
                };
                format!("{mark}{}{icon}{}", "  ".repeat(r.depth), r.name)
            })
            .collect()
    }

    #[test]
    fn folders_open_and_close_in_place() {
        let dir = project();
        let mut tree = Explorer::new(dir.path());
        assert_eq!(shown(&tree), [">> docs", " > src", " Cargo.toml"]);
        tree.move_by(1);
        tree.expand();
        assert_eq!(
            shown(&tree),
            [" > docs", ">v src", "   > ui", "   main.rs", " Cargo.toml"]
        );
        tree.expand();
        assert_eq!(tree.selected_row().unwrap().name, "ui", "into it");
        tree.collapse();
        assert_eq!(
            tree.selected_row().unwrap().name,
            "src",
            "to the folder it's in"
        );
        tree.collapse();
        assert_eq!(shown(&tree), [" > docs", ">> src", " Cargo.toml"]);
        tree.move_by(5);
        assert_eq!(
            tree.choose(),
            TreeAction::Open(tree.root().join("Cargo.toml"))
        );
    }

    #[test]
    fn revealing_a_file_opens_the_folders_down_to_it() {
        let dir = project();
        let mut tree = Explorer::new(dir.path());
        assert!(tree.reveal(&dir.path().join("src/ui/view.rs")));
        assert_eq!(
            shown(&tree),
            [
                "  > docs",
                "  v src",
                "    v ui",
                ">     view.rs",
                "    main.rs",
                "  Cargo.toml",
            ]
            .map(|s| s.replacen("  ", " ", 1))
        );
        assert!(
            !tree.reveal(Path::new("/elsewhere/x.rs")),
            "not in the tree"
        );
    }

    #[test]
    fn refreshing_shows_new_files_and_keeps_the_selection() {
        let dir = project();
        let mut tree = Explorer::new(dir.path());
        tree.move_by(2);
        fs::write(dir.path().join("build.rs"), "").unwrap();
        assert_eq!(tree.rows().len(), 3, "not until refreshed");
        tree.refresh();
        assert_eq!(
            shown(&tree),
            [" > docs", " > src", " build.rs", ">Cargo.toml"]
        );
    }

    #[test]
    fn a_change_in_the_tick_the_folder_was_listed_in_is_seen() {
        // Linux's clock ticks every few milliseconds, so a file made or
        // deleted just after the listing can leave the folder's modified
        // time as it was: put it back by hand to make that happen here.
        let dir = project();
        let root = fs::canonicalize(dir.path()).unwrap();
        let as_listed = |tree: &Explorer| tree.stamps[&root].modified.unwrap();
        let mut tree = Explorer::new(&root);
        let listed = as_listed(&tree);
        fs::write(root.join("new.md"), "").unwrap();
        fs::File::open(&root).unwrap().set_modified(listed).unwrap();
        assert!(tree.refresh_if_changed(), "a file made");
        assert!(shown(&tree).iter().any(|r| r.ends_with("new.md")));

        let listed = as_listed(&tree);
        fs::remove_file(root.join("Cargo.toml")).unwrap();
        fs::File::open(&root).unwrap().set_modified(listed).unwrap();
        assert!(tree.refresh_if_changed(), "a file deleted");
        assert!(!shown(&tree).iter().any(|r| r.ends_with("Cargo.toml")));
        // Nothing changed since: nothing to do.
        assert!(!tree.refresh_if_changed());
    }

    #[test]
    fn saving_a_new_file_lists_its_folder_again() {
        let dir = project();
        let mut tree = Explorer::new(dir.path());
        let new = dir.path().join("notes.md");
        fs::write(&new, "").unwrap();
        tree.saw_file(&new);
        assert_eq!(
            shown(&tree),
            [">> docs", " > src", " Cargo.toml", " notes.md"]
        );
        // A closed folder's files aren't listed until it's opened anyway.
        fs::write(dir.path().join("docs/a.md"), "").unwrap();
        tree.saw_file(&dir.path().join("docs/a.md"));
        assert_eq!(tree.rows().len(), 4);
    }
}
