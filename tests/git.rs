//! Git end to end: a real repository, the gutter's marks, the status line,
//! `]c`/`[c`, and changes staged elsewhere showing up.

mod common;

use std::path::Path;
use std::process::{Command, Stdio};

use common::{app, cursor, keys, render, text};
use ratatui::{Terminal, backend::TestBackend, style::Color};

fn git(dir: &Path, args: &[&str]) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// A repository with `code.txt` (five lines) committed on `main`.
fn repo() -> Option<tempfile::TempDir> {
    let dir = tempfile::tempdir().ok()?;
    // `symbolic-ref`, not `init -b` (git 2.28): the tests run on older git.
    if !(git(dir.path(), &["init", "-q"])
        && git(dir.path(), &["symbolic-ref", "HEAD", "refs/heads/main"]))
    {
        return None;
    }
    std::fs::write(dir.path().join("code.txt"), "one\ntwo\nthree\nfour\nfive\n").ok()?;
    let ok = git(dir.path(), &["add", "."])
        && git(
            dir.path(),
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-q",
                "-m",
                "x",
            ],
        );
    ok.then_some(dir)
}

#[test]
fn edits_are_marked_in_the_gutter_and_counted_in_the_status_line() {
    let Some(dir) = repo() else {
        eprintln!("git isn't available: skipped");
        return;
    };
    let mut app = app();
    keys(
        &mut app,
        &format!(":e {}<CR>", dir.path().join("code.txt").display()),
    );
    let screen = render(&mut app, 60, 10);
    assert!(
        screen.rows.join("\n").contains("⎇ main"),
        "{}",
        screen.rows.join("\n")
    );
    assert!(!screen.rows.join("").contains('▎'), "nothing changed yet");

    // Change the first line, remove the third, add one at the end.
    keys(&mut app, "ccONE<Esc>jjddGosix<Esc>");
    let screen = render(&mut app, 60, 10);
    let rows = screen.rows.join("\n");
    assert!(screen.rows[0].contains("▎ONE"), "{rows}");
    assert!(screen.rows[1].contains("▁two"), "removed below it: {rows}");
    assert!(screen.rows[4].contains("▎six"), "{rows}");
    assert!(rows.contains("+1 ~1 -1"), "{rows}");

    keys(&mut app, "gg]c");
    assert_eq!(cursor(&app).0, 1);
    keys(&mut app, "]c");
    assert_eq!(cursor(&app).0, 4);
    keys(&mut app, "[c");
    assert_eq!(cursor(&app).0, 1);
}

#[test]
fn staging_elsewhere_shows_when_the_editor_comes_back() {
    let Some(dir) = repo() else {
        return;
    };
    let path = dir.path().join("code.txt");
    let mut app = app();
    keys(&mut app, &format!(":e {}<CR>", path.display()));
    keys(&mut app, "ccONE<Esc>:w<CR>");
    assert!(render(&mut app, 60, 10).rows[0].contains("▎ONE"));
    // `git add` in another terminal, then back to the editor.
    assert!(git(dir.path(), &["add", "code.txt"]));
    app.handle_focus_gained();
    assert!(
        !render(&mut app, 60, 10).rows[0].contains('▎'),
        "staged: no change"
    );
}

#[test]
fn outside_a_repository_there_is_nothing() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "x\n").unwrap();
    let mut app = common::app_with_config("[editor]\ngit = true");
    keys(
        &mut app,
        &format!(":e {}<CR>", dir.path().join("a.txt").display()),
    );
    keys(&mut app, "ccchanged<Esc>]c");
    let screen = render(&mut app, 60, 10);
    assert!(!screen.rows.join("").contains('▎'));
    assert_eq!(
        app.editor().message().map(|m| m.text.as_str()),
        Some("No changes")
    );
}

fn sidebar_text(app: &mut ferra::App) -> String {
    render(app, 70, 16)
        .rows
        .iter()
        .map(|r| r.chars().take(37).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn source_control_lists_stages_commits_and_discards() {
    let Some(dir) = repo() else {
        return;
    };
    let path = dir.path().join("code.txt");
    std::fs::write(dir.path().join("notes.md"), "notes\n").unwrap();
    let mut app = app();
    keys(&mut app, &format!(":e {}<CR>", path.display()));
    keys(&mut app, "ccONE<Esc>:w<CR>:git_view<CR>");
    let shown = sidebar_text(&mut app);
    // The views' tabs (all four fit at the sidebar's width).
    assert!(shown.contains("Files   Search   Git   Outline"), "{shown}");
    assert!(shown.contains("SOURCE CONTROL"), "{shown}");
    assert!(shown.contains("CHANGES (2)"), "{shown}");
    assert!(shown.contains("M code.txt"), "{shown}");
    assert!(shown.contains("U notes.md"), "{shown}");
    // The agent's told which file's selected, with each message.
    keys(&mut app, "gg");
    let context = app.editor().agent_context().unwrap();
    assert!(
        context.contains("\nSource Control view: selected code.txt (not staged)"),
        "{context}"
    );

    // The first file (code.txt): stage it, then commit.
    keys(&mut app, "ggs");
    let shown = sidebar_text(&mut app);
    assert!(
        shown.contains("STAGED (1)") && shown.contains("CHANGES (1)"),
        "{shown}"
    );
    keys(&mut app, "c");
    assert_eq!(app.editor().mode(), ferra::editor::Mode::Input);
    keys(&mut app, "Shout the first line<CR>");
    let message = app
        .editor()
        .message()
        .map(|m| m.text.clone())
        .unwrap_or_default();
    assert!(
        message.starts_with("Committed ") && message.ends_with(": Shout the first line"),
        "{message}"
    );
    let shown = sidebar_text(&mut app);
    assert!(!shown.contains("STAGED"), "{shown}");
    let screen = render(&mut app, 70, 16).rows.join("\n");
    assert!(
        !screen.lines().next().unwrap().contains('▎'),
        "committed: no changes in the gutter\n{screen}"
    );

    // Discard asks first.
    keys(&mut app, "x");
    assert_eq!(app.editor().mode(), ferra::editor::Mode::Popup);
    keys(&mut app, "n");
    assert!(dir.path().join("notes.md").exists());
    keys(&mut app, "xy");
    assert!(!dir.path().join("notes.md").exists(), "untracked: deleted");
    assert!(sidebar_text(&mut app).contains("No changes"));
}

#[test]
fn committing_with_nothing_staged_says_so() {
    let Some(dir) = repo() else {
        return;
    };
    let mut app = app();
    keys(
        &mut app,
        &format!(":e {}<CR>", dir.path().join("code.txt").display()),
    );
    keys(&mut app, ":git_view<CR>c");
    let message = app
        .editor()
        .message()
        .map(|m| m.text.clone())
        .unwrap_or_default();
    assert!(message.starts_with("Nothing staged"), "{message}");
}

#[test]
fn the_git_view_stages_a_hunk_commits_and_shows_commits() {
    let Some(dir) = repo() else {
        return;
    };
    let path = dir.path().join("code.txt");
    let lines: Vec<String> = (1..=20).map(|n| format!("line {n}")).collect();
    std::fs::write(&path, lines.join("\n") + "\n").unwrap();
    assert!(git(dir.path(), &["add", "."]));
    assert!(git(
        dir.path(),
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "-m",
            "twenty lines"
        ]
    ));
    let mut changed = lines.clone();
    changed[1] = "LINE 2".into();
    changed[17] = "LINE 18".into();
    std::fs::write(&path, changed.join("\n") + "\n").unwrap();

    let mut app = app();
    keys(&mut app, &format!(":e {}<CR><Space>g", path.display()));
    assert_eq!(app.editor().mode(), ferra::editor::Mode::Git);
    let shown = render(&mut app, 110, 30).rows.join("\n");
    for part in [
        "[1] Files",
        "[2] Branches (1)",
        "[3] Commits",
        "[4] code.txt (unstaged)",
        "* main",
        "+LINE 2",
        "+LINE 18",
        "twenty lines",
    ] {
        assert!(shown.contains(part), "{part}: {shown}");
    }

    // Into the diff, the second hunk, staged on its own.
    keys(&mut app, "<CR>js");
    let out = Command::new("git")
        .arg("-C")
        .arg(dir.path())
        .args(["status", "--porcelain"])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "MM code.txt\n");
    keys(&mut app, "<Esc>");
    let shown = render(&mut app, 110, 30).rows.join("\n");
    assert!(
        shown.contains("STAGED (1)") && shown.contains("CHANGES (1)"),
        "{shown}"
    );

    // Commit it from here, and stay here.
    keys(&mut app, "cjust line 18<CR>");
    assert_eq!(app.editor().mode(), ferra::editor::Mode::Git);
    let shown = render(&mut app, 110, 30).rows.join("\n");
    assert!(shown.contains("just line 18"), "in the commits: {shown}");

    // A click on the older commit shows it.
    let screen = render(&mut app, 110, 30);
    let (y, row) = screen
        .rows
        .iter()
        .enumerate()
        .find(|(_, r)| r.contains("twenty lines"))
        .unwrap();
    let x = row[..row.find("twenty").unwrap()].chars().count() as u16;
    app.handle_mouse(crossterm::event::MouseEvent {
        kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: x,
        row: y as u16,
        modifiers: crossterm::event::KeyModifiers::NONE,
    });
    app.editor_mut().git_gui_wait();
    let gui = app.editor().git_gui().unwrap();
    assert!(gui.diff_title.starts_with("Commit "), "{}", gui.diff_title);
    assert!(
        gui.diff.lines.iter().any(|(_, l)| l == "+line 20"),
        "its diff"
    );

    keys(&mut app, "q");
    assert_eq!(app.editor().mode(), ferra::editor::Mode::Normal);
    assert!(app.editor().git_gui().is_none());
}

/// Waits for a background fetch, pull or push to finish.
fn wait_for_job(app: &mut ferra::App) {
    let start = std::time::Instant::now();
    while app.editor().git_job_running() && start.elapsed() < std::time::Duration::from_secs(20) {
        app.update();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(!app.editor().git_job_running(), "the job finished");
}

fn message(app: &ferra::App) -> String {
    app.editor()
        .message()
        .map(|m| m.text.clone())
        .unwrap_or_default()
}

#[test]
fn branches_and_pushing_from_the_git_view() {
    let Some(dir) = repo() else {
        return;
    };
    let remote = tempfile::tempdir().unwrap();
    let bare = remote.path().join("origin.git");
    assert!(git(
        remote.path(),
        &["init", "-q", "--bare", bare.to_str().unwrap()]
    ));
    assert!(git(&bare, &["symbolic-ref", "HEAD", "refs/heads/main"]));
    assert!(git(
        dir.path(),
        &["remote", "add", "origin", bare.to_str().unwrap()]
    ));

    let path = dir.path().join("code.txt");
    let mut app = app();
    keys(&mut app, &format!(":e {}<CR><Space>g", path.display()));

    // The first push sets the upstream.
    keys(&mut app, "P");
    wait_for_job(&mut app);
    assert_eq!(message(&app), "Pushed");
    let local = |args: &[&str]| git(dir.path(), args);
    assert!(local(&[
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "local"
    ]));
    keys(&mut app, "R");
    keys(&mut app, "q");
    let shown = render(&mut app, 80, 8).rows.join("\n");
    assert!(shown.contains("⎇ main ↑1"), "{shown}");
    keys(&mut app, "<Space>gP");
    wait_for_job(&mut app);
    keys(&mut app, "q");
    assert!(!render(&mut app, 80, 8).rows.join("\n").contains('↑'));

    // A new branch, back to main, and deleting it.
    keys(&mut app, "<Space>g2nfeature<CR>");
    assert_eq!(app.editor().git_branch(), Some("feature"));
    assert_eq!(app.editor().mode(), ferra::editor::Mode::Git);
    keys(&mut app, "2");
    let gui = app.editor().git_gui().unwrap();
    assert_eq!(gui.branches[0].name, "feature", "the current one first");
    keys(&mut app, "j<CR>");
    assert_eq!(app.editor().git_branch(), Some("main"));
    keys(&mut app, "2");
    let index = app
        .editor()
        .git_gui()
        .unwrap()
        .branches
        .iter()
        .position(|b| b.name == "feature")
        .unwrap();
    for _ in 0..index {
        keys(&mut app, "j");
    }
    keys(&mut app, "dy");
    assert_eq!(message(&app), "Deleted feature");
    assert_eq!(app.editor().git_gui().unwrap().branches.len(), 1);
    keys(&mut app, "q");

    // Not with unsaved changes.
    assert!(local(&["branch", "other"]));
    keys(&mut app, "ccchanged<Esc>:git_switch other<CR>");
    assert!(
        message(&app).starts_with("Save or undo the unsaved changes first"),
        "{}",
        message(&app)
    );
    keys(&mut app, "u:git_branch<CR>");
    assert_eq!(app.editor().mode(), ferra::editor::Mode::Picker);
    keys(&mut app, "other<CR>");
    assert_eq!(app.editor().git_branch(), Some("other"));
}

/// Runs the blame's ticks (as the event loop does) until `done`, or 5s.
fn blame_until(app: &mut ferra::App, done: impl Fn(&ferra::App) -> bool) {
    let start = std::time::Instant::now();
    while !done(app) && start.elapsed() < std::time::Duration::from_secs(5) {
        app.update();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn blame_shown(app: &ferra::App) -> Option<(usize, String)> {
    app.editor()
        .document
        .virtual_text()
        .iter()
        .find(|v| v.source == "blame")
        .map(|v| (v.at.row, v.text.clone()))
}

#[test]
fn the_cursors_line_is_blamed_after_it() {
    let Some(dir) = repo() else {
        return;
    };
    let mut app = app();
    keys(
        &mut app,
        &format!(":e {}<CR>j", dir.path().join("code.txt").display()),
    );
    blame_until(&mut app, |a| blame_shown(a).is_some());
    let (row, text) = blame_shown(&app).expect("blamed");
    assert_eq!(row, 1);
    assert!(text.starts_with("t, ") && text.ends_with(" • x"), "{text}");
    let screen = render(&mut app, 80, 6);
    assert!(screen.rows[1].contains("two  t, "), "{:?}", screen.rows);

    // A line added and not saved isn't committed.
    keys(&mut app, "onew line<Esc>");
    blame_until(&mut app, |a| blame_shown(a).is_some_and(|(r, _)| r == 2));
    assert_eq!(blame_shown(&app).unwrap().1, "You • not committed yet");

    // Insert mode hides it; so does turning it off.
    keys(&mut app, "A");
    app.update();
    assert_eq!(blame_shown(&app), None);
    keys(&mut app, "<Esc>:git_blame<CR>");
    // Past the time it'd have been asked for.
    for _ in 0..30 {
        app.update();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(blame_shown(&app), None);
}

#[test]
fn amending_and_stashing_from_the_git_view() {
    let Some(dir) = repo() else {
        return;
    };
    let path = dir.path().join("code.txt");
    let mut app = app();
    keys(&mut app, &format!(":e {}<CR>", path.display()));

    // Amend: the last message to edit, and the staged change goes in.
    std::fs::write(&path, "one\ntwo\nthree\nfour\nfive\nsix\n").unwrap();
    assert!(git(dir.path(), &["add", "code.txt"]));
    keys(&mut app, ":e!<CR><Space>gC");
    assert_eq!(app.editor().mode(), ferra::editor::Mode::Input);
    let input = app.editor().input_box().unwrap();
    assert_eq!(input.field.text(), "x", "the last message");
    assert!(!input.field.is_selected(), "to edit, not type over");
    keys(&mut app, ", now with six<CR>");
    assert!(
        message(&app).ends_with(": x, now with six"),
        "{}",
        message(&app)
    );
    assert_eq!(
        app.editor().mode(),
        ferra::editor::Mode::Git,
        "back in the view"
    );
    let gui = app.editor().git_gui().unwrap();
    assert_eq!(gui.commits.len(), 1, "still one commit");
    assert_eq!(gui.commits[0].subject, "x, now with six");

    // `:` in the view comes back to it too.
    keys(&mut app, ":git_refresh<CR>");
    assert_eq!(app.editor().mode(), ferra::editor::Mode::Git);

    // Stash: changes (an untracked file too) put away, and back.
    std::fs::write(&path, "changed\n").unwrap();
    std::fs::write(dir.path().join("notes.md"), "notes\n").unwrap();
    keys(&mut app, "R");
    keys(&mut app, "zwip<CR>");
    assert_eq!(message(&app), "Stashed your changes (Z puts them back)");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "one\ntwo\nthree\nfour\nfive\nsix\n"
    );
    assert!(!dir.path().join("notes.md").exists());
    assert_eq!(
        common::text(&app),
        "one\ntwo\nthree\nfour\nfive\nsix",
        "the open file follows"
    );
    keys(&mut app, "Z");
    assert_eq!(app.editor().mode(), ferra::editor::Mode::Picker);
    keys(&mut app, "<CR>");
    assert_eq!(message(&app), "Put back stash@{0}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "changed\n");
    assert!(dir.path().join("notes.md").exists());
    assert_eq!(app.editor().mode(), ferra::editor::Mode::Git);
    keys(&mut app, "Z");
    assert_eq!(message(&app), "No stashes");

    // Not with unsaved changes.
    keys(&mut app, "q:e!<CR>ccedited<Esc><Space>gz");
    assert!(
        message(&app).starts_with("Save or undo the unsaved changes first"),
        "{}",
        message(&app)
    );
}

#[test]
fn a_files_history_follows_renames_and_shows_only_that_file() {
    let Some(dir) = repo() else {
        return;
    };
    let commit = |message: &str| {
        assert!(git(dir.path(), &["add", "-A"]));
        assert!(git(
            dir.path(),
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-q",
                "-m",
                message,
            ],
        ));
    };
    // Another file changes in the same commit; the history doesn't show it.
    std::fs::write(dir.path().join("code.txt"), "one\nTWO\nthree\nfour\nfive\n").unwrap();
    std::fs::write(dir.path().join("other.txt"), "other\n").unwrap();
    commit("shout two");
    assert!(git(dir.path(), &["mv", "code.txt", "main.txt"]));
    commit("rename");
    std::fs::write(dir.path().join("other.txt"), "other, changed\n").unwrap();
    commit("only other");

    let path = dir.path().join("main.txt");
    let mut app = app();
    keys(&mut app, &format!(":e {}<CR><Space>l", path.display()));
    assert_eq!(app.editor().mode(), ferra::editor::Mode::Git);
    app.editor_mut().git_gui_wait();
    let gui = app.editor().git_gui().unwrap();
    assert_eq!(gui.history.as_deref(), Some("main.txt"));
    let subjects: Vec<&str> = gui.commits.iter().map(|c| c.subject.as_str()).collect();
    assert_eq!(subjects, ["rename", "shout two", "x"], "through the rename");
    assert_eq!(gui.history_names, ["main.txt", "code.txt", "code.txt"]);
    assert!(
        gui.diff_title.starts_with("main.txt @ "),
        "{}",
        gui.diff_title
    );
    let diff: Vec<&str> = gui.diff.lines.iter().map(|(_, t)| t.as_str()).collect();
    assert!(
        diff.contains(&"rename from code.txt"),
        "the rename shows as one:\n{}",
        diff.join("\n")
    );
    let screen = render(&mut app, 100, 20).rows.join("\n");
    assert!(screen.contains("[3] History: main.txt"), "{screen}");

    // The older commit shows only this file's change. Its diff is read in
    // the background; the selection moves at once.
    keys(&mut app, "j");
    assert_eq!(app.editor().git_gui().unwrap().commit, 1);
    app.editor_mut().git_gui_wait();
    let gui = app.editor().git_gui().unwrap();
    assert!(
        gui.diff_title.starts_with("code.txt @ "),
        "{}",
        gui.diff_title
    );
    let diff: Vec<&str> = gui.diff.lines.iter().map(|(_, t)| t.as_str()).collect();
    assert!(diff.contains(&"+TWO"), "{}", diff.join("\n"));
    assert!(
        !diff.iter().any(|l| l.contains("other")),
        "{}",
        diff.join("\n")
    );

    // Back up: that one's kept, so it shows straight away.
    keys(&mut app, "k");
    assert!(!app.editor().git_gui_diff_loading());
    assert!(
        app.editor()
            .git_gui()
            .unwrap()
            .diff_title
            .starts_with("main.txt @ ")
    );
    keys(&mut app, "j");
    app.editor_mut().git_gui_wait();

    // Into the diff and out, then out of the history to the whole log.
    keys(&mut app, "<CR><Esc>");
    assert!(app.editor().git_gui().unwrap().history.is_some());
    keys(&mut app, "<Esc>");
    let gui = app.editor().git_gui().unwrap();
    assert_eq!(gui.history, None);
    assert_eq!(gui.commits.len(), 4, "the whole log");
    assert_eq!(gui.commits[0].subject, "only other");

    // `H` on a changed file in [1] Files, and `H` back.
    std::fs::write(dir.path().join("other.txt"), "again\n").unwrap();
    keys(&mut app, "R1H");
    let gui = app.editor().git_gui().unwrap();
    assert_eq!(gui.history.as_deref(), Some("other.txt"));
    assert_eq!(gui.commits.len(), 2);
    keys(&mut app, "H");
    assert_eq!(app.editor().git_gui().unwrap().history, None);

    // A file git doesn't know yet has no history.
    std::fs::write(dir.path().join("new.txt"), "new\n").unwrap();
    keys(
        &mut app,
        &format!("q:e {}<CR><Space>l", dir.path().join("new.txt").display()),
    );
    assert_eq!(message(&app), "No commits have changed new.txt yet");
    assert_eq!(
        app.editor().mode(),
        ferra::editor::Mode::Normal,
        "the view stays shut"
    );
}

#[test]
fn blaming_a_whole_file_and_opening_a_lines_commit() {
    let Some(dir) = repo() else {
        return;
    };
    let commit = |message: &str| {
        assert!(git(dir.path(), &["add", "-A"]));
        assert!(git(
            dir.path(),
            &[
                "-c",
                "user.name=sam",
                "-c",
                "user.email=s@s",
                "commit",
                "-q",
                "-m",
                message,
            ],
        ));
    };
    let path = dir.path().join("code.txt");
    std::fs::write(&path, "one\ntwo\nTHREE\nfour\nfive\n").unwrap();
    commit("shout three");

    // From a buffer, at the cursor's line, with an edit not saved.
    let mut app = app();
    keys(&mut app, &format!(":e {}<CR>3G", path.display()));
    keys(&mut app, "jA!<Esc><Space>B");
    assert_eq!(app.editor().mode(), ferra::editor::Mode::Git);
    let blame = app.editor().git_gui().unwrap().blame.as_ref().unwrap();
    assert_eq!(blame.path, "code.txt");
    assert_eq!(blame.row, 3, "at the cursor");
    assert_eq!(blame.lines.len(), 5, "no extra line for the final newline");
    let summaries: Vec<&str> = blame.lines.iter().map(|l| l.summary.as_str()).collect();
    assert_eq!(summaries, ["x", "x", "shout three", "", "x"]);
    assert!(blame.lines[3].uncommitted(), "edited, not saved");
    assert!(!blame.lines[4].uncommitted());
    assert_eq!(blame.lines[2].author, "sam");

    let screen = render(&mut app, 100, 14).rows.join("\n");
    assert!(screen.contains("Blame: code.txt"), "{screen}");
    assert!(screen.contains("Not committed yet"), "the footer: {screen}");
    assert!(screen.contains("sam now"), "author and age: {screen}");
    // A run of lines from one commit is headed once, by its summary.
    assert_eq!(screen.matches("shout three").count(), 1, "{screen}");
    assert!(screen.contains("┊"), "the uncommitted line's bar: {screen}");
    // The selected line's commit (and hash) along the bottom.
    keys(&mut app, "k");
    let hash = blame_hash(&app, 2);
    let screen = render(&mut app, 100, 14).rows.join("\n");
    assert!(
        screen.contains(&format!("{} • sam", &hash[..7])),
        "{screen}"
    );
    keys(&mut app, "j");

    // <CR> on an uncommitted line can't open anything; on a committed one,
    // its commit in the diff panel.
    keys(&mut app, "<CR>");
    assert_eq!(message(&app), "This line isn't committed yet");
    keys(&mut app, "k<CR>");
    app.editor_mut().git_gui_wait();
    let gui = app.editor().git_gui().unwrap();
    assert!(gui.blame.is_none());
    assert_eq!(gui.panel, ferra::editor::git_gui::GitPanel::Diff);
    assert_eq!(gui.commits[gui.commit].subject, "shout three");
    assert!(
        gui.diff.lines.iter().any(|(_, l)| l == "+THREE"),
        "its diff"
    );

    // Opened from a buffer: Esc goes back to it.
    keys(&mut app, "q<Space>B");
    keys(&mut app, "<Esc>");
    assert_eq!(app.editor().mode(), ferra::editor::Mode::Normal);
    assert!(app.editor().git_gui().is_none());

    // `H` from the blame: the file's history.
    keys(&mut app, "<Space>BH");
    let gui = app.editor().git_gui().unwrap();
    assert!(gui.blame.is_none());
    assert_eq!(gui.history.as_deref(), Some("code.txt"));

    // `B` on a changed file, as it is on disk; Esc back to the panels.
    keys(&mut app, ":w<CR>");
    keys(&mut app, "<Space>g1B");
    let blame = app.editor().git_gui().unwrap().blame.as_ref().unwrap();
    assert_eq!(blame.row, 0);
    assert!(blame.lines[3].uncommitted(), "saved, not committed");
    keys(&mut app, "<Esc>");
    let gui = app.editor().git_gui().unwrap();
    assert!(gui.blame.is_none(), "back to the panels");
    assert_eq!(app.editor().mode(), ferra::editor::Mode::Git);

    // Untracked files can't be blamed.
    std::fs::write(dir.path().join("new.txt"), "new\n").unwrap();
    keys(
        &mut app,
        &format!("q:e {}<CR><Space>B", dir.path().join("new.txt").display()),
    );
    assert_eq!(message(&app), "git can't blame new.txt (is it committed?)");
    assert_eq!(app.editor().mode(), ferra::editor::Mode::Normal);
}

fn blame_hash(app: &ferra::App, row: usize) -> String {
    let gui = app.editor().git_gui().unwrap();
    gui.blame.as_ref().unwrap().lines[row].hash.clone()
}

#[test]
fn a_change_side_by_side_from_the_sidebar() {
    let Some(dir) = repo() else {
        return;
    };
    let path = dir.path().join("code.txt");
    // Two changed, one added, one removed.
    std::fs::write(&path, "one\nTWO\nthree\nnew\nFIVE\n").unwrap();
    std::fs::write(&path, "one\nTWO\nthree\nfour and a bit\nnew\n").unwrap();
    let mut app = app();
    keys(&mut app, &format!(":e {}<CR>:git_view<CR>", path.display()));
    assert_eq!(app.editor().mode(), ferra::editor::Mode::Sidebar);

    // <CR> on the file: its unstaged change, the staged text on the left.
    keys(&mut app, "<CR>");
    assert_eq!(app.editor().mode(), ferra::editor::Mode::Git);
    let side = app.editor().git_gui().unwrap().side.as_ref().unwrap();
    assert_eq!(
        side.titles,
        ["code.txt (staged)", "code.txt (working copy)"]
    );
    let pairs: Vec<(Option<usize>, Option<usize>)> =
        side.rows.iter().map(|r| (r.left, r.right)).collect();
    assert_eq!(
        pairs,
        [
            (Some(0), Some(0)),
            (Some(1), Some(1)),
            (Some(2), Some(2)),
            (Some(3), Some(3)),
            (Some(4), Some(4)),
        ],
        "five lines each, level"
    );
    assert_eq!(side.changes(), [1, 3], "two runs of changes");
    assert_eq!(side.row, 1, "at the first change");

    let screen = render(&mut app, 100, 14).rows.join("\n");
    assert!(screen.contains("code.txt (staged)"), "{screen}");
    assert!(screen.contains("code.txt (working copy)"), "{screen}");
    assert!(screen.contains("change 1 of 2"), "{screen}");
    assert!(screen.contains("2 two"), "the old line: {screen}");
    assert!(screen.contains("2 TWO"), "the new: {screen}");

    keys(&mut app, "]c");
    assert_eq!(
        app.editor().git_gui().unwrap().side.as_ref().unwrap().row,
        3
    );
    keys(&mut app, "]c");
    assert_eq!(message(&app), "No more changes below");
    keys(&mut app, "[c");
    assert_eq!(
        app.editor().git_gui().unwrap().side.as_ref().unwrap().row,
        1
    );

    // Esc: back to the sidebar it came from.
    keys(&mut app, "<Esc>");
    assert_eq!(app.editor().mode(), ferra::editor::Mode::Sidebar);
    assert!(app.editor().git_gui().is_none());

    // A line added: filler on the left. Staged, HEAD's on the left.
    std::fs::write(&path, "one\ntwo\nthree\nfour\nfive\nsix\n").unwrap();
    assert!(git(dir.path(), &["add", "code.txt"]));
    keys(&mut app, ":e!<CR>:git_view<CR>R<CR>");
    let side = app.editor().git_gui().unwrap().side.as_ref().unwrap();
    assert_eq!(side.titles, ["code.txt (HEAD)", "code.txt (staged)"]);
    assert_eq!(
        side.rows.last().map(|r| (r.left, r.right)),
        Some((None, Some(5)))
    );
    let screen = render(&mut app, 100, 14).rows.join("\n");
    assert!(screen.contains("╱╱╱"), "filler: {screen}");

    // <CR> in it: the file, at that line.
    keys(&mut app, "<CR>");
    assert_eq!(app.editor().mode(), ferra::editor::Mode::Normal);
    assert!(app.editor().git_gui().is_none());
    assert_eq!(cursor(&app), (5, 0));

    // From the git view: v, and back to its panels.
    std::fs::write(&path, "one\ntwo\nthree\nfour\nfive\nsix\nseven\n").unwrap();
    keys(&mut app, ":e!<CR><Space>g1v");
    let gui = app.editor().git_gui().unwrap();
    assert!(gui.side.is_some());
    keys(&mut app, "<Esc>");
    assert!(app.editor().git_gui().unwrap().side.is_none(), "the panels");
    assert_eq!(app.editor().mode(), ferra::editor::Mode::Git);

    // :git_diff for the current file; none when nothing's changed.
    keys(&mut app, "q:git_diff<CR>");
    assert!(app.editor().git_gui().unwrap().side.is_some());
    keys(&mut app, "<Esc>");
    assert_eq!(app.editor().mode(), ferra::editor::Mode::Normal);
    std::fs::write(&path, "one\ntwo\nthree\nfour\nfive\nsix\n").unwrap();
    keys(&mut app, ":e!<CR>:git_diff<CR>");
    assert_eq!(message(&app), "No changes in code.txt");
}

#[test]
fn merging_a_branch_resolving_its_conflict_and_committing() {
    let Some(dir) = repo() else {
        return;
    };
    let path = dir.path().join("code.txt");
    let local = |args: &[&str]| assert!(git(dir.path(), args), "git {args:?}");
    local(&["config", "user.name", "t"]);
    local(&["config", "user.email", "t@t"]);
    local(&["checkout", "-q", "-b", "feature"]);
    std::fs::write(&path, "one\nTHEIRS\nthree\nfour\nfive\n").unwrap();
    local(&["commit", "-q", "-am", "theirs"]);
    local(&["checkout", "-q", "main"]);
    std::fs::write(&path, "one\nOURS\nthree\nfour\nfive\n").unwrap();
    local(&["commit", "-q", "-am", "ours"]);

    let mut app = app();
    keys(&mut app, &format!(":e {}<CR><Space>g2jMy", path.display()));
    assert!(
        message(&app).starts_with("Merging feature stopped: 1 file in conflict"),
        "{}",
        message(&app)
    );
    let screen = render(&mut app, 120, 20).rows.join("\n");
    assert!(screen.contains("MERGE CONFLICTS (1)"), "{screen}");
    assert!(screen.contains("(merging)"), "{screen}");

    // M again aborts it.
    keys(&mut app, "My");
    assert_eq!(message(&app), "Aborted the merge");
    assert_eq!(app.editor().git_merging(), None);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "one\nOURS\nthree\nfour\nfive\n"
    );

    // Again, and resolve it.
    keys(&mut app, "2jMy");
    assert!(app.editor().git_merging().is_some());
    keys(&mut app, "1s");
    assert_eq!(
        message(&app),
        "code.txt still has a conflict (⏎ opens it there)"
    );
    keys(&mut app, "<CR>");
    assert_eq!(app.editor().mode(), ferra::editor::Mode::Normal);
    assert_eq!(cursor(&app), (1, 0), "at the conflict");
    // The agent's told, with each message.
    let context = app.editor().agent_context().unwrap();
    assert!(
        context
            .lines()
            .any(|l| l.starts_with("Merging (") && l.ends_with("code.txt (1)")),
        "{context}"
    );
    let screen = render(&mut app, 120, 12).rows.join("\n");
    assert!(screen.contains("current change"), "the hint: {screen}");
    assert!(screen.contains("incoming change"), "{screen}");
    assert!(screen.contains("merging !1"), "the status line: {screen}");

    keys(&mut app, "gg]x");
    assert!(
        message(&app).starts_with("Conflict 1 of 1"),
        "{}",
        message(&app)
    );
    keys(&mut app, "<Space>ct");
    assert_eq!(text(&app), "one\nTHEIRS\nthree\nfour\nfive");
    keys(&mut app, "u");
    assert!(text(&app).contains("<<<<<<<"), "one undo step");
    keys(&mut app, "<C-r><Space>gs");
    assert_eq!(message(&app), "Save code.txt first");
    keys(&mut app, "q:w<CR><Space>gs");
    assert_eq!(message(&app), "Resolved code.txt");

    // The commit's message is the merge's.
    keys(&mut app, "c");
    assert_eq!(app.editor().mode(), ferra::editor::Mode::Input);
    keys(&mut app, "<CR>");
    // Git before 2.28 adds " into main".
    assert!(
        message(&app).ends_with("Merge branch 'feature'")
            || message(&app).ends_with("Merge branch 'feature' into main"),
        "{}",
        message(&app)
    );
    assert_eq!(app.editor().git_merging(), None);
    assert!(
        git(dir.path(), &["rev-parse", "-q", "--verify", "HEAD^2"]),
        "a merge commit"
    );
}

/// The staged text of `file`.
fn staged(dir: &Path, file: &str) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["show", &format!(":{file}")])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn staging_and_unstaging_single_lines_in_the_git_view() {
    let Some(dir) = repo() else {
        return;
    };
    let path = dir.path().join("code.txt");
    std::fs::write(&path, "ONE\ntwo\nthree\nfour\nfive\nsix\n").unwrap();
    let mut app = app();
    keys(&mut app, &format!(":e {}<CR><Space>g<CR>", path.display()));
    let gui = app.editor().git_gui().unwrap();
    assert_eq!(gui.diff.hunks.len(), 1, "one hunk");
    assert_eq!(gui.line, None);

    // <CR> picks lines: -one, +ONE, +six. Just the last.
    keys(&mut app, "<CR>");
    let gui = app.editor().git_gui().unwrap();
    assert_eq!(gui.diff.lines[gui.line.unwrap()].1, "-one");
    let screen = render(&mut app, 120, 20).rows.join("\n");
    assert!(screen.contains("s stage the lines"), "{screen}");
    keys(&mut app, "jjs");
    assert_eq!(message(&app), "Staged 1 line");
    assert_eq!(
        staged(dir.path(), "code.txt"),
        "one\ntwo\nthree\nfour\nfive\nsix\n"
    );

    // Still picking, at the nearest line left (above, as the last's
    // gone): a range of the other two.
    let gui = app.editor().git_gui().unwrap();
    assert_eq!(gui.diff.lines[gui.line.unwrap()].1, "+ONE");
    keys(&mut app, "vks");
    assert_eq!(message(&app), "Staged 2 lines");
    assert_eq!(
        staged(dir.path(), "code.txt"),
        "ONE\ntwo\nthree\nfour\nfive\nsix\n"
    );
    // The staged change shows now: hunks again, until <CR>.
    let gui = app.editor().git_gui().unwrap();
    assert!(
        matches!(
            gui.diff_of,
            ferra::editor::git_gui::DiffOf::File { staged: true, .. }
        ),
        "the staged change"
    );
    assert_eq!(gui.line, None);

    // Unstaging just the removal of "one".
    keys(&mut app, "<CR>u");
    assert_eq!(message(&app), "Unstaged 1 line");
    assert_eq!(
        staged(dir.path(), "code.txt"),
        "one\nONE\ntwo\nthree\nfour\nfive\nsix\n"
    );

    // Esc: out of the range, out of picking lines, then out of the diff.
    keys(&mut app, "1<CR><CR>v");
    assert!(app.editor().git_gui().unwrap().anchor.is_some());
    keys(&mut app, "<Esc>");
    let gui = app.editor().git_gui().unwrap();
    assert!(gui.anchor.is_none() && gui.line.is_some());
    keys(&mut app, "<Esc>");
    assert!(app.editor().git_gui().unwrap().line.is_none());
    assert_eq!(
        app.editor().git_gui().unwrap().panel,
        ferra::editor::git_gui::GitPanel::Diff
    );
}

#[test]
fn the_agent_reads_unsaved_and_uncommitted_changes_as_diffs() {
    let Some(dir) = repo() else {
        return;
    };
    let path = dir.path().join("code.txt");
    let mut app = app();
    keys(&mut app, &format!(":e {}<CR>", path.display()));
    let editor = app.editor();
    assert_eq!(
        editor.agent_buffer_changes(None, None).unwrap(),
        "No open file has unsaved changes"
    );

    // Saved: two is TWO; unsaved: four is gone.
    keys(&mut app, "jccTWO<Esc>:w<CR>2jdd");
    let editor = app.editor();
    let unsaved = editor.agent_buffer_changes(None, None).unwrap();
    assert!(
        unsaved.contains("(saved)") && unsaved.contains("(editor)"),
        "{unsaved}"
    );
    assert!(unsaved.contains("\n-four\n"), "{unsaved}");
    assert!(
        !unsaved.contains("TWO\n+") && !unsaved.contains("-two"),
        "only what's unsaved: {unsaved}"
    );

    // Against git: both changes, the unsaved one too.
    let path_text = path.display().to_string();
    let git_diff = editor
        .agent_buffer_changes(Some(&path_text), Some("git"))
        .unwrap();
    assert!(git_diff.contains("(git, staged)"), "{git_diff}");
    assert!(git_diff.contains("-two\n+TWO"), "{git_diff}");
    assert!(git_diff.contains("-four"), "{git_diff}");

    // Saved again: nothing unsaved, but git still differs.
    keys(&mut app, ":w<CR>");
    let editor = app.editor();
    assert_eq!(
        editor.agent_buffer_changes(Some(&path_text), None).unwrap(),
        "No unsaved changes"
    );
    assert!(
        editor
            .agent_buffer_changes(None, Some("git"))
            .unwrap()
            .contains("-four")
    );
    assert!(editor.agent_buffer_changes(None, Some("head")).is_err());

    // A file outside git says so.
    let outside = tempfile::tempdir().unwrap();
    let other = outside.path().join("x.txt");
    std::fs::write(&other, "x\n").unwrap();
    let said = editor
        .agent_buffer_changes(Some(&other.display().to_string()), Some("git"))
        .unwrap();
    // The path as asked for, not where /var's link leads.
    assert_eq!(
        said,
        format!("{}: not in a git repository", other.display())
    );
    let missing = editor.agent_buffer_changes(Some("no/such.rs"), None);
    assert_eq!(missing, Err("No such file: no/such.rs".to_string()));

    // An untracked file in the repository: all new, and called untracked.
    let fresh = dir.path().join("fresh.txt");
    std::fs::write(&fresh, "new\n").unwrap();
    let said = editor
        .agent_buffer_changes(Some(&fresh.display().to_string()), Some("git"))
        .unwrap();
    assert!(
        said.contains("fresh.txt (untracked)") && said.contains("+new"),
        "{said}"
    );

    // Every open file against git: one outside git is left out quietly.
    keys(&mut app, &format!(":e {}<CR>", other.display()));
    let all = app
        .editor()
        .agent_buffer_changes(None, Some("git"))
        .unwrap();
    assert!(all.contains("-four") && !all.contains("x.txt"), "{all}");

    // A named file not saved yet, and a buffer with no name: all new.
    let unsaved = dir.path().join("later.txt");
    keys(
        &mut app,
        &format!(
            ":e {}<CR>ilater<Esc>:enew<CR>iscratch<Esc>",
            unsaved.display()
        ),
    );
    let all = app.editor().agent_buffer_changes(None, None).unwrap();
    assert!(
        all.contains("later.txt (not saved yet)") && all.contains("+later"),
        "{all}"
    );
    assert!(
        all.contains("[unnamed buffer] (not saved yet)") && all.contains("+scratch"),
        "{all}"
    );
    // editor_state names it the same way.
    let state = app.editor().agent_editor_state();
    assert!(state.contains("- [unnamed buffer] (unsaved)"), "{state}");

    // Everything deleted: said, not listed line by line.
    let big = dir.path().join("big.txt");
    let lines: String = (0..3500).map(|n| format!("line {n}\n")).collect();
    std::fs::write(&big, &lines).unwrap();
    keys(&mut app, &format!(":e {}<CR>ggdG", big.display()));
    let big_name = big.display().to_string();
    let said = app
        .editor()
        .agent_buffer_changes(Some(&big_name), None)
        .unwrap();
    assert_eq!(
        said,
        format!("{big_name} (editor): empty, all 3500 lines of {big_name} (saved) deleted")
    );

    // Every tenth line changed since it was staged: hundreds of hunks,
    // cut at 1000 lines with a note.
    let local = |args: &[&str]| assert!(git(dir.path(), args), "git {args:?}");
    local(&["add", "big.txt"]);
    let changed: String = (0..3500)
        .map(|n| {
            if n % 10 == 0 {
                format!("LINE {n}\n")
            } else {
                format!("line {n}\n")
            }
        })
        .collect();
    std::fs::write(&big, changed).unwrap();
    keys(&mut app, ":e!<CR>");
    let cut = app
        .editor()
        .agent_buffer_changes(Some(&big_name), Some("git"))
        .unwrap();
    assert_eq!(cut.lines().count(), 1001, "1000 lines and the note");
    assert!(
        cut.ends_with("(too long to give whole: read_buffer gives the file as it is now)"),
        "{}",
        cut.lines().last().unwrap()
    );
    // A short file with no line in common: its diff, it's short.
    let small = dir.path().join("small.txt");
    std::fs::write(&small, "old line\n").unwrap();
    keys(
        &mut app,
        &format!(":e {}<CR>ccnew line<Esc>", small.display()),
    );
    let small_name = small.display().to_string();
    let said = app
        .editor()
        .agent_buffer_changes(Some(&small_name), None)
        .unwrap();
    assert!(said.contains("-old line\n+new line"), "{said}");
    // A long one with no line in common: just that.
    let other_text: String = (0..20).map(|n| format!("other {n}\n")).collect();
    std::fs::write(&big, other_text).unwrap();
    keys(&mut app, &format!(":e {big_name}<CR>:e!<CR>"));
    let said = app
        .editor()
        .agent_buffer_changes(Some(&big_name), Some("git"))
        .unwrap();
    assert!(
        said.contains("the whole file differs")
            && said.contains("(3500 lines there, 20 in the editor"),
        "{said}"
    );
}

#[test]
fn every_files_diff_is_cut_on_its_own_and_empty_buffers_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app();
    // Two files, each with every tenth line changed and not saved.
    for name in ["a.txt", "b.txt"] {
        let path = dir.path().join(name);
        let lines: String = (0..3500).map(|n| format!("line {n}\n")).collect();
        std::fs::write(&path, lines).unwrap();
        keys(&mut app, &format!(":e {}<CR>", path.display()));
        for n in (0..3500).step_by(10) {
            keys(&mut app, &format!("{}GAx<Esc>", n + 1));
        }
    }
    // And an empty buffer with no name: nothing to say about it.
    keys(&mut app, ":enew<CR>");
    let all = app.editor().agent_buffer_changes(None, None).unwrap();
    assert_eq!(
        all.matches("more lines of this file's diff (ask for this file with path")
            .count(),
        2,
        "each file cut on its own"
    );
    assert!(all.contains("a.txt (editor)") && all.contains("b.txt (editor)"));
    assert!(!all.contains("[unnamed buffer]"), "empty: left out");
}

#[test]
fn the_git_views_diff_is_syntax_coloured() {
    let Some(dir) = repo() else {
        return;
    };
    let path = dir.path().join("main.rs");
    let lines: Vec<String> = (1..=40).map(|n| format!("fn f{n}() {{}}")).collect();
    std::fs::write(&path, lines.join("\n") + "\n").unwrap();
    assert!(git(dir.path(), &["add", "."]));
    assert!(git(
        dir.path(),
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "-m",
            "forty functions"
        ]
    ));
    let mut changed = lines.clone();
    changed[1] = "fn two() {}".into();
    changed[37] = "fn thirty_eight() {}".into();
    std::fs::write(&path, changed.join("\n") + "\n").unwrap();

    let mut app = common::app_with_config("[theme]\n\"keyword\" = \"red\"");
    keys(&mut app, &format!(":e {}<CR><Space>g", path.display()));
    let mut terminal = Terminal::new(TestBackend::new(110, 30)).unwrap();
    // Twice: the second frame's highlights are the ones kept from the first.
    for _ in 0..2 {
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer();
        for line in ["-fn f2()", "+fn two()", "-fn f38()", "+fn thirty_eight()"] {
            let (x, y) = (0..30)
                .find_map(|y| {
                    let row: String = (0..110).map(|x| buffer[(x, y)].symbol()).collect();
                    let at = row.find(line)?;
                    Some((row[..at].chars().count() as u16, y))
                })
                .unwrap_or_else(|| panic!("{line} in the diff"));
            assert_eq!(buffer[(x + 1, y)].fg, Color::Red, "`fn` in {line}");
            assert_ne!(buffer[(x + 4, y)].fg, Color::Red, "the name in {line}");
        }
    }
}

/// Updates the app (as the event loop does each time it's woken) until
/// `done`, for up to a few seconds. Whether it got there.
fn update_until(app: &mut ferra::App, done: impl Fn(&mut ferra::App) -> bool) -> bool {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < until {
        app.update();
        if done(app) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    false
}

#[test]
fn staging_elsewhere_shows_while_the_editor_watches() {
    let Some(dir) = repo() else {
        return;
    };
    let path = dir.path().join("code.txt");
    let mut app = app();
    app.watch_files();
    keys(&mut app, &format!(":e {}<CR>", path.display()));
    keys(&mut app, "ccONE<Esc>:w<CR>");
    app.update();
    assert!(render(&mut app, 60, 10).rows[0].contains("▎ONE"));
    // `git add` in another terminal, the editor still in focus.
    assert!(git(dir.path(), &["add", "code.txt"]));
    assert!(
        update_until(&mut app, |app| !render(app, 60, 10).rows[0].contains('▎')),
        "staged: no change"
    );
    // Even mid-insert: it changes no text.
    keys(&mut app, "jA!<Esc>:w<CR>i");
    assert!(git(dir.path(), &["add", "code.txt"]));
    assert!(
        update_until(&mut app, |app| !render(app, 60, 10).rows[1].contains('▎')),
        "staged while inserting"
    );
}

/// `code.txt` in a folder that isn't a repository yet.
fn not_yet_a_repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("code.txt"), "one\ntwo\nthree\n").unwrap();
    dir
}

/// Makes `dir` a repository with everything in it committed, as the agent's
/// shell did. Whether git could.
fn init_and_commit(dir: &Path) -> bool {
    git(dir, &["init", "-q"])
        && git(dir, &["symbolic-ref", "HEAD", "refs/heads/main"])
        && git(dir, &["add", "."])
        && git(
            dir,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-q",
                "-m",
                "x",
            ],
        )
}

#[test]
fn a_repository_made_after_a_file_opened_is_noticed() {
    let dir = not_yet_a_repo();
    let mut app = app();
    app.watch_files();
    keys(
        &mut app,
        &format!(":e {}<CR>", dir.path().join("code.txt").display()),
    );
    app.update();
    if !init_and_commit(dir.path()) {
        return;
    }
    // Heard (its folder's watched), not only on focus or a save.
    assert!(update_until(&mut app, |app| !app
        .editor()
        .git_folders()
        .is_empty()
        && app.editor().git_folders().iter().any(
            |d| d.starts_with(std::fs::canonicalize(dir.path()).unwrap())
        )));
    keys(&mut app, "ccONE<Esc>");
    assert!(render(&mut app, 60, 10).rows[0].contains("▎ONE"));
}

#[test]
fn a_repository_git_cant_read_is_looked_for_once_not_on_every_change() {
    // A `.git` naming a gitdir that isn't there: it looks like a
    // repository, but git refuses it.
    let dir = not_yet_a_repo();
    let dotgit = dir.path().join(".git");
    std::fs::write(&dotgit, "gitdir: /nowhere/at/all\n").unwrap();
    let mut app = app();
    keys(
        &mut app,
        &format!(":e {}<CR>", dir.path().join("code.txt").display()),
    );
    assert!(app.editor_mut().git_notice_new_repos(), "looked once");
    // The agent writing a file at a time: each change heard asks again.
    for _ in 0..3 {
        assert!(!app.editor_mut().git_notice_new_repos(), "not again");
    }
    // Until the `.git` changes...
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    std::fs::File::options()
        .write(true)
        .open(&dotgit)
        .unwrap()
        .set_modified(later)
        .unwrap();
    assert!(app.editor_mut().git_notice_new_repos(), "changed");
    assert!(!app.editor_mut().git_notice_new_repos());
    // ...or git's read again on focus.
    app.handle_focus_gained();
    assert!(app.editor_mut().git_notice_new_repos(), "after focus");
}

#[test]
fn a_repository_git_couldnt_read_is_read_on_leaving_the_terminal_panel() {
    // `git config --global --add safe.directory …` in the terminal panel
    // changes `~/.gitconfig`, not the `.git`. Here, the gitdir the `.git`
    // names is made: the `.git` doesn't change either.
    let dir = not_yet_a_repo();
    let real = not_yet_a_repo();
    if !init_and_commit(real.path()) {
        return;
    }
    let gitdir = real.path().join(".git");
    let named = dir.path().join("gitdir");
    std::fs::write(
        dir.path().join(".git"),
        format!("gitdir: {}\n", named.display()),
    )
    .unwrap();
    let mut app = app();
    keys(
        &mut app,
        &format!(":e {}<CR>", dir.path().join("code.txt").display()),
    );
    assert!(app.editor_mut().git_notice_new_repos(), "looked once");
    keys(&mut app, "ccONE<Esc>");
    assert!(!render(&mut app, 60, 10).rows[0].contains("▎"), "unread");
    keys(&mut app, "u");

    app.editor_mut().set_mode(ferra::editor::Mode::Terminal);
    std::fs::rename(&gitdir, &named).unwrap();
    assert!(!app.editor_mut().git_notice_new_repos(), "not heard");
    app.editor_mut().set_mode(ferra::editor::Mode::Normal);

    keys(&mut app, "ccONE<Esc>");
    assert!(render(&mut app, 60, 10).rows[0].contains("▎ONE"));
}

#[test]
fn the_agents_saves_read_git_again_as_the_users_do() {
    let dir = not_yet_a_repo();
    let path = dir.path().join("code.txt");
    let mut app = app();
    keys(&mut app, &format!(":e {}<CR>", path.display()));
    app.update();
    if !init_and_commit(dir.path()) {
        return;
    }
    // Not watched: only the save can tell git's base changed.
    app.editor_mut()
        .agent_edit_buffer(
            &path.to_string_lossy(),
            &[("two".into(), "TWO".into(), false)],
        )
        .unwrap();
    app.update();
    assert!(render(&mut app, 60, 10).rows[1].contains("▎TWO"));
}

#[test]
fn switching_branches_elsewhere_shows_while_the_editor_watches() {
    let Some(dir) = repo() else {
        return;
    };
    let mut app = app();
    app.watch_files();
    keys(
        &mut app,
        &format!(":e {}<CR>", dir.path().join("code.txt").display()),
    );
    app.update();
    assert!(git(dir.path(), &["checkout", "-q", "-b", "elsewhere"]));
    assert!(update_until(&mut app, |app| render(app, 60, 10)
        .rows
        .join("\n")
        .contains("⎇ elsewhere")));
}

#[test]
fn reading_git_leaves_the_index_alone() {
    let Some(dir) = repo() else {
        return;
    };
    // Touched but not changed: `git status` would write the index to note
    // it's the same, which the editor would hear as git changing it.
    let path = dir.path().join("code.txt");
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(later)
        .unwrap();
    let index = dir.path().join(".git").join("index");
    let before = std::fs::metadata(&index).unwrap().modified().unwrap();
    let mut app = app();
    keys(&mut app, &format!(":e {}<CR>", path.display()));
    app.handle_focus_gained();
    let after = std::fs::metadata(&index).unwrap().modified().unwrap();
    assert_eq!(before, after);
}
