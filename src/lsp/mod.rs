//! Language servers (LSP): starting them for the open files, keeping the
//! files in sync, and showing what they report.
//!
//! Each language can name a server in `[languages]` (`language-server`).
//! Opening a file in that language starts the server for its project (the
//! nearest directory above with one of the language's root files, like
//! `Cargo.toml`), unless one is already running there. Servers aren't
//! installed by ferra: one that isn't on `PATH` is reported once, and `:lsp`
//! lists the servers and how they're doing.
//!
//! Each server runs as its own process; a thread per server reads its
//! messages into a channel, which [`Lsp::update`] drains before each draw,
//! when it also sends the edits made since. Diagnostics go to the editor
//! ([`Editor::set_diagnostics`]).
//!
//! Inlay hints (`LspQuery::InlayHint`) are asked for the lines on screen and a
//! screen's worth either side, once the text has been still for 300 ms and a
//! ready server has it (`Lsp::ask_for_inlay_hints`), so a huge file costs no
//! more than a small one. They're asked again after each change, when the view
//! moves past those lines (at once: the text hasn't changed), and when the
//! server sends `workspace/inlayHint/refresh` (rust-analyzer does once it's
//! indexed). An answer replaces the hints on the lines it was for, and only if
//! the text is still what it was asked about (`Editor::set_inlay_hints`); hints
//! elsewhere stay, moved along with edits, until those lines are asked about
//! again, so answers arriving out of order don't undo each other. Labels made
//! of parts are joined, and `paddingLeft`/`paddingRight` become spaces.
//!
//! - `mod.rs`: `Lsp`, owned by `App`. `update`, called before each draw, drains
//!   the channel (answers, server requests, `publishDiagnostics`, `showMessage`
//!   errors, servers that closed, which are started again) and then syncs: each buffer with a file and a
//!   language that has a server gets a client for its (language, root), started
//!   if need be, and is opened or changed there; documents no longer open are
//!   closed. Server requests are answered: `workspace/configuration` with each
//!   `section` of the settings (`{}` where there's none: the vscode servers
//!   ignore `null`), `workspace/workspaceFolders` with the root, anything else
//!   with `null`. A server's messages wake the event loop (its channel is a
//!   `crate::wake` one), and `Lsp::due` says when it's next to look by
//!   itself (the cursor or the text still for long enough to ask about); it
//!   only redraws when `update` says something happened (a message handled, a
//!   request sent, a server's state changed), or after input. On quit,
//!   `shutdown` then `exit`, waiting up to 300 ms before the processes are
//!   killed.
//!
//! - Highlighting references: `Lsp::update` notes where the cursor is (buffer,
//!   place, edit count); once it's rested there 150 ms in normal mode it asks
//!   `LspQuery::DocumentHighlight` (once per place), for a view: quiet.
//!
//! - The code action sign (`code-action-sign`): once the cursor's rested the
//!   same way (in insert mode too with VS Code's keys), it asks for the code
//!   actions there, as `<Space>a` would, quietly; and again at the same place
//!   whenever the server sends that file's diagnostics, as a quick fix comes
//!   with its error. `Editor::code_action_sign` says where to draw it.

mod client;
pub mod convert;
pub mod transport;

mod features;

pub use client::{ProcessSpawner, Spawner, State, Streams, find_program};

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

use crate::wake::{Sender, channel};

use serde_json::{Value, json};

use crate::editor::diagnostics::{Diagnostic, Severity};
use crate::editor::lsp::{LspFeature, NoAnswer};
use crate::editor::{DocumentId, Editor, Message};
use client::{Client, ClientId, Incoming, Response};

/// Which inlay hints: a buffer, its text (edit count), and how many times
/// they've been cleared.
type HintsAt = (DocumentId, u64, u64);

/// Where the cursor's resting: the buffer, place and text (edit count), since
/// when, and what's been asked there: the symbol's other uses (once), and
/// the code actions, with the diagnostics they were asked with.
struct Resting {
    document: DocumentId,
    at: crate::core::Position,
    edit_seq: u64,
    since: std::time::Instant,
    highlights_asked: bool,
    /// With how many of its diagnostics (see `diagnostics_received`).
    actions_asked: Option<u64>,
}

pub struct Lsp {
    clients: Vec<Client>,
    sender: Sender<Incoming>,
    receiver: Receiver<Incoming>,
    spawner: Box<dyn Spawner>,
    next_id: ClientId,
    /// Commands that weren't found, so they're reported (and tried) once.
    missing: HashSet<String>,
    /// Servers that failed to start, by command and root, and why.
    failed: HashMap<(String, PathBuf), String>,
    /// When each server (by command and root) stopped by itself lately,
    /// so one that keeps stopping isn't started again and again.
    stops: HashMap<(String, PathBuf), Vec<std::time::Instant>>,
    /// Off until the editor runs in a terminal (or a test sets a spawner),
    /// so tests that open files don't start real servers.
    enabled: bool,
    /// Requests asked in parts, and the parts' answers so far.
    parts: Vec<(crate::editor::lsp::LspRequest, features::Parts)>,
    /// The agent's requests for a server still starting, and since when:
    /// sent once it's ready (or told it isn't, after a while).
    waiting: Vec<(crate::editor::lsp::LspRequest, std::time::Instant)>,
    /// Each document's diagnostics as its server sent them, to send back
    /// with code action requests.
    raw_diagnostics: HashMap<DocumentId, Vec<Value>>,
    /// Where the cursor was last seen, since when, and what the server's
    /// been asked about it once it rested.
    resting: Option<Resting>,
    /// How many times each document's diagnostics have come: its code
    /// actions are asked for again when they change (a fix comes with an
    /// error).
    diagnostics_received: HashMap<DocumentId, u64>,
    /// The answer to the formatting request being waited for.
    formatted: Option<Result<Value, client::ResponseError>>,
    /// The formatting request `format` waits for: its server, and its id.
    formatting: Option<(ClientId, i64)>,
    /// Inlay hints: the buffer, text (edit count) and clearing (see
    /// `Editor::inlay_hints_cleared`) last asked about, with the lines
    /// asked for, and the same last seen, since when (asked once it's been
    /// still a moment).
    hints_asked: Option<(HintsAt, (usize, usize))>,
    hints_seen: Option<(HintsAt, std::time::Instant)>,
    /// When the resting cursor and the inlay hints are next to be looked
    /// at, while they wait for the cursor or the text to be still (set
    /// each update, see [`Lsp::due`]).
    resting_due: Option<std::time::Instant>,
    hints_due: Option<std::time::Instant>,
}

impl Default for Lsp {
    fn default() -> Self {
        let (sender, receiver) = channel();
        Self {
            clients: Vec::new(),
            sender,
            receiver,
            spawner: Box::new(ProcessSpawner),
            next_id: 0,
            missing: HashSet::new(),
            failed: HashMap::new(),
            stops: HashMap::new(),
            enabled: false,
            parts: Vec::new(),
            waiting: Vec::new(),
            raw_diagnostics: HashMap::new(),
            formatted: None,
            formatting: None,
            resting: None,
            diagnostics_received: HashMap::new(),
            hints_asked: None,
            hints_seen: None,
            resting_due: None,
            hints_due: None,
        }
    }
}

/// The editor's way to `:format`: the app's language servers.
pub struct LspFormatter(std::rc::Rc<std::cell::RefCell<Lsp>>);

impl LspFormatter {
    pub fn new(lsp: std::rc::Rc<std::cell::RefCell<Lsp>>) -> Self {
        Self(lsp)
    }
}

impl std::fmt::Debug for LspFormatter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LspFormatter")
    }
}

impl crate::editor::lsp::Formatter for LspFormatter {
    fn format(
        &mut self,
        editor: &mut Editor,
        quiet: bool,
        lines: Option<(usize, usize)>,
    ) -> Result<(), String> {
        // Only ever called from a command, never while drawing, so the
        // app isn't using it.
        self.0.borrow_mut().format(editor, quiet, lines)
    }

    fn formats_ranges(&self, editor: &Editor) -> bool {
        self.0
            .try_borrow()
            .is_ok_and(|lsp| lsp.formats_ranges(editor))
    }
}

impl Lsp {
    /// Starts servers with `spawner` instead of running their commands
    /// (for tests).
    pub fn set_spawner(&mut self, spawner: Box<dyn Spawner>) {
        self.spawner = spawner;
        self.enabled = true;
    }

    /// Lets servers start (the event loop calls this).
    pub fn enable(&mut self) {
        self.enabled = true;
    }

    /// When the language servers are next to be updated by themselves:
    /// the cursor or the text still for long enough to ask about, or the
    /// agent's request for a starting server given up on. What servers
    /// send wakes the loop by itself.
    pub fn due(&self) -> Option<std::time::Instant> {
        if !self.enabled {
            return None;
        }
        let given_up = self
            .waiting
            .iter()
            .map(|(_, since)| *since + features::START_WAIT)
            .min();
        [given_up, self.resting_due, self.hints_due]
            .into_iter()
            .flatten()
            .min()
    }

    /// Handles what servers sent, then starts servers for newly opened
    /// files and sends the changes made since last time.
    /// Returns whether anything happened that could change what's shown
    /// (a message handled, a request sent, a server's state), so the event
    /// loop only redraws then.
    pub fn update(&mut self, editor: &mut Editor) -> bool {
        if !self.enabled || !editor.options.lsp {
            // No servers to tell of moves.
            editor.take_moved_paths();
            (self.resting_due, self.hints_due) = (None, None);
            return false;
        }
        let handled = self.receive(editor);
        let restarted = editor
            .take_lsp_restart()
            .is_some_and(|which| self.restart(editor, &which));
        self.sync(editor);
        self.ask_about_resting_cursor(editor);
        self.ask_for_inlay_hints(editor);
        let asked = self.send_requests(editor);
        // Files moved (by the agent, or in the tree): the servers are told.
        for (from, to) in editor.take_moved_paths() {
            for client in self.clients.iter_mut().filter(|c| c.state == State::Ready) {
                client.did_rename(&from, &to);
            }
        }
        // Which files a ready server has open, and whether it's busy, for
        // the agent's wait for diagnostics after an edit.
        let mut checks = HashMap::new();
        for client in self.clients.iter().filter(|c| c.state == State::Ready) {
            let busy = client.busy_with();
            for (document, _) in client.document_uris() {
                checks.insert(document, (client.name.clone(), busy.clone()));
            }
        }
        editor.set_lsp_checks(checks);
        let status = self.status();
        // The first server busy with something, for the status line.
        let progress = self
            .clients
            .iter()
            .find_map(|c| c.busy_with().map(|work| format!("{}: {work}", c.name)));
        let changed = handled > 0
            || asked
            || restarted
            || status != editor.lsp_status()
            || progress.as_deref() != editor.lsp_progress();
        if status != editor.lsp_status() {
            editor.set_lsp_status(status);
        }
        editor.set_lsp_progress(progress);
        changed
    }

    /// Asks for the inlay hints on and around the lines on screen (with
    /// `inlay-hints`) once the text has been still for a moment and a
    /// ready server has it, again after each change and when the view
    /// moves past the lines asked about. In between, the hints shown move
    /// with the edits.
    fn ask_for_inlay_hints(&mut self, editor: &mut Editor) {
        const STILL: std::time::Duration = std::time::Duration::from_millis(300);
        self.hints_due = None;
        if !editor.options.inlay_hints {
            // Asked afresh when they're turned on again.
            self.hints_asked = None;
            return;
        }
        if editor.document.path().is_none() {
            return;
        }
        let Some((top, bottom)) = editor.shown_lines() else {
            return;
        };
        let here = (
            editor.document.id(),
            editor.document.buffer().edit_seq(),
            editor.inlay_hints_cleared(),
        );
        if let Some((asked, (first, last))) = self.hints_asked
            && asked == here
            && first <= top
            && bottom <= last
        {
            return;
        }
        match self.hints_seen {
            Some((seen, since)) if seen == here => {
                let ready = self.clients.iter().any(|c| {
                    c.has_document(here.0)
                        && c.state == State::Ready
                        && c.supports(LspFeature::InlayHint)
                });
                // A screen's worth either side, so scrolling a little
                // finds them there already.
                let screen = bottom - top + 1;
                let end = editor.document.buffer().line_count() - 1;
                let (first, last) = (top.saturating_sub(screen), (bottom + screen).min(end));
                let query = crate::editor::lsp::LspQuery::InlayHint { first, last };
                if ready && since.elapsed() < STILL {
                    self.hints_due = Some(since + STILL);
                }
                if since.elapsed() >= STILL
                    && ready
                    && editor.ask_lsp(query).is_ok()
                    && let Some(request) = editor.lsp_requests_mut().last_mut()
                {
                    request.reply = crate::editor::lsp::Reply::View;
                    self.hints_asked = Some((here, (first, last)));
                }
            }
            _ => {
                let now = std::time::Instant::now();
                self.hints_seen = Some((here, now));
                self.hints_due = Some(now + STILL);
            }
        }
    }

    /// Once the cursor has rested for a moment, asks for the other uses of
    /// the symbol under it (in normal mode, with `highlight-references`),
    /// and whether there are code actions there (`code-action-sign`, asked
    /// again when diagnostics arrive).
    fn ask_about_resting_cursor(&mut self, editor: &mut Editor) {
        const REST: std::time::Duration = std::time::Duration::from_millis(150);
        self.resting_due = None;
        let highlights =
            editor.options.highlight_references && editor.mode() == crate::editor::Mode::Normal;
        let actions = editor.options.code_action_sign && editor.resting();
        if !(highlights || actions) || editor.document.path().is_none() {
            self.resting = None;
            return;
        }
        let (document, at, edit_seq) = (
            editor.document.id(),
            editor.document.cursor(),
            editor.document.buffer().edit_seq(),
        );
        let resting = match &mut self.resting {
            Some(r) if (r.document, r.at, r.edit_seq) == (document, at, edit_seq) => r,
            _ => {
                let since = std::time::Instant::now();
                self.resting = Some(Resting {
                    document,
                    at,
                    edit_seq,
                    since,
                    highlights_asked: false,
                    actions_asked: None,
                });
                self.resting_due = Some(since + REST);
                return;
            }
        };
        if resting.since.elapsed() < REST {
            self.resting_due = Some(resting.since + REST);
            return;
        }
        let quietly = |editor: &mut Editor| {
            if let Some(request) = editor.lsp_requests_mut().last_mut() {
                request.reply = crate::editor::lsp::Reply::View;
            }
        };
        if highlights && !resting.highlights_asked {
            resting.highlights_asked = true;
            // Already showing for this place: nothing to ask.
            if editor.references_shown().is_empty()
                && editor.request_lsp(LspFeature::DocumentHighlight).is_ok()
            {
                quietly(editor);
            }
        }
        let diagnostics = self
            .diagnostics_received
            .get(&document)
            .copied()
            .unwrap_or(0);
        if actions && resting.actions_asked != Some(diagnostics) {
            resting.actions_asked = Some(diagnostics);
            // As `<Space>a` asks at the cursor (but leaving any selection).
            let query = crate::editor::lsp::LspQuery::CodeActions {
                start: at,
                end: at,
                file_wide: false,
                with_line: false,
            };
            if editor.ask_lsp(query).is_ok() {
                quietly(editor);
            }
        }
    }

    /// `:lsp-restart`: stops the servers `which` names (`""`: this buffer's;
    /// a command or language; `all`), so the next sync starts them again
    /// for the files open, and forgets which commands weren't found or
    /// failed, so they're tried again. Returns true (something changed).
    fn restart(&mut self, editor: &mut Editor, which: &str) -> bool {
        let language = editor.language_of(&editor.document).map(str::to_string);
        let active = editor.document.id();
        let named = |c: &Client| match which {
            "" => c.has_document(active) || Some(&c.language) == language.as_ref(),
            "all" => true,
            name => c.name == name || c.language == name,
        };
        let (gone, kept): (Vec<Client>, Vec<Client>) = std::mem::take(&mut self.clients)
            .into_iter()
            .partition(named);
        self.clients = kept;
        let retried = self.missing.len() + self.failed.len();
        self.missing.clear();
        self.failed.clear();
        self.stops.clear();
        self.hints_asked = None;
        let names: Vec<String> = gone.iter().map(|c| c.name.clone()).collect();
        for mut client in gone {
            let documents: Vec<DocumentId> = client.document_uris().map(|(d, _)| d).collect();
            for document in documents {
                editor.set_diagnostics(document, Vec::new());
                self.raw_diagnostics.remove(&document);
            }
            for request in client.take_unanswered() {
                self.parts.retain(|(r, _)| *r != request);
                editor.lsp_answered(&request, Err(NoAnswer::Stopped(client.name.clone())));
            }
            client.shutdown();
            // Dropping it ends the process.
        }
        let text = match (names.is_empty(), retried) {
            (false, _) => format!("Restarting {}", names.join(", ")),
            (true, 0) => "No language server to restart (see :lsp)".to_string(),
            (true, _) => "Trying the servers that weren't found again".to_string(),
        };
        editor.set_message(Message::info(text));
        true
    }

    /// One line per server, for `:lsp`.
    fn status(&self) -> Vec<String> {
        let mut lines: Vec<String> = self
            .clients
            .iter()
            .map(|c| {
                let state = match &c.state {
                    State::Starting => "starting".to_string(),
                    State::Ready => match c.busy_with() {
                        Some(work) => format!("running ({work})"),
                        None => "running".to_string(),
                    },
                    State::Stopped(why) => format!("stopped: {why}"),
                };
                let files = match c.open_files() {
                    1 => ", 1 file open".to_string(),
                    n => format!(", {n} files open"),
                };
                format!(
                    "{} ({}): {state} in {}{files}",
                    c.name,
                    c.language,
                    c.root.display()
                )
            })
            .collect();
        let mut missing: Vec<&String> = self.missing.iter().collect();
        missing.sort();
        let any_missing = !missing.is_empty();
        lines.extend(
            missing
                .into_iter()
                .map(|m| format!("{m}: not found on PATH")),
        );
        // The PATH ferra was started with, which can differ from a shell's.
        if any_missing {
            let path = std::env::var("PATH").unwrap_or_default();
            lines.push(format!("PATH={path}"));
        }
        let mut failed: Vec<_> = self.failed.iter().collect();
        failed.sort();
        lines.extend(failed.into_iter().map(|((command, root), why)| {
            format!("{command}: failed in {}: {why}", root.display())
        }));
        lines
    }

    /// Handles what servers sent; returns how many messages there were.
    fn receive(&mut self, editor: &mut Editor) -> usize {
        let mut handled = 0;
        while let Ok(incoming) = self.receiver.try_recv() {
            handled += 1;
            match incoming {
                Incoming::Message(id, message) => self.handle(id, message, editor),
                Incoming::Closed(id) => self.closed(id, editor),
            }
        }
        handled
    }

    /// Server `id`'s output ended: its diagnostics go, and its requests are
    /// told it won't answer. One that stopped by itself (not refusing to
    /// start) is started again by the next sync, unless it's the fifth time
    /// in three minutes, as VS Code: then it's left stopped until
    /// `:lsp-restart`.
    fn closed(&mut self, id: ClientId, editor: &mut Editor) {
        const STOPS: usize = 5;
        const WITHIN: std::time::Duration = std::time::Duration::from_secs(180);
        let Some(index) = self.clients.iter().position(|c| c.id == id) else {
            return;
        };
        let client = &mut self.clients[index];
        let documents: Vec<DocumentId> = client.document_uris().map(|(d, _)| d).collect();
        for document in documents {
            editor.set_diagnostics(document, Vec::new());
            self.raw_diagnostics.remove(&document);
        }
        let name = client.name.clone();
        for request in client.take_unanswered() {
            self.parts.retain(|(r, _)| *r != request);
            editor.lsp_answered(&request, Err(NoAnswer::Stopped(name.clone())));
        }
        let stderr = client
            .stderr
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        // What it wrote: in the Output tab and (debug builds) the log.
        if !stderr.is_empty() {
            let text: String = stderr
                .iter()
                .map(|l| format!("{name} (stderr): {l}\n"))
                .collect();
            editor.note_output(&text, false);
            crate::log::debug(
                "WARN",
                &format!("{name} stopped; its stderr:\n{}", text.trim_end()),
            );
        }
        let why = client::last_words(&stderr).map(str::to_string);
        if client.refused {
            return;
        }
        let now = std::time::Instant::now();
        let stops = self
            .stops
            .entry((name.clone(), client.root.clone()))
            .or_default();
        stops.retain(|&at| now.duration_since(at) < WITHIN);
        stops.push(now);
        if stops.len() < STOPS {
            // Dropping it ends the process; the sync starts another.
            self.clients.remove(index);
            self.hints_asked = None;
            let text = match &why {
                Some(why) => format!("{name} stopped: {why} (starting it again)"),
                None => format!("{name} stopped: starting it again"),
            };
            editor.set_message(Message::info(text));
        } else {
            let times = format!("it exited {STOPS} times in 3 minutes");
            client.state = State::Stopped(match &why {
                Some(why) => format!("{times}: {why}"),
                None => times,
            });
            editor.set_message(Message::error(match &why {
                Some(why) => format!(
                    "{name} stopped {STOPS} times in 3 minutes: {why} (:lsp-restart starts it again)"
                ),
                None => format!(
                    "{name} stopped {STOPS} times in 3 minutes: :lsp-restart starts it again"
                ),
            }));
        }
    }

    fn handle(&mut self, id: ClientId, message: Value, editor: &mut Editor) {
        let Some(client) = self.clients.iter_mut().find(|c| c.id == id) else {
            return;
        };
        let method = message["method"].as_str();
        match (method, message.get("id")) {
            // An answer to one of our requests.
            (None, Some(response)) => {
                let Some(response) = response.as_i64() else {
                    return;
                };
                let waited = self.formatting == Some((client.id, response));
                match client.handle_response(response, &message) {
                    Response::Done => {}
                    // A code action's command, done: its answer.
                    Response::Command(request, result) => {
                        let answer = match result {
                            Ok(_) => Ok(features::made(&request, None)),
                            Err(error) => Err(features::server_error(client, error)),
                        };
                        editor.lsp_answered(&request, answer);
                    }
                    Response::Failed(error) => {
                        editor.set_message(Message::error(format!("{}: {error}", client.name)));
                    }
                    // `format`'s, waited for there.
                    Response::Feature(_, result) if waited => self.formatted = Some(result),
                    Response::Feature(request, result) => {
                        features::answer(editor, client, request, result);
                    }
                    // Answered once every part has its answer.
                    Response::Part(request, part, result) => {
                        let at = match self.parts.iter().position(|(r, _)| *r == request) {
                            Some(at) => at,
                            None => {
                                self.parts.push((request.clone(), Default::default()));
                                self.parts.len() - 1
                            }
                        };
                        self.parts[at].1[part] = Some(result);
                        if self.parts[at].1.iter().all(Option::is_some) {
                            let (request, parts) = self.parts.remove(at);
                            let result = features::merge_actions(parts);
                            features::answer(editor, client, request, result);
                        }
                    }
                }
            }
            // A request from the server: answered, so it doesn't wait.
            (Some(method), Some(request)) => {
                let result = match method {
                    // Each section asked for, from the config's settings, or
                    // `{}` (the vscode JSON and CSS servers do nothing with
                    // `null`).
                    "workspace/configuration" => Value::Array(
                        message["params"]["items"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(|item| client.settings_section(item["section"].as_str()))
                            .collect(),
                    ),
                    // Its hints changed (it's finished indexing, say): ask
                    // again.
                    "workspace/inlayHint/refresh" => {
                        self.hints_asked = None;
                        Value::Null
                    }
                    "workspace/workspaceFolders" => json!([{
                        "uri": convert::path_to_uri(&client.root),
                        "name": client.root.display().to_string(),
                    }]),
                    // A command it ran (a code action's) wants edits made:
                    // made now (it waits on them), for the query that ran it.
                    "workspace/applyEdit" => {
                        let params = &message["params"];
                        match features::workspace_edits(editor, &params["edit"], client.encoding) {
                            Ok(edits) => {
                                let label = params["label"].as_str();
                                let made = match &client.running {
                                    Some(request) => editor.lsp_edits_pushed(request, label, edits),
                                    None => {
                                        let label = label
                                            .or(client.command_title.as_deref())
                                            .unwrap_or("Changed");
                                        let applied = editor.apply_lsp_edits(edits);
                                        editor.set_message(Message::info(format!(
                                            "{label}: {}",
                                            applied.describe()
                                        )));
                                        true
                                    }
                                };
                                if made {
                                    json!({ "applied": true })
                                } else {
                                    json!({
                                        "applied": false,
                                        "failureReason": "The tool call it was for was given up",
                                    })
                                }
                            }
                            Err(error) => json!({ "applied": false, "failureReason": error }),
                        }
                    }
                    _ => Value::Null,
                };
                client.respond(request.clone(), result);
            }
            (Some("textDocument/publishDiagnostics"), None) => {
                let params = &message["params"];
                let Some(uri) = params["uri"].as_str() else {
                    return;
                };
                // The document it was opened as, else (a server that writes
                // URIs its own way) whichever is at that path.
                let by_uri = client
                    .document_uris()
                    .find(|(_, open)| *open == uri)
                    .map(|(d, _)| d);
                let path = convert::uri_to_path(uri);
                let Some(document) =
                    by_uri.or_else(|| path.as_deref().and_then(|p| document_at(editor, p)))
                else {
                    // A file that isn't open (rust-analyzer reports the whole
                    // crate after `cargo check`): kept for the project's
                    // diagnostics picker, placed by the file's text.
                    if let Some(path) = path {
                        let text = std::fs::read_to_string(&path).unwrap_or_default();
                        let buffer = crate::core::Buffer::from_text(&text);
                        let diagnostics =
                            to_diagnostics(&buffer, &params["diagnostics"], client.encoding);
                        editor.set_file_diagnostics(path, diagnostics);
                    }
                    return;
                };
                // A list for text since changed would put back places the
                // edits moved diagnostics from; a newer one is coming.
                let sent = client.document_version(document);
                let for_version = params["version"].as_i64();
                if let (Some(sent), Some(for_version)) = (sent, for_version)
                    && for_version < sent
                {
                    return;
                }
                let encoding = client.encoding;
                let Some(doc) = editor.document_by_id(document) else {
                    return;
                };
                let diagnostics = if doc.is_modified() {
                    placed_in_unsaved(doc, &params["diagnostics"], encoding)
                } else {
                    to_diagnostics(doc.buffer(), &params["diagnostics"], encoding)
                };
                editor.set_diagnostics(document, diagnostics);
                let raw = params["diagnostics"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                self.raw_diagnostics.insert(document, raw);
                *self.diagnostics_received.entry(document).or_default() += 1;
            }
            (Some("$/progress"), None) => client.note_progress(&message["params"]),
            // What a server logs: in the Output tab.
            (Some("window/logMessage"), None) => {
                let params = &message["params"];
                let text = format!(
                    "{}: {}",
                    client.name,
                    params["message"].as_str().unwrap_or_default()
                );
                editor.note_output(&text, params["type"].as_u64() == Some(1));
            }
            (Some("window/showMessage"), None) => {
                let params = &message["params"];
                let text = format!(
                    "{}: {}",
                    client.name,
                    params["message"].as_str().unwrap_or_default()
                );
                if params["type"].as_u64() == Some(1) {
                    editor.set_message(Message::error(text));
                } else if params["type"].as_u64() == Some(2) {
                    editor.set_message(Message::info(text));
                }
            }
            _ => {}
        }
    }

    fn sync(&mut self, editor: &mut Editor) {
        // What each open file with a server should be open in.
        let mut wanted: Vec<(DocumentId, usize)> = Vec::new();
        let ids: Vec<DocumentId> = editor.buffers().iter().map(|b| b.id).collect();
        for document_id in ids {
            let Some(document) = editor.document_by_id(document_id) else {
                continue;
            };
            let Some(path) = document.path().map(Path::to_path_buf) else {
                continue;
            };
            let Some(language) = editor.language_of(document).map(str::to_string) else {
                continue;
            };
            let Some(config) = editor.languages.server(&language).cloned() else {
                continue;
            };
            if self.missing.contains(&config.command) {
                continue;
            }
            let root = find_root(&path, &config.roots);
            let key = (config.command.clone(), root.clone());
            if self.failed.contains_key(&key) {
                continue;
            }
            let index = match self
                .clients
                .iter()
                .position(|c| c.name == config.command && c.root == root)
            {
                Some(index) => index,
                None => {
                    let id = self.next_id;
                    self.next_id += 1;
                    match Client::start(
                        id,
                        &language,
                        &config,
                        &root,
                        self.spawner.as_ref(),
                        self.sender.clone(),
                    ) {
                        Ok(client) => {
                            self.clients.push(client);
                            self.clients.len() - 1
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                            editor.set_message(Message::info(format!(
                                "{} not found: install it for {language} language features (see :lsp)",
                                config.command
                            )));
                            self.missing.insert(config.command.clone());
                            continue;
                        }
                        Err(error) => {
                            editor.set_message(Message::error(format!(
                                "{} didn't start: {error}",
                                config.command
                            )));
                            self.failed.insert(key, error.to_string());
                            continue;
                        }
                    }
                }
            };
            wanted.push((document_id, index));
            let client = &mut self.clients[index];
            if client.state != State::Ready {
                continue;
            }
            let document = editor.document_by_id(document_id).expect("listed");
            // Renamed (`:saveas`): reopened under its new name.
            let uri = convert::path_to_uri(&path);
            if client
                .document_uri(document_id)
                .is_some_and(|open| open != uri)
            {
                client.close(document_id);
            }
            if client.has_document(document_id) {
                client.change(document);
                client.saved(document);
            } else {
                let language_id = config.language_id.clone().unwrap_or(language);
                client.open(document, &path, &language_id);
            }
        }
        // Close what's no longer open (or moved to another server).
        for (index, client) in self.clients.iter_mut().enumerate() {
            let stale: Vec<DocumentId> = client
                .document_uris()
                .map(|(d, _)| d)
                .filter(|d| !wanted.contains(&(*d, index)))
                .collect();
            for document in stale {
                client.close(document);
                editor.set_diagnostics(document, Vec::new());
            }
        }
    }

    /// Asks every server to shut down (when quitting).
    pub fn shutdown(&mut self) {
        for client in &mut self.clients {
            client.shutdown();
        }
        // Give them a moment to exit cleanly before they're killed.
        let until = std::time::Instant::now() + std::time::Duration::from_millis(300);
        while std::time::Instant::now() < until && !self.clients.is_empty() {
            match self
                .receiver
                .recv_timeout(std::time::Duration::from_millis(20))
            {
                Ok(Incoming::Message(id, message)) => {
                    if let (None, Some(request)) =
                        (message["method"].as_str(), message["id"].as_i64())
                        && let Some(client) = self.clients.iter_mut().find(|c| c.id == id)
                    {
                        let _ = client.handle_response(request, &message);
                    }
                }
                Ok(Incoming::Closed(id)) => self.clients.retain(|c| c.id != id),
                Err(_) => {}
            }
        }
        self.clients.clear();
    }
}

/// Whether a diagnostic comes from a check that runs on save (cargo
/// check's rustc and clippy, as rust-analyzer passes them on): its places
/// are in the file as saved, whatever version it's sent with.
fn from_saved_file(d: &Value) -> bool {
    matches!(d["source"].as_str(), Some("rustc" | "clippy" | "cargo"))
}

/// A `publishDiagnostics` list for a buffer with unsaved changes. Those
/// from a check on save are placed in the saved file (rust-analyzer sends
/// them again, unmoved, whenever its own change), then moved to where those
/// lines are in the buffer now; the rest are the buffer's.
fn placed_in_unsaved(
    document: &crate::editor::Document,
    list: &Value,
    encoding: convert::Encoding,
) -> Vec<Diagnostic> {
    let buffer = document.buffer();
    let items = list.as_array().map_or(&[][..], Vec::as_slice);
    let saved_text = document
        .path()
        .filter(|_| items.iter().any(from_saved_file))
        .and_then(|path| std::fs::read_to_string(path).ok());
    let Some(saved_text) = saved_text else {
        return to_diagnostics(buffer, list, encoding);
    };
    let (saved, own): (Vec<Value>, Vec<Value>) = items.iter().cloned().partition(from_saved_file);
    let mut diagnostics = to_diagnostics(buffer, &Value::Array(own), encoding);
    let saved_buffer = crate::core::Buffer::from_text(&saved_text);
    let current = buffer.text();
    let rows = saved_rows_now(&saved_text, &current);
    let place = |p: crate::core::Position| {
        let row = rows.get(p.row).copied().unwrap_or(buffer.line_count() - 1);
        let width = buffer
            .line(row)
            .trim_end_matches(['\n', '\r'])
            .chars()
            .count();
        crate::core::Position::new(row, p.col.min(width))
    };
    for mut d in to_diagnostics(&saved_buffer, &Value::Array(saved), encoding) {
        d.start = place(d.start);
        d.end = place(d.end).max(d.start);
        diagnostics.push(d);
    }
    diagnostics.sort_by_key(|d| (d.start, d.severity));
    diagnostics
}

/// For each line of `saved`, the line it is in `current` (a line changed
/// or taken out: where the change is).
fn saved_rows_now(saved: &str, current: &str) -> Vec<usize> {
    let old: Vec<&str> = saved.lines().collect();
    let new: Vec<&str> = current.lines().collect();
    let last = new.len().saturating_sub(1);
    let mut rows = vec![0; old.len()];
    // A huge file's diff gives up early (its lines then roughly placed).
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(50);
    let ops = similar::capture_diff_slices_deadline(
        similar::Algorithm::Myers,
        &old,
        &new,
        Some(deadline),
    );
    for op in ops {
        match op {
            similar::DiffOp::Equal {
                old_index,
                new_index,
                len,
            } => {
                for i in 0..len {
                    rows[old_index + i] = new_index + i;
                }
            }
            similar::DiffOp::Delete {
                old_index,
                old_len,
                new_index,
            }
            | similar::DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                ..
            } => {
                for i in 0..old_len {
                    rows[old_index + i] = new_index.min(last);
                }
            }
            similar::DiffOp::Insert { .. } => {}
        }
    }
    rows
}

/// A `publishDiagnostics` list as diagnostics in `buffer` (positions in
/// chars).
fn to_diagnostics(
    buffer: &crate::core::Buffer,
    list: &Value,
    encoding: convert::Encoding,
) -> Vec<Diagnostic> {
    list.as_array()
        .into_iter()
        .flatten()
        .map(|d| Diagnostic {
            start: convert::from_lsp(buffer, &d["range"]["start"], encoding),
            end: convert::from_lsp(buffer, &d["range"]["end"], encoding),
            severity: Severity::from_lsp(d["severity"].as_u64()),
            message: d["message"].as_str().unwrap_or_default().to_string(),
            source: d["source"].as_str().map(str::to_string),
        })
        .collect()
}

/// The open document at `path`, if any.
fn document_at(editor: &Editor, path: &Path) -> Option<DocumentId> {
    let wanted = absolute(path);
    editor.buffers().iter().map(|b| b.id).find(|&id| {
        editor
            .document_by_id(id)
            .and_then(|d| d.path())
            .is_some_and(|p| absolute(p) == wanted)
    })
}

/// `path` canonicalized, or for one that isn't there yet, made absolute.
fn absolute(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir().unwrap_or_default().join(path)
        }
    })
}

/// The project root for the file at `path`: the nearest directory above it
/// holding one of `markers`, else the nearest with `.git`, else its own.
pub fn find_root(path: &Path, markers: &[String]) -> PathBuf {
    // A new file (`:e new.rs`) isn't there to canonicalize: its nearest
    // folder that is, made absolute.
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    let dir = absolute
        .ancestors()
        .skip(1)
        .find_map(|d| std::fs::canonicalize(d).ok())
        .unwrap_or_else(|| absolute.parent().unwrap_or(&absolute).to_path_buf());
    let with = |names: &[&str]| {
        dir.ancestors()
            .find(|d| names.iter().any(|m| d.join(m).exists()))
            .map(Path::to_path_buf)
    };
    let markers: Vec<&str> = markers.iter().map(String::as_str).collect();
    with(&markers).or_else(|| with(&[".git"])).unwrap_or(dir)
}

#[cfg(test)]
mod tests {
    #[test]
    fn saved_lines_are_found_in_the_buffer() {
        let saved = "fn a() {}\nlet x = 1;\nfn b() {}\n";
        // Three lines put in at the top, `let` changed.
        let now = "/**\n * note\n */\nfn a() {}\nlet x = 2;\nfn b() {}";
        assert_eq!(super::saved_rows_now(saved, now), [3, 4, 5]);
        assert_eq!(super::saved_rows_now("a\nb\n", "b"), [0, 0]);
    }

    use super::*;

    #[test]
    fn roots_are_the_nearest_marked_directory() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::create_dir_all(root.join("crate/src/deep")).unwrap();
        std::fs::write(root.join("crate/Cargo.toml"), "").unwrap();
        std::fs::create_dir(root.join(".git")).unwrap();
        let file = root.join("crate/src/deep/a.rs");
        assert_eq!(find_root(&file, &["Cargo.toml".into()]), root.join("crate"));
        assert_eq!(
            find_root(&file, &["nothing".into()]),
            root,
            "else the repository"
        );
        let loose = tempfile::tempdir().unwrap();
        let loose = std::fs::canonicalize(loose.path()).unwrap();
        assert_eq!(
            find_root(&loose.join("x.py"), &[]),
            loose,
            "else its own directory"
        );
        assert_eq!(
            find_root(&root.join("crate/new/dirs/b.rs"), &["Cargo.toml".into()]),
            root.join("crate"),
            "a new file in new folders: from the nearest folder there is"
        );
        let here = std::env::current_dir().unwrap().canonicalize().unwrap();
        assert_eq!(
            find_root(Path::new("not-yet.rs"), &["Cargo.toml".into()]),
            here,
            "a new file named relatively (`:e not-yet.rs`)"
        );
    }
}
