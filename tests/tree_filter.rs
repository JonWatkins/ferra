//! Filtering the file tree by typing, end to end. The project is a
//! temporary folder made the current one, so these tests run one at a time
//! (they share the process's current folder).

mod common;

use std::fs;
use std::sync::Mutex;

use common::{app, app_as_shipped, keys, render};
use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ferra::App;
use ferra::editor::Mode;

/// The current folder is the process's: one test at a time.
static CWD: Mutex<()> = Mutex::new(());

struct Project {
    _dir: tempfile::TempDir,
    old: std::path::PathBuf,
}

impl Drop for Project {
    fn drop(&mut self) {
        std::env::set_current_dir(&self.old).unwrap();
    }
}

fn project() -> Project {
    let dir = tempfile::tempdir().unwrap();
    for path in [
        "src/main.rs",
        "src/ui/view.rs",
        "src/ui/mod.rs",
        "docs/views.md",
        "Cargo.toml",
        ".github/workflows/ci.yml",
    ] {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }
    let old = std::env::current_dir().unwrap();
    std::env::set_current_dir(dir.path()).unwrap();
    Project { _dir: dir, old }
}

/// The tree's rows: indented names, `>` before the selected one.
fn tree(app: &App) -> Vec<String> {
    let explorer = app.editor().sidebar().expect("the sidebar's open");
    explorer
        .rows()
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let mark = if i == explorer.selected() { ">" } else { " " };
            format!("{mark}{}{}", "  ".repeat(r.depth), r.name)
        })
        .collect()
}

/// `<Space>e` then `/` and `query`, the files listed.
fn filtering(query: &str) -> App {
    let mut app = app();
    keys(&mut app, &format!("<Space>e/{query}"));
    app.wait_for_background();
    app
}

fn opened(app: &App) -> String {
    let path = app.editor().document.path().expect("a file");
    path.file_name().unwrap().to_string_lossy().into_owned()
}

#[test]
fn typing_filters_the_whole_project_and_esc_brings_the_tree_back() {
    let _cwd = CWD.lock().unwrap_or_else(|e| e.into_inner());
    let _project = project();
    // Letters the tree has keys for (`a` new file, `d` trash, `m` rename)
    // are typed: they don't run.
    let mut app = filtering("view");
    assert_eq!(app.editor().mode(), Mode::Sidebar);
    assert!(app.editor().tree_filter_typing());
    assert_eq!(
        tree(&app),
        [" docs", ">  views.md", " src", "   ui", "     view.rs"],
        "folders not opened yet are searched, the first match selected"
    );
    let screen = render(&mut app, 80, 16);
    let shown = screen.rows.join("\n");
    assert!(shown.contains("view"), "{shown}");
    assert!(shown.contains(" 2"), "the count: {shown}");
    let field_row = screen
        .rows
        .iter()
        .position(|r| r.contains("view "))
        .unwrap();
    assert_eq!(
        screen.cursor,
        (1 + 1 + 4, field_row as u16),
        "the cursor's in the field, after the text"
    );

    // <BS> and a slash: matched against the path.
    keys(&mut app, "<BS><BS><BS><BS>ui/m");
    app.wait_for_background();
    assert_eq!(tree(&app), [" src", "   ui", ">    mod.rs"]);

    // To the rows, and the tree's keys work on what's shown.
    keys(&mut app, "<CR>");
    assert!(!app.editor().tree_filter_typing());
    keys(&mut app, "k");
    assert_eq!(tree(&app), [" src", ">  ui", "     mod.rs"]);
    keys(&mut app, "<CR>");
    assert_eq!(tree(&app), [" src", ">  ui"], "a folder closes");
    keys(&mut app, "<CR>j<CR>");
    assert_eq!(opened(&app), "mod.rs", "<CR> opens the file");
    assert_eq!(app.editor().mode(), Mode::Normal);

    // The filter stays until it's cleared; `/` goes back to its field.
    keys(&mut app, "<Space>e");
    assert_eq!(app.editor().sidebar().unwrap().rows().len(), 3);
    assert!(!app.editor().tree_filter_typing(), "the rows have the keys");
    keys(&mut app, "<Esc>");
    assert!(app.editor().tree_filter().is_none());
    assert_eq!(
        tree(&app),
        [
            " .github",
            " docs",
            " src",
            "   ui",
            ">    mod.rs",
            "     view.rs",
            "   main.rs",
            " Cargo.toml",
        ],
        "the whole tree, the file still selected (its folders open)"
    );
    assert_eq!(app.editor().mode(), Mode::Sidebar);
    keys(&mut app, "<Esc>");
    assert_eq!(app.editor().mode(), Mode::Normal, "then <Esc> leaves");
}

#[test]
fn esc_in_the_field_clears_it_and_dotfiles_are_found() {
    let _cwd = CWD.lock().unwrap_or_else(|e| e.into_inner());
    let _project = project();
    let mut app = filtering("ci");
    assert_eq!(tree(&app), [" .github", "   workflows", ">    ci.yml"]);
    keys(&mut app, "<Esc>");
    assert!(app.editor().tree_filter().is_none());
    assert_eq!(app.editor().mode(), Mode::Sidebar);
    assert!(
        tree(&app).contains(&">    ci.yml".to_string()),
        "{:?}",
        tree(&app)
    );

    // Nothing matches.
    let mut app = filtering("zzz");
    assert!(app.editor().sidebar().unwrap().rows().is_empty());
    let shown = render(&mut app, 80, 16).rows.join("\n");
    assert!(shown.contains("No files match"), "{shown}");
}

#[test]
fn a_folder_that_matched_alone_opens_in_the_whole_tree() {
    let _cwd = CWD.lock().unwrap_or_else(|e| e.into_inner());
    let _project = project();
    let mut app = filtering("work");
    assert_eq!(tree(&app), [" .github", ">  workflows"]);
    keys(&mut app, "<CR><CR>");
    assert!(app.editor().tree_filter().is_none(), "the filter's gone");
    assert_eq!(
        &tree(&app)[..3],
        [" .github", ">  workflows", "     ci.yml"],
        "the folder open, selected"
    );
}

#[test]
fn files_made_since_are_found_after_r() {
    let _cwd = CWD.lock().unwrap_or_else(|e| e.into_inner());
    let _project = project();
    let mut app = filtering("new");
    assert!(app.editor().sidebar().unwrap().rows().is_empty());
    fs::create_dir_all("src/deep").unwrap();
    fs::write("src/deep/new.rs", "").unwrap();
    keys(&mut app, "<CR>R");
    app.wait_for_background();
    assert_eq!(tree(&app), [" src", "   deep", ">    new.rs"]);
}

#[test]
fn pasting_and_clicking_the_field() {
    let _cwd = CWD.lock().unwrap_or_else(|e| e.into_inner());
    let _project = project();
    let mut app = filtering("");
    app.handle_key(ferra::input::KeyPress::plain(
        ferra::input::KeyCode::PasteStart,
    ));
    keys(&mut app, "main<CR>more");
    app.handle_key(ferra::input::KeyPress::plain(
        ferra::input::KeyCode::PasteEnd,
    ));
    app.wait_for_background();
    assert_eq!(
        app.editor().tree_filter().unwrap().query.text(),
        "main",
        "the first line"
    );
    keys(&mut app, "<CR>");
    assert!(!app.editor().tree_filter_typing());
    // A click on the field types in it again.
    let screen = render(&mut app, 80, 16);
    let y = screen
        .rows
        .iter()
        .position(|r| r.contains("main "))
        .unwrap() as u16;
    for kind in [
        MouseEventKind::Down(MouseButton::Left),
        MouseEventKind::Up(MouseButton::Left),
    ] {
        app.handle_mouse(MouseEvent {
            kind,
            column: 3,
            row: y,
            modifiers: KeyModifiers::NONE,
        });
    }
    assert!(app.editor().tree_filter_typing());
    keys(&mut app, ".");
    assert_eq!(app.editor().tree_filter().unwrap().query.text(), "main.");
}

#[test]
fn ctrl_f_filters_in_the_vscode_keymap() {
    let _cwd = CWD.lock().unwrap_or_else(|e| e.into_inner());
    let _project = project();
    let mut app = app_as_shipped();
    keys(&mut app, "<C-S-e><C-f>cargo");
    app.wait_for_background();
    assert_eq!(tree(&app), [">Cargo.toml"]);
    keys(&mut app, "<CR><CR>");
    assert_eq!(opened(&app), "Cargo.toml");
}
