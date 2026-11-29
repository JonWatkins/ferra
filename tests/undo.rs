//! Undo/redo boundaries match Vim: one step per normal-mode command, and one
//! per insert session (including the command that started it).

mod common;

use common::{app, cursor, keys, text};

#[test]
fn insert_session_is_one_step() {
    let mut app = app();
    keys(&mut app, "ihello<CR>world<BS><BS><Esc>");
    assert_eq!(text(&app), "hello\nwor");
    keys(&mut app, "u");
    assert_eq!(text(&app), "");
}

#[test]
fn separate_sessions_are_separate_steps() {
    let mut app = app();
    keys(&mut app, "ione<Esc>otwo<Esc>");
    keys(&mut app, "u");
    assert_eq!(text(&app), "one");
    keys(&mut app, "u");
    assert_eq!(text(&app), "");
}

#[test]
fn redo_restores_undone_changes() {
    let mut app = app();
    keys(&mut app, "ione<Esc>otwo<Esc>uu");
    keys(&mut app, "<C-r>");
    assert_eq!(text(&app), "one");
    keys(&mut app, "<C-r>");
    assert_eq!(text(&app), "one\ntwo");
}

#[test]
fn counts_undo_multiple_steps() {
    let mut app = app();
    keys(&mut app, "iabcd<Esc>xxx");
    assert_eq!(text(&app), "a");
    keys(&mut app, "3u");
    assert_eq!(text(&app), "abcd");
    keys(&mut app, "2<C-r>");
    assert_eq!(text(&app), "ab");
}

#[test]
fn counted_command_is_one_step() {
    let mut app = app();
    keys(&mut app, "iabcdef<Esc>0");
    keys(&mut app, "3x");
    keys(&mut app, "u");
    assert_eq!(text(&app), "abcdef");
}

#[test]
fn change_and_typed_text_undo_together() {
    let mut app = app();
    keys(&mut app, "ifoo bar<Esc>0");
    keys(&mut app, "cwbaz<Esc>");
    assert_eq!(text(&app), "baz bar");
    keys(&mut app, "u");
    assert_eq!(text(&app), "foo bar");
}

#[test]
fn undo_restores_deleted_lines_and_cursor() {
    let mut app = app();
    keys(&mut app, "ione<CR>two<CR>three<Esc>");
    keys(&mut app, "kdd");
    assert_eq!(text(&app), "one\nthree");
    keys(&mut app, "u");
    assert_eq!(text(&app), "one\ntwo\nthree");
    assert_eq!(cursor(&app).0, 1);
}

#[test]
fn paste_is_undoable() {
    let mut app = app();
    keys(&mut app, "iline<Esc>yy3p");
    assert_eq!(text(&app), "line\nline\nline\nline");
    keys(&mut app, "u");
    assert_eq!(text(&app), "line");
}

#[test]
fn new_change_discards_redo() {
    let mut app = app();
    keys(&mut app, "ia<Esc>u");
    keys(&mut app, "ib<Esc>");
    keys(&mut app, "<C-r>");
    assert_eq!(text(&app), "b");
    assert_eq!(
        app.editor().message().unwrap().text,
        "Already at newest change"
    );
}

#[test]
fn movement_does_not_create_undo_steps() {
    let mut app = app();
    keys(&mut app, "ione<CR>two<Esc>");
    keys(&mut app, "kjhlwbgg");
    keys(&mut app, "u");
    assert_eq!(text(&app), "");
}

#[test]
fn undo_with_nothing_to_undo_shows_message() {
    let mut app = app();
    keys(&mut app, "u");
    assert_eq!(
        app.editor().message().unwrap().text,
        "Already at oldest change"
    );
}

/// An app editing a file whose text is `text`, for the agent's tools to
/// change. `toml` is merged over the default config.
fn on_file(toml: &str, text: &str) -> (tempfile::TempDir, std::path::PathBuf, ferra::App) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, text).unwrap();
    let mut app = common::app_with_config(toml);
    app.editor_mut().open(&path).unwrap();
    (dir, path, app)
}

/// The agent's `edit_buffer` replacing `old` with `new` in `path`.
fn agent_edits(app: &mut ferra::App, path: &std::path::Path, old: &str, new: &str) {
    app.editor_mut()
        .agent_edit_buffer(
            path.to_str().unwrap(),
            &[(old.to_string(), new.to_string(), false)],
        )
        .unwrap();
}

// As in Neovim, where a change made from outside (`nvim_buf_set_text`
// from a timer or a job) while the user is typing joins their insert's
// undo step.
#[test]
fn the_agents_edit_mid_insert_joins_the_insert() {
    let (_dir, path, mut app) = on_file("", "hello world\nsecond\n");
    keys(&mut app, "eaAB");
    agent_edits(&mut app, &path, "second", "Xsecond");
    keys(&mut app, "CD<Esc>");
    assert_eq!(text(&app), "helloABCD world\nXsecond");
    keys(&mut app, "u");
    assert_eq!(text(&app), "hello world\nsecond", "one step");
    keys(&mut app, "<C-r>");
    assert_eq!(text(&app), "helloABCD world\nXsecond");
}

#[test]
fn dot_after_the_agents_edit_mid_insert_repeats_only_whats_typed() {
    let (_dir, path, mut app) = on_file("", "hello world\nsecond\n");
    keys(&mut app, "eaAB");
    agent_edits(&mut app, &path, "second", "Xsecond");
    keys(&mut app, "CD<Esc>j0.");
    assert_eq!(text(&app), "helloABCD world\nXABCDsecond");
}

#[test]
fn typing_goes_on_where_it_was_after_the_agents_edit_earlier_on_the_line() {
    let (_dir, path, mut app) = on_file("", "hello world\n");
    keys(&mut app, "eaAB");
    agent_edits(&mut app, &path, "hello", "ZZZhello");
    keys(&mut app, "CD");
    assert_eq!(cursor(&app), (0, 12));
    keys(&mut app, "<Esc>");
    assert_eq!(text(&app), "ZZZhelloABCD world");
    keys(&mut app, "u");
    assert_eq!(text(&app), "hello world");
}

// With VS Code's keys insert mode is where the editor rests, so there's no
// insert to join: the agent's edit is a step of its own.
#[test]
fn with_vscode_keys_the_agents_edit_is_its_own_step() {
    let (_dir, path, mut app) = on_file(
        "[editor]\nkeymap = \"vscode\"\nauto-indent = false\n",
        "hello\nsecond\n",
    );
    keys(&mut app, "<End>AB");
    agent_edits(&mut app, &path, "second", "Xsecond");
    keys(&mut app, "CD");
    assert_eq!(text(&app), "helloABCD\nXsecond");
    keys(&mut app, "<C-z>");
    assert_eq!(text(&app), "helloAB\nXsecond");
    keys(&mut app, "<C-z>");
    assert_eq!(text(&app), "helloAB\nsecond");
}
