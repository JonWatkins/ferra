//! Opening the hover in a split (`hover_open`, #56): with each keymap's
//! keys, which are sequences, so their first key mustn't close the hover.

mod common;

use common::{app, app_with_config, keys, render};

const DOCS: &str = "```rust\nfn area(r: f64) -> f64\n```\nThe area of a circle.";

#[test]
fn vim_gk_opens_the_hover_beside_the_code() {
    let mut app = app();
    keys(&mut app, "ifn area() {}<Esc>0w");
    app.editor_mut().show_hover(DOCS);
    keys(&mut app, "g");
    assert!(app.editor().hover().is_some(), "g alone leaves it open");
    keys(&mut app, "K");

    let editor = app.editor();
    assert!(editor.hover().is_none());
    assert_eq!(editor.windows().count(), 2);
    assert_eq!(editor.document.name(), "[hover] area");
    let screen = render(&mut app, 100, 20);
    assert!(
        screen
            .rows
            .iter()
            .any(|row| row.contains("The area of a circle.")),
        "{:#?}",
        screen.rows
    );

    // Read-only, but searchable and yankable.
    keys(&mut app, "/circle<CR>");
    assert_eq!(app.editor().document.cursor().row, 3);
    keys(&mut app, "x");
    assert!(app.editor().document.buffer().text().contains("circle."));
}

#[test]
fn vscode_ctrl_k_ctrl_v_opens_it_and_typing_is_refused() {
    let mut app = app_with_config("[editor]\nkeymap = \"vscode\"\n");
    keys(&mut app, "fn area() {}<Home><C-Right>");
    app.editor_mut().show_hover(DOCS);
    keys(&mut app, "<C-k><C-v>");

    assert_eq!(app.editor().windows().count(), 2);
    assert!(app.editor().document.is_view());
    keys(&mut app, "x");
    assert_eq!(app.editor().document.buffer().text(), DOCS);
    let message = app.editor().message().map(|m| m.text.clone());
    assert_eq!(message.as_deref(), Some("[hover] is read-only"));
}

#[test]
fn the_hover_shows_its_split_chip_with_the_key() {
    let mut app = app();
    keys(&mut app, "ifn area() {}<Esc>0w");
    app.editor_mut().show_hover(DOCS);
    let screen = render(&mut app, 100, 20);
    assert!(
        screen.rows.iter().any(|row| row.contains("⧉ split g K")),
        "{:#?}",
        screen.rows
    );
}

#[test]
fn tabs_stay_apart_after_a_second_hover() {
    let mut app = app();
    keys(&mut app, "ifn area() {}<Esc>0w");
    let code = app.editor().document.id();
    app.editor_mut().show_hover(DOCS);
    keys(&mut app, "gK/circle<CR>yyi<Esc>x<C-w>w");
    let left = app.editor().windows().active();
    app.editor_mut().show_hover("second");
    keys(&mut app, "gK");
    let view = app.editor().document.id();
    let right = app.editor().windows().active();
    assert_eq!(app.editor().window_tabs(left), [code]);
    assert_eq!(app.editor().window_tabs(right), [view]);
}

#[test]
fn a_window_opened_with_a_file_keeps_its_tabs_when_focused_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("area.rs");
    std::fs::write(&path, "fn area() {}\n").unwrap();
    let mut app = app();
    app.open_all(&[path]);
    let code = app.editor().document.id();
    let left = app.editor().windows().active();
    keys(&mut app, "w");
    app.editor_mut().show_hover(DOCS);
    keys(&mut app, "gK<C-w>w");
    assert_eq!(app.editor().windows().active(), left);
    assert_eq!(
        app.editor().window_tabs(left),
        [code],
        "no tab for the hover"
    );
}
