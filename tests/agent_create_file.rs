//! The agent's `create_file` on a path the user has open in a new buffer
//! not yet written (`:e new.rs`): the buffer gets the agent's text, or,
//! if the user has typed in it, nothing is created.

mod common;

use std::fs;

use common::{app, keys};

#[test]
fn create_file_fills_the_users_unmodified_new_buffer() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("new.rs");
    let mut app = app();
    app.open(&path);
    let id = app.editor().document.id();

    let (said, changed) = app
        .editor_mut()
        .agent_create_file(path.to_str().unwrap(), "fn main() {}\n")
        .unwrap();
    assert!(said.starts_with("Created"), "{said}");
    assert_eq!(changed, vec![id]);
    assert_eq!(fs::read_to_string(&path).unwrap(), "fn main() {}\n");
    // The buffer has it now, not its old (empty) text, and is saved.
    let document = &app.editor().document;
    assert_eq!(document.id(), id);
    assert_eq!(document.buffer().text(), "fn main() {}");
    assert!(!document.is_modified());
}

#[test]
fn create_file_refuses_a_path_open_with_the_users_typing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("new.rs");
    let mut app = app();
    app.open(&path);
    keys(&mut app, "ihello<Esc>");

    let error = app
        .editor_mut()
        .agent_create_file(path.to_str().unwrap(), "fn main() {}\n")
        .unwrap_err();
    assert!(error.contains("unsaved"), "{error}");
    assert!(!path.exists(), "nothing created under the user's text");
    let document = &app.editor().document;
    assert_eq!(document.buffer().text(), "hello");
    assert!(document.is_modified());
}
