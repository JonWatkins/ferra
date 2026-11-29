//! The agent's `move_file` onto a path the
//! user has open in a new buffer not yet written (`:e new.rs`): the moved
//! buffer takes its place, so one file has one buffer; or, if the user
//! has typed in it, nothing is moved. (The tree's rename, which moves the
//! same way, is tested in `editor/file_ops.rs`.)

mod common;

use std::fs;

use common::{app_with_config, keys};

fn app() -> ferra::App {
    app_with_config("[editor]\nlsp = false\n")
}

#[test]
fn move_file_onto_the_users_unmodified_new_buffer_leaves_one_buffer() {
    let dir = tempfile::tempdir().unwrap();
    let (from, to) = (dir.path().join("old.rs"), dir.path().join("new.rs"));
    fs::write(&from, "fn main() {}\n").unwrap();
    let mut app = app();
    app.open(&to);
    let before = app.editor().buffer_count();

    let (said, _) = app
        .editor_mut()
        .agent_move_file(1, from.to_str().unwrap(), to.to_str().unwrap())
        .unwrap()
        .expect("no language server to ask");
    assert!(said.starts_with("Moved"), "{said}");
    assert_eq!(fs::read_to_string(&to).unwrap(), "fn main() {}\n");
    // One buffer for new.rs, with the moved text, shown where the user's was.
    let editor = app.editor();
    let id = editor.find_open_path(&to).unwrap();
    assert_eq!(editor.document.id(), id);
    assert_eq!(editor.document.buffer().text(), "fn main() {}");
    assert_eq!(
        editor
            .buffers()
            .iter()
            .filter(|b| b.name.ends_with("new.rs"))
            .count(),
        1
    );
    assert_eq!(
        editor.buffer_count(),
        before,
        "the agent's buffer took its place"
    );
}

#[test]
fn move_file_refuses_a_path_open_with_the_users_typing() {
    let dir = tempfile::tempdir().unwrap();
    let (from, to) = (dir.path().join("old.rs"), dir.path().join("new.rs"));
    fs::write(&from, "fn main() {}\n").unwrap();
    let mut app = app();
    app.open(&to);
    keys(&mut app, "ihello<Esc>");

    let error = app
        .editor_mut()
        .agent_move_file(1, from.to_str().unwrap(), to.to_str().unwrap())
        .unwrap_err();
    assert!(error.contains("unsaved"), "{error}");
    assert!(
        from.exists() && !to.exists(),
        "nothing moved under the user's text"
    );
    let document = &app.editor().document;
    assert_eq!(document.buffer().text(), "hello");
    assert!(document.is_modified());
}
