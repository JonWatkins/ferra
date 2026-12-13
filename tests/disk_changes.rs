//! Files changed by other programs while open, end to end: reloading
//! unmodified buffers, warning about modified ones, and `:w`/`:w!`/`:e!`.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use common::{app_with_config, cursor, keys, text};
use ferra::App;

fn message(app: &App) -> String {
    app.editor()
        .message()
        .map(|m| m.text.clone())
        .unwrap_or_default()
}

/// Writes `contents` as another program would, with a modified time
/// clearly after anything the editor has seen.
fn change_externally(path: &Path, contents: &str, seconds_later: u64) {
    fs::write(path, contents).unwrap();
    let later = SystemTime::now() + Duration::from_secs(seconds_later);
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(later)
        .unwrap();
}

fn setup(contents: &str) -> (tempfile::TempDir, PathBuf, App) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.txt");
    fs::write(&path, contents).unwrap();
    let mut app = app_with_config("");
    app.open(&path);
    (dir, path, app)
}

#[test]
fn an_unmodified_buffer_reloads_when_focus_returns() {
    let (_dir, path, mut app) = setup("one\ntwo\nthree\n");
    keys(&mut app, "jj");
    change_externally(&path, "one\ntwo\nthree\nfour\n", 5);
    app.handle_focus_gained();
    assert_eq!(text(&app), "one\ntwo\nthree\nfour");
    assert_eq!(cursor(&app), (2, 0), "the cursor stays on its line");
    assert!(
        message(&app).ends_with("reloaded: changed on disk"),
        "{}",
        message(&app)
    );
    assert!(!app.editor().document.is_modified());

    keys(&mut app, "u");
    assert_eq!(text(&app), "one\ntwo\nthree", "u undoes the reload");
}

#[test]
fn nothing_happens_when_nothing_changed() {
    let (_dir, _path, mut app) = setup("same\n");
    app.handle_focus_gained();
    assert_eq!(text(&app), "same");
    assert!(!message(&app).contains("reloaded"));
}

#[test]
fn a_modified_buffer_gets_a_warning_once() {
    let (_dir, path, mut app) = setup("mine\n");
    keys(&mut app, "A!<Esc>");
    change_externally(&path, "theirs\n", 5);
    app.handle_focus_gained();
    assert_eq!(text(&app), "mine!", "your changes are kept");
    assert_eq!(
        message(&app),
        format!(
            "\"{}\" changed on disk: :e! loads it, :w! keeps your version",
            path.display()
        )
    );

    keys(&mut app, ":noh<CR>");
    app.handle_focus_gained();
    assert!(!message(&app).contains("changed on disk"), "not repeated");

    keys(&mut app, ":w<CR>");
    assert!(
        message(&app).contains("has changed on disk"),
        "{}",
        message(&app)
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "theirs\n");
}

#[test]
fn force_write_keeps_your_version() {
    let (_dir, path, mut app) = setup("mine\n");
    keys(&mut app, "A!<Esc>");
    change_externally(&path, "theirs\n", 5);
    app.handle_focus_gained();
    keys(&mut app, ":w!<CR>");
    assert_eq!(fs::read_to_string(&path).unwrap(), "mine!\n");
    app.handle_focus_gained();
    assert!(
        message(&app).ends_with("written"),
        "no warning after saving"
    );
}

#[test]
fn edit_bang_loads_theirs_and_u_brings_yours_back() {
    let (_dir, path, mut app) = setup("mine\n");
    keys(&mut app, "A!<Esc>");
    change_externally(&path, "theirs\n", 5);
    keys(&mut app, ":e!<CR>");
    assert_eq!(text(&app), "theirs");
    assert!(!app.editor().document.is_modified());
    keys(&mut app, "u");
    assert_eq!(text(&app), "mine!");
}

#[test]
fn a_deleted_file_is_reported_and_w_writes_it_again() {
    let (_dir, path, mut app) = setup("keep me\n");
    fs::remove_file(&path).unwrap();
    app.handle_focus_gained();
    assert_eq!(text(&app), "keep me", "the buffer is left alone");
    assert!(
        message(&app).contains("was deleted on disk"),
        "{}",
        message(&app)
    );
    keys(&mut app, ":w<CR>");
    assert_eq!(fs::read_to_string(&path).unwrap(), "keep me\n");
}

#[test]
fn switching_to_a_buffer_checks_its_file() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.txt");
    let b = dir.path().join("b.txt");
    fs::write(&a, "a1\n").unwrap();
    fs::write(&b, "b1\n").unwrap();
    let mut app = app_with_config("");
    app.open(&a);
    keys(&mut app, &format!(":e {}<CR>", b.display()));
    change_externally(&a, "a2\n", 5);
    keys(&mut app, ":b #<CR>");
    assert_eq!(text(&app), "a2");
    assert!(message(&app).contains("reloaded"), "{}", message(&app));
}

#[test]
fn checktime_reloads_every_buffer() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.txt");
    let b = dir.path().join("b.txt");
    fs::write(&a, "a1\n").unwrap();
    fs::write(&b, "b1\n").unwrap();
    let mut app = app_with_config("");
    app.open(&a);
    keys(&mut app, &format!(":e {}<CR>", b.display()));
    change_externally(&a, "a2\n", 5);
    change_externally(&b, "b2\n", 5);
    keys(&mut app, ":checktime<CR>");
    assert_eq!(message(&app), "2 buffers reloaded: changed on disk");
    assert_eq!(text(&app), "b2");
    keys(&mut app, ":b #<CR>");
    assert_eq!(text(&app), "a2");
}

#[test]
fn a_file_created_for_a_new_buffer_is_loaded() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("later.txt");
    let mut app = app_with_config("");
    app.open(&path);
    assert_eq!(text(&app), "");
    change_externally(&path, "made elsewhere\n", 5);
    app.handle_focus_gained();
    assert_eq!(text(&app), "made elsewhere");
}

#[test]
fn marks_outside_the_changed_part_stay_put() {
    let (_dir, path, mut app) = setup("a\nb\nc\nd\n");
    keys(&mut app, "Gma");
    change_externally(&path, "a\nB\nc\nd\n", 5);
    app.handle_focus_gained();
    keys(&mut app, "gg'a");
    assert_eq!(cursor(&app), (3, 0));
}

#[test]
fn watching_reloads_an_unmodified_buffer_without_focus_changing() {
    let (_dir, path, mut app) = setup("one\n");
    change_externally(&path, "one\ntwo\n", 5);
    app.check_files_while_idle();
    assert_eq!(text(&app), "one\ntwo");
    assert!(
        message(&app).ends_with("notes.txt\" reloaded: changed on disk"),
        "{}",
        message(&app)
    );
    keys(&mut app, "u");
    assert_eq!(text(&app), "one", "u brings back what was there");
}

#[test]
fn watching_waits_until_normal_mode_between_commands() {
    let (_dir, path, mut app) = setup("one\n");
    keys(&mut app, "i");
    change_externally(&path, "two\n", 5);
    app.check_files_while_idle();
    assert_eq!(text(&app), "one", "not in the middle of inserting");
    keys(&mut app, "<Esc>d");
    app.check_files_while_idle();
    assert_eq!(text(&app), "one", "not with an operator pending");
    keys(&mut app, "<Esc>");
    app.check_files_while_idle();
    assert_eq!(text(&app), "two");
}

#[test]
fn watching_reloads_while_typing_to_the_agent_or_in_the_terminal() {
    // That's when the agent (or a command) changes files from a shell.
    let (_dir, path, mut app) = setup("one\n");
    app.editor_mut().set_mode(ferra::editor::Mode::Agent);
    change_externally(&path, "two\n", 5);
    app.check_files_while_idle();
    assert_eq!(text(&app), "two");
    app.editor_mut().set_mode(ferra::editor::Mode::Terminal);
    change_externally(&path, "three\n", 10);
    app.check_files_while_idle();
    assert_eq!(text(&app), "three");
}

#[test]
fn watching_warns_about_a_modified_buffer_once() {
    let (_dir, path, mut app) = setup("one\n");
    keys(&mut app, "Ax<Esc>");
    change_externally(&path, "two\n", 5);
    app.check_files_while_idle();
    assert_eq!(text(&app), "onex", "your changes are kept");
    assert!(
        message(&app).contains("changed on disk"),
        "{}",
        message(&app)
    );
    keys(&mut app, ":echo<CR>");
    app.check_files_while_idle();
    assert!(!message(&app).contains("changed on disk"), "said once");
}

#[test]
fn watching_can_be_turned_off() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.txt");
    fs::write(&path, "one\n").unwrap();
    let mut app = app_with_config("[editor]\nwatch-files = false");
    app.open(&path);
    change_externally(&path, "two\n", 5);
    app.check_files_while_idle();
    assert_eq!(text(&app), "one");
    app.handle_focus_gained();
    assert_eq!(text(&app), "two", "focus still checks");
}

/// Updates the app (as the event loop does each time it's woken) until
/// `done`, for up to a few seconds. Whether it got there.
fn update_until(app: &mut App, done: impl Fn(&App) -> bool) -> bool {
    update_for(app, Duration::from_secs(5), done)
}

fn update_for(app: &mut App, wait: Duration, done: impl Fn(&App) -> bool) -> bool {
    let until = std::time::Instant::now() + wait;
    while std::time::Instant::now() < until {
        app.update();
        if done(app) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

#[test]
fn the_system_says_when_an_open_file_changes() {
    let (_dir, path, mut app) = setup("one\n");
    app.watch_files();
    app.update();
    change_externally(&path, "two\n", 5);
    assert!(update_until(&mut app, |app| text(app) == "two"), "reloaded");
    // And again: the folder's still watched after a reload.
    change_externally(&path, "three\n", 10);
    assert!(
        update_until(&mut app, |app| text(app) == "three"),
        "reloaded again"
    );
}

#[test]
fn a_change_heard_mid_insert_lands_after_it() {
    let (_dir, path, mut app) = setup("one\n");
    app.watch_files();
    app.update();
    keys(&mut app, "i");
    change_externally(&path, "two\n", 5);
    assert!(
        !update_for(&mut app, Duration::from_millis(500), |app| text(app)
            != "one"),
        "not in the middle of inserting"
    );
    keys(&mut app, "<Esc>");
    app.update();
    assert_eq!(text(&app), "two", "as soon as it's over");
}

/// Watches `path`'s folder, goes where `go` takes focus, changes the file
/// and expects the buffer to reload without leaving.
fn reloads_with_focus_in(app: &mut App, path: &Path, go: &str, mode: ferra::editor::Mode) {
    app.watch_files();
    app.update();
    keys(app, go);
    assert_eq!(app.editor().mode(), mode);
    change_externally(path, "two\n", 5);
    assert!(update_until(app, |app| text(app) == "two"), "reloaded");
    assert_eq!(app.editor().mode(), mode, "still there");
}

#[test]
fn an_open_file_reloads_with_focus_in_the_tree() {
    let (_dir, path, mut app) = setup("one\n");
    reloads_with_focus_in(&mut app, &path, "<Space>e", ferra::editor::Mode::Sidebar);
}

#[test]
fn an_open_file_reloads_with_focus_in_the_problems_panel() {
    let (_dir, path, mut app) = setup("one\n");
    reloads_with_focus_in(&mut app, &path, ":problems<CR>", ferra::editor::Mode::Panel);
}

#[test]
fn an_open_file_reloads_with_focus_in_the_git_view() {
    let dir = tempfile::tempdir().unwrap();
    let ok = std::process::Command::new("git")
        .arg("-C")
        .arg(dir.path())
        .args(["init", "-q"])
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        eprintln!("git isn't available: skipped");
        return;
    }
    let path = dir.path().join("notes.txt");
    fs::write(&path, "one\n").unwrap();
    let mut app = app_with_config("");
    app.open(&path);
    reloads_with_focus_in(&mut app, &path, "<Space>g", ferra::editor::Mode::Git);
}

#[test]
fn a_file_opened_later_is_watched_too() {
    let (dir, _path, mut app) = setup("one\n");
    app.watch_files();
    app.update();
    let other = dir.path().join("sub").join("other.txt");
    fs::create_dir(other.parent().unwrap()).unwrap();
    fs::write(&other, "a\n").unwrap();
    app.open(&other);
    app.update();
    change_externally(&other, "b\n", 5);
    assert!(update_until(&mut app, |app| text(app) == "b"));
}

#[test]
fn the_agents_check_leaves_the_active_buffer_while_the_user_is_mid_command() {
    // The agent's shell ran a formatter; its next tool call checks the disk.
    let (_dir, path, mut app) = setup("one\ntwo\nthree\n");
    for pending in ["v", "d"] {
        keys(&mut app, pending);
        change_externally(&path, &format!("{pending}\none\ntwo\nthree\n"), 5);
        app.update();
        app.editor_mut().check_disk_changes_for_agent();
        assert_eq!(text(&app), "one\ntwo\nthree", "after {pending}");
        keys(&mut app, "<Esc>");
    }
    // Resting again: the next call reloads it, without a message of its own.
    app.update();
    app.editor_mut().check_disk_changes_for_agent();
    assert_eq!(text(&app), "d\none\ntwo\nthree");
    assert!(!message(&app).contains("reloaded"), "{}", message(&app));
}

/// Sets the file's permissions, as `chmod` would.
#[cfg(unix)]
fn chmod(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    // A moment later, so the inode's change time moves.
    std::thread::sleep(Duration::from_millis(20));
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

/// Root may write anything, so a `chmod` doesn't make a file read-only.
#[cfg(unix)]
fn is_root() -> bool {
    unsafe { libc::geteuid() == 0 }
}

#[cfg(unix)]
#[test]
fn a_permission_change_alone_doesnt_reload_an_unmodified_buffer() {
    let (_dir, path, mut app) = setup("one\ntwo\n");
    chmod(&path, 0o444);
    app.handle_focus_gained();
    assert!(
        !message(&app).contains("changed on disk"),
        "{}",
        message(&app)
    );
    if !is_root() {
        assert_eq!(
            message(&app),
            format!("\"{}\" is now read-only", path.display())
        );
    }
    chmod(&path, 0o644);
    app.handle_focus_gained();
    if !is_root() {
        assert_eq!(
            message(&app),
            format!("\"{}\" is writable again", path.display())
        );
    }
    keys(&mut app, "u");
    assert_eq!(text(&app), "one\ntwo", "no reload to undo");
}

#[cfg(unix)]
#[test]
fn a_permission_change_alone_isnt_a_conflict_with_unsaved_edits() {
    let (_dir, path, mut app) = setup("mine\n");
    keys(&mut app, "A!<Esc>");
    chmod(&path, 0o444);
    app.handle_focus_gained();
    chmod(&path, 0o644);
    app.handle_focus_gained();
    assert!(
        !message(&app).contains("changed on disk"),
        "{}",
        message(&app)
    );
    assert_eq!(text(&app), "mine!", "your changes are kept");
    keys(&mut app, ":w<CR>");
    assert!(message(&app).ends_with("written"), "{}", message(&app));
    assert_eq!(fs::read_to_string(&path).unwrap(), "mine!\n");
}

#[cfg(unix)]
#[test]
fn a_same_size_edit_that_puts_the_modified_time_back_still_reloads() {
    let (_dir, path, mut app) = setup("one\n");
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    std::thread::sleep(Duration::from_millis(20));
    fs::write(&path, "two\n").unwrap();
    // As `touch -r` would.
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    app.handle_focus_gained();
    assert_eq!(text(&app), "two");
    assert!(
        message(&app).ends_with("reloaded: changed on disk"),
        "{}",
        message(&app)
    );
}
