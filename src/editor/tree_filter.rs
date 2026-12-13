//! Filtering the file tree by typing (`/` in the tree, `<C-f>` in the
//! vscode keymap), as VS Code's explorer does.
//!
//! The filter is a field at the top of the tree. Typed in, the tree shows
//! only the files and folders whose names have the text in them, with the
//! folders down to them, every folder open, across the whole project, not
//! only the folders opened so far. A capital letter makes it match case
//! (smart case); a `/` in it matches against the path from the project
//! folder instead (`ui/vi` finds `src/ui/view.rs`). The text that matched
//! is highlighted in each name.
//!
//! `<CR>`, `<Down>` or `<Tab>` go from the field to the rows, where the
//! tree's keys work on what's shown: `<CR>` opens a file (the filter stays,
//! as in VS Code) or closes and opens a folder; a folder that matched with
//! nothing under it shown is opened in the whole tree, the filter gone. `/`
//! goes back to the field. `<Esc>` (in the field or the rows) clears the
//! filter: the whole tree again, the selected row still selected.
//!
//! The project's files are listed once, when the filter opens, on a thread
//! (`files::walk_files`, as the file picker lists, with dotfiles as the tree
//! shows them), and kept while it's open; `R`, or a folder changing on disk,
//! lists them again. The rows are built from that list on each change to
//! the text (`filtered_rows`), so the tree's own listings, open folders and
//! selection are as they were when the filter goes.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::explorer::TreeRow;
use super::text_field::TextField;
use super::{Editor, FileListRequest, Mode};
use crate::files::WalkOptions;
use crate::input::{KeyCode, KeyPress};

/// The file tree's filter: its field and the project's files.
#[derive(Debug, Clone, Default)]
pub struct TreeFilter {
    pub query: TextField,
    /// Whether the field has the keys (else the rows do).
    typing: bool,
    /// The listing that's filling `files` (or last did).
    job: u64,
    /// The project's files, relative to the tree's root.
    files: Vec<PathBuf>,
    /// A listing again's files, swapped in when it's done (so the rows
    /// don't empty and fill again).
    incoming: Vec<PathBuf>,
    /// Whether a listing is running, and whether it's the first.
    loading: bool,
    listed: bool,
    /// The listing stopped at `max-files`.
    truncated: bool,
    /// Whether the files should be listed again (`R`, a folder changed).
    stale: bool,
    /// Folders closed while filtering (all are open to start with).
    closed: HashSet<PathBuf>,
    /// How many matched, when the rows were last made.
    matches: usize,
}

impl TreeFilter {
    pub fn typing(&self) -> bool {
        self.typing
    }

    /// Whether the files are still being listed.
    pub fn loading(&self) -> bool {
        self.loading
    }

    /// Whether the list of files was cut short at `max-files`.
    pub fn truncated(&self) -> bool {
        self.truncated
    }

    /// Whether the text filters anything (an empty field shows the whole
    /// tree).
    pub fn active(&self) -> bool {
        !self.query.text().is_empty()
    }

    pub(super) fn closed(&self) -> &HashSet<PathBuf> {
        &self.closed
    }

    pub(super) fn closed_mut(&mut self) -> &mut HashSet<PathBuf> {
        &mut self.closed
    }

    /// The rows for the text, under `root`.
    /// The rows for the text, under `root` (counting the matches).
    pub(super) fn rows(&mut self, root: &Path) -> Vec<TreeRow> {
        let (rows, matches) = filtered_rows(root, &self.files, self.query.text(), &self.closed);
        self.matches = matches;
        rows
    }

    /// How many files and folders matched (shown or in closed folders).
    pub fn matches(&self) -> usize {
        self.matches
    }

    pub(super) fn mark_stale(&mut self) {
        self.stale = true;
    }
}

/// How the text matches: smart case, and against the path if it has a `/`.
struct Query {
    text: Vec<char>,
    match_case: bool,
    path: bool,
}

impl Query {
    fn new(text: &str) -> Self {
        let match_case = text.chars().any(char::is_uppercase);
        let text: Vec<char> = if match_case {
            text.chars().collect()
        } else {
            text.chars().flat_map(char::to_lowercase).collect()
        };
        Self {
            path: text.contains(&'/'),
            text,
            match_case,
        }
    }

    /// Where the text is in `haystack` (chars), if it is.
    fn find(&self, haystack: &str) -> Option<(usize, usize)> {
        let hay: Vec<char> = if self.match_case {
            haystack.chars().collect()
        } else {
            // One char each, so columns stay the haystack's.
            haystack
                .chars()
                .map(|c| c.to_lowercase().next().unwrap_or(c))
                .collect()
        };
        let len = self.text.len();
        if len == 0 || len > hay.len() {
            return None;
        }
        (0..=hay.len() - len)
            .find(|&i| hay[i..i + len] == self.text[..])
            .map(|i| (i, i + len))
    }

    /// Whether `rel` (a path from the root) matches, and where in its name.
    fn matches(&self, rel: &Path) -> Option<Option<(usize, usize)>> {
        let name = rel.file_name()?.to_string_lossy();
        if !self.path {
            return self.find(&name).map(Some);
        }
        let joined = slashed(rel);
        let (start, end) = self.find(&joined)?;
        // The part of the match in the name, if any is.
        let name_start = joined.chars().count() - name.chars().count();
        Some((end > name_start).then(|| (start.max(name_start) - name_start, end - name_start)))
    }
}

/// `rel` with `/` between its parts, on every system.
fn slashed(rel: &Path) -> String {
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// The rows the tree shows for `query`: each file (of `files`, relative to
/// `root`) and folder whose name matches, with the folders down to it,
/// folders first then by name as the tree lists them; the folders in
/// `closed` (full paths) closed. And how many matched.
pub fn filtered_rows(
    root: &Path,
    files: &[PathBuf],
    query: &str,
    closed: &HashSet<PathBuf>,
) -> (Vec<TreeRow>, usize) {
    let query = Query::new(query);
    let mut folders: HashSet<&Path> = HashSet::new();
    for file in files {
        folders.extend(
            file.ancestors()
                .skip(1)
                .filter(|a| !a.as_os_str().is_empty()),
        );
    }
    // What matched, and where in its name.
    let mut matched: HashMap<&Path, Option<(usize, usize)>> = HashMap::new();
    for path in files
        .iter()
        .map(PathBuf::as_path)
        .chain(folders.iter().copied())
    {
        if let Some(range) = query.matches(path) {
            matched.insert(path, range);
        }
    }
    // Each shown entry under its folder (the root's are under "").
    let mut children: HashMap<&Path, Vec<&Path>> = HashMap::new();
    let mut shown: HashSet<&Path> = HashSet::new();
    for &path in matched.keys() {
        for entry in path.ancestors().take_while(|a| !a.as_os_str().is_empty()) {
            if !shown.insert(entry) {
                break;
            }
            let parent = entry.parent().unwrap_or(Path::new(""));
            children.entry(parent).or_default().push(entry);
        }
    }
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
    for list in children.values_mut() {
        list.sort_by_cached_key(|p| {
            let name = name(p).unwrap_or_default();
            (!folders.contains(p), name.to_lowercase(), name)
        });
    }
    let mut rows = Vec::new();
    let mut stack: Vec<(&Path, usize)> = children
        .get(Path::new(""))
        .map(|list| list.iter().rev().map(|p| (*p, 0)).collect())
        .unwrap_or_default();
    while let Some((rel, depth)) = stack.pop() {
        let path = root.join(rel);
        let is_dir = folders.contains(rel);
        let inside = children.get(rel);
        let open = inside.is_some() && !closed.contains(&path);
        rows.push(TreeRow {
            name: name(rel).unwrap_or_default(),
            path,
            is_dir,
            depth,
            open,
            matched: matched.get(rel).copied().flatten(),
        });
        if open && let Some(list) = inside {
            stack.extend(list.iter().rev().map(|p| (*p, depth + 1)));
        }
    }
    (rows, matched.len())
}

impl Editor {
    /// The file tree's filter, if it's open.
    pub fn tree_filter(&self) -> Option<&TreeFilter> {
        self.explorer.as_ref()?.filter()
    }

    /// Whether the tree's filter field has the keys.
    pub fn tree_filter_typing(&self) -> bool {
        self.mode() == Mode::Sidebar
            && self.file_tree_shown()
            && self.tree_filter().is_some_and(TreeFilter::typing)
    }

    /// `/` (`<C-f>`): the file tree's filter field, its text selected (so
    /// typing replaces it). In the Search view, its query field.
    pub fn tree_filter_open(&mut self) -> Result<(), String> {
        if self.sidebar().is_some() && self.search_view_shown() {
            self.search_focus_query();
            return Ok(());
        }
        if !self.file_tree_shown() || self.sidebar().is_none() {
            self.sidebar_open = true;
            self.open_sidebar_view("files")?;
        }
        self.set_mode(Mode::Sidebar);
        let filter = self.explorer_mut().filter_mut_or_open();
        filter.typing = true;
        filter.query.select_all();
        Ok(())
    }

    /// A click on the filter field: typing there, the cursor at char `col`.
    pub fn tree_filter_click(&mut self, col: usize) {
        self.set_mode(Mode::Sidebar);
        if let Some(filter) = self.explorer_mut().filter_mut() {
            filter.typing = true;
            filter.query.set_cursor(col);
        }
    }

    /// From the field to the rows (the filter kept).
    pub fn tree_filter_stop_typing(&mut self) {
        if let Some(filter) = self.explorer.as_mut().and_then(Explorer::filter_mut) {
            filter.typing = false;
        }
    }

    /// `<Esc>`: the filter gone, the whole tree again, the selected row
    /// still selected (its folders opened).
    pub fn tree_filter_close(&mut self) {
        if let Some(explorer) = self.explorer.as_mut() {
            explorer.close_filter();
        }
    }

    /// A key while the filter field has the keys: edits the text (filtering
    /// again), or leaves the field. Returns whether it took the key: keys
    /// it doesn't (`<C-b>`, `<C-p>`) do what they do in the tree.
    pub fn tree_filter_key(&mut self, key: KeyPress) -> bool {
        if !self.tree_filter_typing() {
            return false;
        }
        let plain = !key.modifiers.ctrl && !key.modifiers.alt;
        match key.code {
            KeyCode::Enter | KeyCode::Down | KeyCode::Tab if plain => {
                self.tree_filter_stop_typing();
                return true;
            }
            KeyCode::Esc => {
                self.tree_filter_close();
                return true;
            }
            KeyCode::Up if plain => return true,
            _ => {}
        }
        let explorer = self.explorer_mut();
        let Some(filter) = explorer.filter_mut() else {
            return false;
        };
        let before = filter.query.text().to_string();
        if !filter.query.edit_key(&key) {
            return false;
        }
        if filter.query.text() != before {
            filter.closed.clear();
            explorer.filter_changed();
        }
        true
    }

    /// A paste while the filter field has the keys: its first line typed.
    pub fn tree_filter_paste(&mut self, text: &str) {
        if !self.tree_filter_typing() {
            return;
        }
        let first_line = text.lines().next().unwrap_or_default();
        for c in first_line.chars() {
            self.tree_filter_key(KeyPress::plain(KeyCode::Char(c)));
        }
    }

    /// The listing for the filter to start, for the app.
    pub fn take_tree_filter_request(&mut self) -> Option<FileListRequest> {
        let filter = self.explorer.as_ref()?.filter()?;
        if !filter.stale {
            return None;
        }
        let job = self.new_job_id();
        let options = WalkOptions {
            // Dotfiles, as the tree shows them.
            hidden: true,
            git_ignore: true,
            max_files: self.options.file_picker.max_files,
        };
        let explorer = self.explorer.as_mut()?;
        let root = explorer.root().to_path_buf();
        let filter = explorer.filter_mut()?;
        filter.stale = false;
        filter.job = job;
        filter.loading = true;
        filter.incoming.clear();
        Some(FileListRequest {
            job,
            root,
            base: None,
            options,
        })
    }

    /// Some of the project's files, from listing `job`.
    pub fn tree_filter_found(&mut self, job: u64, paths: Vec<PathBuf>) {
        let Some(explorer) = self.explorer.as_mut() else {
            return;
        };
        let Some(filter) = explorer.filter_mut().filter(|f| f.job == job) else {
            return;
        };
        if filter.listed {
            filter.incoming.extend(paths);
        } else {
            // The first listing shows what it finds as it goes.
            filter.files.extend(paths);
            explorer.filter_listed_more();
        }
    }

    /// Listing `job` ended.
    pub fn tree_filter_done(&mut self, job: u64, truncated: bool) {
        let Some(explorer) = self.explorer.as_mut() else {
            return;
        };
        let Some(filter) = explorer.filter_mut().filter(|f| f.job == job) else {
            return;
        };
        if filter.listed {
            filter.files = std::mem::take(&mut filter.incoming);
        }
        filter.files.sort();
        filter.loading = false;
        filter.listed = true;
        filter.truncated = truncated;
        explorer.filter_listed_more();
    }
}

use super::explorer::Explorer;

impl Explorer {
    /// The filter, opened (and its listing asked for) if it wasn't.
    fn filter_mut_or_open(&mut self) -> &mut TreeFilter {
        self.filter.get_or_insert_with(|| TreeFilter {
            stale: true,
            ..TreeFilter::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(paths: &[&str]) -> Vec<PathBuf> {
        paths.iter().map(PathBuf::from).collect()
    }

    /// Each row as the tree shows it: indented, `v ` / `> ` for an open or
    /// closed folder, the matched part in brackets.
    fn shown(rows: &[TreeRow]) -> Vec<String> {
        rows.iter()
            .map(|r| {
                let icon = match (r.is_dir, r.open) {
                    (true, true) => "v ",
                    (true, false) => "> ",
                    _ => "",
                };
                let name = match r.matched {
                    Some((start, end)) => {
                        let chars: Vec<char> = r.name.chars().collect();
                        let part = |a: usize, b: usize| chars[a..b].iter().collect::<String>();
                        format!(
                            "{}[{}]{}",
                            part(0, start),
                            part(start, end),
                            part(end, chars.len())
                        )
                    }
                    None => r.name.clone(),
                };
                format!("{}{icon}{name}", "  ".repeat(r.depth))
            })
            .collect()
    }

    fn project() -> Vec<PathBuf> {
        files(&[
            "Cargo.toml",
            "README.md",
            "src/main.rs",
            "src/ui/view.rs",
            "src/ui/mod.rs",
            "src/editor/view_state.rs",
            "tests/view.rs",
        ])
    }

    #[test]
    fn shows_matching_files_with_the_folders_down_to_them_all_open() {
        let rows = filtered_rows(Path::new("/p"), &project(), "view", &HashSet::new()).0;
        assert_eq!(
            shown(&rows),
            [
                "v src",
                "  v editor",
                "    [view]_state.rs",
                "  v ui",
                "    [view].rs",
                "v tests",
                "  [view].rs",
            ]
        );
        assert_eq!(rows[2].path, Path::new("/p/src/editor/view_state.rs"));
    }

    #[test]
    fn smart_case_and_folders_that_match() {
        let root = Path::new("/p");
        let rows = filtered_rows(root, &project(), "UI", &HashSet::new()).0;
        assert!(rows.is_empty(), "a capital matches case");
        let rows = filtered_rows(root, &project(), "ui", &HashSet::new()).0;
        assert_eq!(
            shown(&rows),
            ["v src", "  > [ui]"],
            "a folder that matches is shown, its files only if they match"
        );
        let rows = filtered_rows(root, &project(), "r", &HashSet::new()).0;
        assert_eq!(rows[0].name, "src", "folders first");
        assert_eq!(
            rows.iter()
                .filter(|r| r.depth == 0 && !r.is_dir)
                .map(|r| r.name.as_str())
                .collect::<Vec<_>>(),
            ["Cargo.toml", "README.md"],
            "then files, by name ignoring case"
        );
    }

    #[test]
    fn a_slash_matches_the_path() {
        let rows = filtered_rows(Path::new("/p"), &project(), "ui/vi", &HashSet::new()).0;
        assert_eq!(shown(&rows), ["v src", "  v ui", "    [vi]ew.rs"]);
        let rows = filtered_rows(Path::new("/p"), &project(), "src/", &HashSet::new()).0;
        assert!(
            rows.iter()
                .any(|r| r.name == "src" && r.matched.is_none() && r.is_dir),
            "the match is all in the folders: nothing in a name to highlight"
        );
    }

    #[test]
    fn closed_folders_hide_what_is_in_them() {
        let closed = HashSet::from([PathBuf::from("/p/src")]);
        let (rows, matches) = filtered_rows(Path::new("/p"), &project(), "view", &closed);
        assert_eq!(shown(&rows), ["> src", "v tests", "  [view].rs"]);
        assert_eq!(matches, 3, "the count keeps the closed folder's");
    }
}
