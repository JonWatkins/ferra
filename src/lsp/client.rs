//! One running language server: its process, the requests waiting for an
//! answer, and the documents it has open.
//!
//! - `client.rs`: one server. `Client::start` spawns it (through a `Spawner`,
//!   which tests replace with a server in the same process over pipes), starts
//!   a thread that reads its output into the `Lsp`'s channel, and sends
//!   `initialize`. Its answer gives the encoding and sync kind; then come
//!   `initialized` and `workspace/didChangeConfiguration` with the settings
//!   (pyright waits for that before it checks anything). `change` sends a
//!   document's edits since its last version: the one edit from the buffer's
//!   edit log, in place, when there's exactly one and the server counts bytes
//!   and syncs incrementally; otherwise the whole text. `saved` sends `didSave`
//!   when the document's save count (`Document::saves`) has moved, after its
//!   changes; rust-analyzer runs `cargo check` then. Documents are found by the
//!   URI they were opened as (a new file's path is relative and can't be
//!   canonicalized), else by path; a document whose path changed (`:saveas`) is
//!   closed and reopened under the new one.
//!
//! - Progress and restarting: ferra says it takes `workDoneProgress`, so
//!   servers send `$/progress` (begin, report, end, by token; their
//!   `window/workDoneProgress/create` request is answered like any other). Each
//!   `Client` keeps the work begun and not ended; the first server busy with
//!   something gives the status line's `lsp-progress` element its text
//!   (`rust-analyzer: Indexing 45%`, else the title and message) and `:lsp` its
//!   "running (…)". `:lsp-restart [name]` (the command line takes a name with
//!   `-`s when it's a command's, so `:s-a-b-` is still `:s`) leaves a request
//!   on the editor that `Lsp::update` takes before syncing: the servers it
//!   names (the buffer's, by command or language, or `all`) are sent `shutdown`
//!   and dropped (which ends their processes), their diagnostics cleared, and
//!   which commands weren't found or failed is forgotten; the sync after starts
//!   what the open files need. A server whose output ends by itself (it
//!   exited or crashed, and didn't refuse `initialize`) is dropped the same
//!   way, so the next sync starts it again, unless that's its fifth stop in
//!   three minutes (VS Code's limit): then it stays, stopped, until
//!   `:lsp-restart`, which also forgets the stops.
//!
//! - Stderr: a thread keeps the last `STDERR_LINES` lines a server writes
//!   there (`Client::stderr`), so when it stops the editor can say why
//!   (rustup's proxy for a component that isn't installed, say, exits at
//!   once with one line). The output thread waits a moment for that thread
//!   to finish before reporting `Closed`, so the lines are in by then.

use crate::wake::Sender;
use std::collections::HashMap;
use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use super::convert::{Encoding, path_to_uri};
use super::transport::{read_message, write_message};
use crate::config::ServerConfig;
use crate::editor::lsp::{LspFeature, LspQuery, LspRequest};
use crate::editor::{Document, DocumentId};

/// Identifies a client among the running ones.
pub type ClientId = usize;

/// What a client's reader thread passes on.
pub enum Incoming {
    Message(ClientId, Value),
    /// The server's output ended (it exited or crashed).
    Closed(ClientId),
}

/// A server's input and output, its stderr, and its process if it has one.
pub struct Streams {
    pub reader: Box<dyn BufRead + Send>,
    pub writer: Box<dyn Write + Send>,
    pub stderr: Option<Box<dyn Read + Send>>,
    pub child: Option<Child>,
}

/// How many of the last lines a server wrote to stderr are kept.
pub const STDERR_LINES: usize = 20;

/// The longest stderr line kept, in bytes (the rest is cut off).
const STDERR_LINE_BYTES: usize = 1000;

/// How long the output thread waits for the stderr thread once the output
/// ended (a server's child process can keep stderr open).
const STDERR_WAIT: Duration = Duration::from_millis(500);

/// Reads `stderr` to its end, keeping its last `STDERR_LINES` lines (each
/// cut to `STDERR_LINE_BYTES`, so one endless line can't grow without end)
/// in `kept`.
fn keep_stderr(stderr: impl Read, kept: &Mutex<VecDeque<String>>) {
    let mut reader = BufReader::new(stderr);
    let mut line: Vec<u8> = Vec::new();
    let push = |line: &mut Vec<u8>| {
        let text = String::from_utf8_lossy(line).trim_end().to_string();
        line.clear();
        let mut kept = kept.lock().unwrap_or_else(|e| e.into_inner());
        if kept.len() == STDERR_LINES {
            kept.pop_front();
        }
        kept.push_back(text);
    };
    loop {
        let buffer = match reader.fill_buf() {
            Ok([]) | Err(_) => break,
            Ok(buffer) => buffer,
        };
        let (taken, ended) = match buffer.iter().position(|&b| b == b'\n') {
            Some(at) => (at + 1, true),
            None => (buffer.len(), false),
        };
        let room = STDERR_LINE_BYTES.saturating_sub(line.len());
        line.extend_from_slice(&buffer[..taken.min(room)]);
        reader.consume(taken);
        if ended {
            push(&mut line);
        }
    }
    if !line.is_empty() {
        push(&mut line);
    }
}

/// What to say a server that stopped last wrote: its last line that isn't
/// empty or Rust's backtrace hint.
pub fn last_words(lines: &VecDeque<String>) -> Option<&str> {
    lines
        .iter()
        .rev()
        .map(|l| l.trim())
        .find(|l| !l.is_empty() && !l.starts_with("note: run with `RUST_BACKTRACE"))
}

/// Starts language servers. Tests replace it with one that talks to a fake
/// server in the same process.
pub trait Spawner {
    fn spawn(&self, config: &ServerConfig, root: &Path) -> io::Result<Streams>;
}

/// Runs the server's command, in the project root, talking over its stdin
/// and stdout; its stderr is kept (`Client::stderr`).
pub struct ProcessSpawner;

impl Spawner for ProcessSpawner {
    fn spawn(&self, config: &ServerConfig, root: &Path) -> io::Result<Streams> {
        // Found first, so that `NotFound` means just that: other failures
        // (a root that isn't there) say what they are.
        let program = find_program(&config.command, std::env::var_os("PATH").as_deref())
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not on PATH"))?;
        if !root.is_dir() {
            return Err(io::Error::other(format!(
                "its root {} isn't a directory",
                root.display()
            )));
        }
        let mut child = Command::new(program)
            .args(&config.args)
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let stdout = child.stdout.take().expect("piped");
        let stdin = child.stdin.take().expect("piped");
        let stderr = child.stderr.take().expect("piped");
        Ok(Streams {
            reader: Box::new(BufReader::new(stdout)),
            writer: Box::new(stdin),
            stderr: Some(Box::new(stderr)),
            child: Some(child),
        })
    }
}

/// Where `command` is: itself if it has a `/`, else the first executable
/// file of that name in `path`'s directories.
pub fn find_program(command: &str, path: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    let runnable = |p: &Path| {
        p.metadata().is_ok_and(|m| {
            #[cfg(unix)]
            let executable = std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o111 != 0;
            #[cfg(not(unix))]
            let executable = true;
            m.is_file() && executable
        })
    };
    if command.contains('/') {
        let p = PathBuf::from(command);
        return runnable(&p).then_some(p);
    }
    std::env::split_paths(path?)
        .map(|dir| dir.join(command))
        .find(|p| runnable(p))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Waiting for the answer to `initialize`.
    Starting,
    Ready,
    /// It stopped, or never started properly; the reason.
    Stopped(String),
}

/// How the server wants document changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sync {
    None,
    Full,
    Incremental,
}

/// A document the server has open.
struct Synced {
    uri: String,
    saves: u64,
    version: i64,
    buffer_id: u64,
    edit_seq: u64,
}

/// What a request was, so its answer can be handled.
enum Pending {
    Initialize,
    Shutdown,
    Feature(LspRequest),
    /// One part of a request asked in parts (code actions at the symbol,
    /// 0, and for its line, 1), answered together.
    Part(LspRequest, usize),
    /// `workspace/executeCommand`: for the query that ran it (a code
    /// action's), if any, answered when it's done.
    Command(Option<LspRequest>),
}

/// An error a server answered with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResponseError {
    pub code: i64,
    pub message: String,
}

impl ResponseError {
    /// Whether it only means the answer is out of date (the text changed,
    /// or the request was cancelled), so it's not worth reporting.
    pub fn is_stale(&self) -> bool {
        matches!(self.code, -32802..=-32800)
    }
}

/// What an answer from the server was for.
pub enum Response {
    /// Nothing more to do.
    Done,
    /// `initialize` failed: why.
    Failed(String),
    /// The answer to an editor request.
    Feature(LspRequest, Result<Value, ResponseError>),
    /// The answer to part of one (see `Pending::Part`).
    Part(LspRequest, usize, Result<Value, ResponseError>),
    /// A command run for a query has finished (or failed).
    Command(LspRequest, Result<Value, ResponseError>),
}

/// A response's result, or the error it has instead.
fn response(message: &Value) -> Result<Value, ResponseError> {
    match message.get("error") {
        Some(error) => Err(ResponseError {
            code: error["code"].as_i64().unwrap_or(0),
            message: error["message"].as_str().unwrap_or("failed").to_string(),
        }),
        None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
    }
}

/// The method that asks for `feature`, and the capability that says the
/// server can answer it.
fn feature_method(feature: LspFeature) -> (&'static str, &'static str) {
    match feature {
        LspFeature::Hover => ("textDocument/hover", "hoverProvider"),
        LspFeature::Definition => ("textDocument/definition", "definitionProvider"),
        LspFeature::Declaration => ("textDocument/declaration", "declarationProvider"),
        LspFeature::TypeDefinition => ("textDocument/typeDefinition", "typeDefinitionProvider"),
        LspFeature::Implementation => ("textDocument/implementation", "implementationProvider"),
        LspFeature::References => ("textDocument/references", "referencesProvider"),
        LspFeature::Completion => ("textDocument/completion", "completionProvider"),
        LspFeature::ResolveCompletion => ("completionItem/resolve", "completionProvider"),
        LspFeature::Format => ("textDocument/formatting", "documentFormattingProvider"),
        LspFeature::PrepareRename => ("textDocument/prepareRename", "renameProvider"),
        LspFeature::Rename => ("textDocument/rename", "renameProvider"),
        LspFeature::CodeAction | LspFeature::ApplyCodeAction => {
            ("textDocument/codeAction", "codeActionProvider")
        }
        LspFeature::ResolveCodeAction => ("codeAction/resolve", "codeActionProvider"),
        LspFeature::SignatureHelp => ("textDocument/signatureHelp", "signatureHelpProvider"),
        LspFeature::DocumentSymbols | LspFeature::Outline => {
            ("textDocument/documentSymbol", "documentSymbolProvider")
        }
        LspFeature::WorkspaceSymbols => ("workspace/symbol", "workspaceSymbolProvider"),
        LspFeature::DocumentHighlight => (
            "textDocument/documentHighlight",
            "documentHighlightProvider",
        ),
        LspFeature::InlayHint => ("textDocument/inlayHint", "inlayHintProvider"),
        LspFeature::Callers | LspFeature::Callees => {
            ("textDocument/prepareCallHierarchy", "callHierarchyProvider")
        }
        // Checked on its own (`will_rename`): it's under `workspace`.
        LspFeature::MoveFile => ("workspace/willRenameFiles", "workspace"),
    }
}

pub struct Client {
    pub id: ClientId,
    /// The command, which names it in messages (`rust-analyzer`).
    pub name: String,
    pub language: String,
    pub root: PathBuf,
    pub state: State,
    /// It answered `initialize` with an error: it isn't started again
    /// when it exits.
    pub refused: bool,
    writer: crate::outbox::Outbox,
    child: Option<Child>,
    /// The last lines it wrote to stderr (`STDERR_LINES` at most).
    pub stderr: Arc<Mutex<VecDeque<String>>>,
    next_request: i64,
    pending: HashMap<i64, Pending>,
    pub encoding: Encoding,
    sync: Sync,
    documents: HashMap<DocumentId, Synced>,
    /// The settings from config, as JSON.
    settings: Value,
    /// What it said it can do, in its answer to `initialize`.
    capabilities: Value,
    /// The title of the last command it was asked to run (a code
    /// action's), for the message when it sends edits back.
    pub command_title: Option<String>,
    /// The query whose command it's running, which the edits it sends
    /// meanwhile are for.
    pub running: Option<LspRequest>,
    /// What it's busy with, by progress token, in the order begun: the
    /// title, and the latest message and percentage.
    progress: Vec<(String, String, Option<String>, Option<u64>)>,
}

impl Client {
    /// Starts the server for `language` in `root` and sends `initialize`;
    /// its messages go to `sender`.
    pub fn start(
        id: ClientId,
        language: &str,
        config: &ServerConfig,
        root: &Path,
        spawner: &dyn Spawner,
        sender: Sender<Incoming>,
    ) -> io::Result<Client> {
        let Streams {
            mut reader,
            writer,
            stderr,
            child,
        } = spawner.spawn(config, root)?;
        let kept = Arc::new(Mutex::new(VecDeque::new()));
        // Disconnected once the stderr thread is done.
        let (stderr_done, stderr_ended) = mpsc::channel::<()>();
        if let Some(stderr) = stderr {
            let kept = Arc::clone(&kept);
            thread::spawn(move || {
                keep_stderr(stderr, &kept);
                drop(stderr_done);
            });
        } else {
            drop(stderr_done);
        }
        thread::spawn(move || {
            while let Ok(Some(message)) = read_message(&mut reader) {
                if sender.send(Incoming::Message(id, message)).is_err() {
                    return;
                }
            }
            // Its last words first.
            let _ = stderr_ended.recv_timeout(STDERR_WAIT);
            let _ = sender.send(Incoming::Closed(id));
        });
        let mut client = Client {
            id,
            name: config.command.clone(),
            language: language.to_string(),
            root: root.to_path_buf(),
            state: State::Starting,
            refused: false,
            writer: crate::outbox::Outbox::spawn(writer, "lsp-out", |out, message| {
                write_message(out, message)
            }),
            child,
            stderr: kept,
            next_request: 1,
            pending: HashMap::new(),
            encoding: Encoding::Utf16,
            sync: Sync::Full,
            documents: HashMap::new(),
            settings: serde_json::to_value(&config.settings).unwrap_or_else(|_| json!({})),
            capabilities: Value::Null,
            command_title: None,
            running: None,
            progress: Vec::new(),
        };
        let root_uri = path_to_uri(root);
        let name = root.file_name().map_or_else(
            || root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        client.request(
            "initialize",
            json!({
                "processId": std::process::id(),
                "clientInfo": { "name": "ferra", "version": env!("CARGO_PKG_VERSION") },
                "rootUri": root_uri,
                "rootPath": root.display().to_string(),
                "workspaceFolders": [{ "uri": root_uri, "name": name }],
                "capabilities": {
                    "general": { "positionEncodings": ["utf-8", "utf-16"] },
                    "textDocument": {
                        "synchronization": { "dynamicRegistration": false, "didSave": true },
                        "publishDiagnostics": { "relatedInformation": false },
                        "hover": { "contentFormat": ["markdown", "plaintext"] },
                        "definition": { "linkSupport": true },
                        "declaration": { "linkSupport": true },
                        "typeDefinition": { "linkSupport": true },
                        "implementation": { "linkSupport": true },
                        "references": {},
                        "callHierarchy": { "dynamicRegistration": false },
                        "rename": { "prepareSupport": true },
                        "documentSymbol": { "hierarchicalDocumentSymbolSupport": true },
                        "documentHighlight": {},
                        "inlayHint": { "dynamicRegistration": false },
                        "signatureHelp": {
                            "signatureInformation": {
                                "documentationFormat": ["markdown", "plaintext"],
                                "parameterInformation": { "labelOffsetSupport": true },
                                "activeParameterSupport": true,
                            },
                            "contextSupport": true,
                        },
                        "codeAction": {
                            "codeActionLiteralSupport": {
                                "codeActionKind": { "valueSet": [
                                    "", "quickfix", "refactor", "refactor.extract",
                                    "refactor.inline", "refactor.rewrite", "source",
                                    "source.organizeImports", "source.fixAll",
                                ]},
                            },
                            "isPreferredSupport": true,
                            "disabledSupport": true,
                            "dataSupport": true,
                            "resolveSupport": { "properties": ["edit", "command"] },
                        },
                        // Snippets go in as their text, with the cursor at
                        // the first tab stop (the CSS and HTML servers
                        // complete nothing without them).
                        "completion": {
                            // clangd's: edits before the word (`.` to `->`).
                            "editsNearCursor": true,
                            "completionItem": {
                                "snippetSupport": true,
                                "labelDetailsSupport": true,
                                "documentationFormat": ["markdown", "plaintext"],
                                // Imports can come once an item is taken
                                // (rust-analyzer only offers items needing
                                // one when they can), and documentation
                                // once one is chosen (lighter lists).
                                "resolveSupport": {
                                    "properties": ["additionalTextEdits", "documentation"],
                                },
                            },
                            "contextSupport": true,
                        },
                    },
                    "workspace": {
                        "workspaceFolders": true,
                        "configuration": true,
                        // `workspace/inlayHint/refresh`: ask again (once a
                        // server's indexed the project, say).
                        "inlayHint": { "refreshSupport": true },
                        // Edits by file, with the version they're for; no
                        // creating, renaming or deleting files.
                        "workspaceEdit": { "documentChanges": true },
                        // Servers' commands can ask ferra to make edits.
                        "applyEdit": true,
                        "symbol": {},
                        "executeCommand": { "dynamicRegistration": false },
                        // Moving a file: asked for the edits it needs first
                        // (imports), told after.
                        "fileOperations": { "willRename": true, "didRename": true },
                    },
                    // `$/progress`: what it's busy with, for the status line.
                    "window": { "workDoneProgress": true },
                },
            }),
            Pending::Initialize,
        );
        Ok(client)
    }

    fn send(&mut self, message: Value) {
        if !self.writer.send(message) {
            self.state = State::Stopped("it stopped reading its input".into());
        }
    }

    fn request(&mut self, method: &str, params: Value, kind: Pending) -> i64 {
        let id = self.next_request;
        self.next_request += 1;
        self.pending.insert(id, kind);
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        id
    }

    /// Whether request `id` is still waiting for its answer.
    pub fn waiting_for(&self, id: i64) -> bool {
        self.pending.contains_key(&id)
    }

    /// Asks the server to format `request`'s document, indenting with
    /// `tab_size` columns, in spaces or tabs. Returns the request's id.
    pub fn request_format(
        &mut self,
        request: LspRequest,
        tab_size: usize,
        spaces: bool,
        range: Option<(Value, Value)>,
    ) -> i64 {
        let uri = self
            .documents
            .get(&request.document)
            .map(|s| s.uri.clone())
            .unwrap_or_default();
        let mut params = json!({
            "textDocument": { "uri": uri },
            "options": { "tabSize": tab_size, "insertSpaces": spaces },
        });
        let method = match range {
            Some((start, end)) => {
                params["range"] = json!({ "start": start, "end": end });
                "textDocument/rangeFormatting"
            }
            None => "textDocument/formatting",
        };
        self.request(method, params, Pending::Feature(request))
    }

    /// Whether it formats part of a file (`documentRangeFormattingProvider`).
    pub fn formats_ranges(&self) -> bool {
        !matches!(
            self.capabilities.get("documentRangeFormattingProvider"),
            None | Some(Value::Null | Value::Bool(false))
        )
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    /// The settings in `section` (`python.analysis`), or `{}`.
    pub fn settings_section(&self, section: Option<&str>) -> Value {
        let mut value = &self.settings;
        for part in section.into_iter().flat_map(|s| s.split('.')) {
            match value.get(part) {
                Some(inner) => value = inner,
                None => return json!({}),
            }
        }
        value.clone()
    }

    /// Answers a request from the server.
    pub fn respond(&mut self, id: Value, result: Value) {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }

    /// How many files it has open (sent with `didOpen`).
    pub fn open_files(&self) -> usize {
        self.documents.len()
    }

    /// Whether the server said it can answer `feature`.
    pub fn supports(&self, feature: LspFeature) -> bool {
        let (_, capability) = feature_method(feature);
        !matches!(
            self.capabilities.get(capability),
            None | Some(Value::Null | Value::Bool(false))
        )
    }

    /// Whether it can say first if a rename can be made, and from what
    /// name (`prepareRename`): only if it said so in `renameProvider`.
    pub fn prepares_rename(&self) -> bool {
        self.capabilities["renameProvider"]["prepareProvider"].as_bool() == Some(true)
    }

    /// Whether the server fills in completion items' details on asking.
    pub fn resolves_completions(&self) -> bool {
        self.capabilities["completionProvider"]["resolveProvider"].as_bool() == Some(true)
    }

    /// Asks for the code actions for `start`..`end` (LSP positions) in
    /// `request`'s document, with the diagnostics there they might fix;
    /// only those of kind `only` (`source`: organize imports, fix all...),
    /// if given; as `part` of the request, if it's asked in parts.
    pub fn request_code_actions(
        &mut self,
        request: LspRequest,
        (start, end): (Value, Value),
        diagnostics: Vec<Value>,
        only: Option<&str>,
        part: Option<usize>,
    ) {
        let Some(synced) = self.documents.get(&request.document) else {
            return;
        };
        let mut context = json!({ "diagnostics": diagnostics, "triggerKind": 1 });
        if let Some(only) = only {
            context["only"] = json!([only]);
        }
        let params = json!({
            "textDocument": { "uri": synced.uri },
            "range": { "start": start, "end": end },
            "context": context,
        });
        let pending = match part {
            Some(part) => Pending::Part(request, part),
            None => Pending::Feature(request),
        };
        self.request("textDocument/codeAction", params, pending);
    }

    /// Whether it wants asking before a file's moved (`willRename`).
    pub fn will_rename(&self) -> bool {
        self.capabilities["workspace"]["fileOperations"]["willRename"].is_object()
    }

    /// Asks for the edits moving `from` to `to` needs.
    pub fn request_will_rename(&mut self, request: LspRequest, from: &Path, to: &Path) {
        let files = json!([{ "oldUri": path_to_uri(from), "newUri": path_to_uri(to) }]);
        self.request(
            "workspace/willRenameFiles",
            json!({ "files": files }),
            Pending::Feature(request),
        );
    }

    /// Tells it `from` was moved to `to`, if it wants to know.
    pub fn did_rename(&mut self, from: &Path, to: &Path) {
        if self.capabilities["workspace"]["fileOperations"]["didRename"].is_object() {
            let files = json!([{ "oldUri": path_to_uri(from), "newUri": path_to_uri(to) }]);
            self.notify("workspace/didRenameFiles", json!({ "files": files }));
        }
    }

    /// The second step of a call hierarchy request: the calls to (for
    /// `Callers`) or from (`Callees`) `item`, as `prepareCallHierarchy`
    /// gave it.
    pub fn request_calls(&mut self, request: LspRequest, item: Value) {
        let method = if request.feature() == LspFeature::Callers {
            "callHierarchy/incomingCalls"
        } else {
            "callHierarchy/outgoingCalls"
        };
        self.request(method, json!({ "item": item }), Pending::Feature(request));
    }

    /// Asks for the inlay hints in `start..end` of the request's document.
    pub fn request_inlay_hints(&mut self, request: LspRequest, start: Value, end: Value) {
        let Some(synced) = self.documents.get(&request.document) else {
            return;
        };
        let params = json!({
            "textDocument": { "uri": synced.uri },
            "range": { "start": start, "end": end },
        });
        self.request("textDocument/inlayHint", params, Pending::Feature(request));
    }

    /// Whether the server fills in code actions' edits on asking.
    pub fn resolves_code_actions(&self) -> bool {
        self.capabilities["codeActionProvider"]["resolveProvider"].as_bool() == Some(true)
    }

    /// Asks for the rest of code action `action` (as the server sent it).
    pub fn resolve_code_action(&mut self, request: LspRequest, action: Value) {
        self.request("codeAction/resolve", action, Pending::Feature(request));
    }

    /// Has the server run `command` (a `Command`: its name and arguments),
    /// for the action titled `title`, made for `request`: the edits it
    /// sends while it runs are for that, and it's answered once it's done.
    pub fn execute_command(&mut self, command: &Value, title: &str, request: Option<LspRequest>) {
        self.command_title = Some(title.to_string());
        self.running.clone_from(&request);
        let params = json!({
            "command": command["command"],
            "arguments": command.get("arguments").cloned().unwrap_or(json!([])),
        });
        self.request(
            "workspace/executeCommand",
            params,
            Pending::Command(request),
        );
    }

    /// Asks for the rest of completion `item` (as the server sent it).
    pub fn resolve_completion(&mut self, request: LspRequest, item: Value) {
        self.request("completionItem/resolve", item, Pending::Feature(request));
    }

    /// Whether typing `c` should ask for the signature (`(`, `,`).
    pub fn signature_triggered_by(&self, c: char) -> bool {
        let provider = &self.capabilities["signatureHelpProvider"];
        ["triggerCharacters", "retriggerCharacters"]
            .iter()
            .any(|key| {
                provider[key].as_array().is_some_and(|chars| {
                    chars
                        .iter()
                        .any(|t| t.as_str() == Some(c.encode_utf8(&mut [0; 4])))
                })
            })
    }

    /// Whether typing `c` should start completing (`.` in most languages).
    pub fn completes_after(&self, c: char) -> bool {
        self.capabilities["completionProvider"]["triggerCharacters"]
            .as_array()
            .is_some_and(|chars| {
                chars
                    .iter()
                    .any(|t| t.as_str() == Some(c.encode_utf8(&mut [0; 4])))
            })
    }

    /// Asks for `request`'s feature in the document it's in (which the
    /// server has open), at LSP position `position`.
    pub fn request_feature(&mut self, request: LspRequest, position: Value) {
        let Some(synced) = self.documents.get(&request.document) else {
            return;
        };
        let (method, _) = feature_method(request.feature());
        let mut params = json!({
            "textDocument": { "uri": synced.uri },
            "position": position,
        });
        // These are about the file, or the project: no position.
        if matches!(
            request.feature(),
            LspFeature::DocumentSymbols | LspFeature::Outline
        ) {
            params = json!({ "textDocument": { "uri": synced.uri } });
        } else if let LspQuery::WorkspaceSymbols { query } = &request.query {
            params = json!({ "query": query });
        }
        match &request.query {
            LspQuery::References => {
                params["context"] = json!({ "includeDeclaration": true });
            }
            LspQuery::Rename { name } => {
                params["newName"] = json!(name);
            }
            LspQuery::SignatureHelp { trigger, retrigger } => {
                let mut context = json!({
                    "triggerKind": if request.reply.explicit() { 1 } else { 3 },
                    "isRetrigger": retrigger.is_some(),
                });
                // The one showing, with the overload stepped to as active.
                if let Some(showing) = retrigger {
                    let labels: Vec<Value> = showing
                        .signatures
                        .iter()
                        .map(|s| json!({ "label": s.label }))
                        .collect();
                    context["activeSignatureHelp"] = json!({
                        "signatures": labels,
                        "activeSignature": showing.index,
                    });
                }
                if let Some(c) = trigger.filter(|c| self.signature_triggered_by(*c)) {
                    context["triggerKind"] = json!(2);
                    context["triggerCharacter"] = json!(c.to_string());
                }
                params["context"] = context;
            }
            LspQuery::Completion { trigger, .. } => {
                params["context"] = match trigger {
                    Some(c) => json!({ "triggerKind": 2, "triggerCharacter": c.to_string() }),
                    None => json!({ "triggerKind": 1 }),
                };
            }
            _ => {}
        }
        self.request(method, params, Pending::Feature(request));
    }

    /// The requests it hasn't answered, taken (as it's stopped or being
    /// stopped), so each can be answered that it won't be.
    pub fn take_unanswered(&mut self) -> Vec<LspRequest> {
        let ids: Vec<i64> = self
            .pending
            .iter()
            .filter(|(_, p)| {
                matches!(
                    p,
                    Pending::Feature(_) | Pending::Part(..) | Pending::Command(Some(_))
                )
            })
            .map(|(id, _)| *id)
            .collect();
        let mut taken: Vec<(i64, LspRequest)> = ids
            .into_iter()
            .filter_map(|id| match self.pending.remove(&id) {
                Some(
                    Pending::Feature(request)
                    | Pending::Part(request, _)
                    | Pending::Command(Some(request)),
                ) => Some((id, request)),
                _ => None,
            })
            .collect();
        taken.sort_by_key(|(id, _)| *id);
        // A request asked in parts, once.
        let mut unanswered: Vec<LspRequest> = Vec::new();
        for (_, request) in taken {
            if !unanswered.contains(&request) {
                unanswered.push(request);
            }
        }
        unanswered
    }

    /// Handles the answer to one of our requests.
    pub fn handle_response(&mut self, id: i64, message: &Value) -> Response {
        match self.pending.remove(&id) {
            Some(Pending::Initialize) => {
                if let Some(error) = message.get("error") {
                    let text = error["message"].as_str().unwrap_or("initialize failed");
                    self.state = State::Stopped(text.to_string());
                    self.refused = true;
                    return Response::Failed(text.to_string());
                }
                self.capabilities = message["result"]["capabilities"].clone();
                let capabilities = &message["result"]["capabilities"];
                self.encoding = Encoding::from_name(capabilities["positionEncoding"].as_str());
                let change = match &capabilities["textDocumentSync"] {
                    Value::Number(n) => n.as_u64(),
                    Value::Object(o) => o.get("change").and_then(Value::as_u64),
                    _ => None,
                };
                self.sync = match change {
                    Some(0) => Sync::None,
                    Some(2) => Sync::Incremental,
                    _ => Sync::Full,
                };
                self.state = State::Ready;
                self.notify("initialized", json!({}));
                // Some servers (pyright) do nothing until told their
                // settings changed; they then ask for them.
                let settings = self.settings.clone();
                self.notify(
                    "workspace/didChangeConfiguration",
                    json!({ "settings": settings }),
                );
                Response::Done
            }
            Some(Pending::Shutdown) => {
                self.notify("exit", Value::Null);
                Response::Done
            }
            Some(Pending::Command(request)) => {
                if self.running == request {
                    self.running = None;
                }
                match (request, message.get("error")) {
                    (Some(request), _) => Response::Command(request, response(message)),
                    (None, Some(error)) => {
                        Response::Failed(error["message"].as_str().unwrap_or("failed").into())
                    }
                    (None, None) => Response::Done,
                }
            }
            // Typing on asks again; an answer with a newer one on its way
            // would only be replaced, so it's not worth reading.
            Some(Pending::Feature(request))
                if matches!(
                    request.feature(),
                    LspFeature::Completion
                        | LspFeature::SignatureHelp
                        | LspFeature::WorkspaceSymbols
                ) && self.pending.iter().any(|(later, pending)| {
                    *later > id
                        && matches!(pending, Pending::Feature(r)
                                if r.feature() == request.feature()
                                    && r.document == request.document)
                }) =>
            {
                Response::Done
            }
            Some(Pending::Feature(request)) => Response::Feature(request, response(message)),
            Some(Pending::Part(request, part)) => Response::Part(request, part, response(message)),
            None => Response::Done,
        }
    }

    /// Follows a `$/progress` notification: work begun, reported on, or
    /// ended.
    pub fn note_progress(&mut self, params: &Value) {
        let token = match &params["token"] {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        let value = &params["value"];
        let message = value["message"].as_str().map(str::to_string);
        let percentage = value["percentage"].as_u64();
        match value["kind"].as_str() {
            Some("begin") => {
                let title = value["title"].as_str().unwrap_or("").to_string();
                self.progress.retain(|(t, ..)| *t != token);
                self.progress.push((token, title, message, percentage));
            }
            Some("report") => {
                if let Some(work) = self.progress.iter_mut().find(|(t, ..)| *t == token) {
                    if message.is_some() {
                        work.2 = message;
                    }
                    if percentage.is_some() {
                        work.3 = percentage;
                    }
                }
            }
            Some("end") => self.progress.retain(|(t, ..)| *t != token),
            _ => {}
        }
    }

    /// What it's busy with (`Indexing 45%`, or the title and message), if
    /// anything: the work begun first.
    pub fn busy_with(&self) -> Option<String> {
        let (_, title, message, percentage) = self.progress.first()?;
        let text = match (percentage, message) {
            (Some(p), _) => format!("{title} {p}%"),
            (None, Some(m)) if !m.is_empty() => format!("{title}: {m}"),
            _ => title.clone(),
        };
        Some(text.trim().to_string())
    }

    /// The version of `id` the server last had sent.
    pub fn document_version(&self, id: DocumentId) -> Option<i64> {
        self.documents.get(&id).map(|s| s.version)
    }

    /// Whether the server has `id` open.
    pub fn has_document(&self, id: DocumentId) -> bool {
        self.documents.contains_key(&id)
    }

    /// The URI `id` is open as, if it is.
    pub fn document_uri(&self, id: DocumentId) -> Option<&str> {
        self.documents.get(&id).map(|s| s.uri.as_str())
    }

    /// Tells the server `document` was saved, if it was since it was last
    /// told (rust-analyzer runs `cargo check` then). Its changes go first.
    pub fn saved(&mut self, document: &Document) {
        let Some(synced) = self.documents.get_mut(&document.id()) else {
            return;
        };
        if synced.saves == document.saves() {
            return;
        }
        synced.saves = document.saves();
        let uri = synced.uri.clone();
        self.notify(
            "textDocument/didSave",
            json!({ "textDocument": { "uri": uri } }),
        );
    }

    /// The URIs of the documents it has open, by document.
    pub fn document_uris(&self) -> impl Iterator<Item = (DocumentId, &str)> {
        self.documents.iter().map(|(id, s)| (*id, s.uri.as_str()))
    }

    /// Opens `document` (at `path`, in the language the server calls
    /// `language_id`) on the server.
    pub fn open(&mut self, document: &Document, path: &Path, language_id: &str) {
        let uri = path_to_uri(path);
        let buffer = document.buffer();
        self.notify(
            "textDocument/didOpen",
            json!({ "textDocument": {
                "uri": uri,
                "languageId": language_id,
                "version": 1,
                "text": buffer.text(),
            }}),
        );
        self.documents.insert(
            document.id(),
            Synced {
                uri,
                saves: document.saves(),
                version: 1,
                buffer_id: buffer.id(),
                edit_seq: buffer.edit_seq(),
            },
        );
    }

    /// Sends `document`'s changes since it was last sent: just the edits
    /// (from the buffer's edit log) when the server takes them in bytes,
    /// otherwise the whole text.
    pub fn change(&mut self, document: &Document) {
        let Some(synced) = self.documents.get(&document.id()) else {
            return;
        };
        let buffer = document.buffer();
        if synced.buffer_id == buffer.id() && synced.edit_seq == buffer.edit_seq() {
            return;
        }
        let edits = (synced.buffer_id == buffer.id())
            .then(|| buffer.edits_since(synced.edit_seq))
            .flatten();
        let changes = match (self.sync, self.encoding, edits) {
            (Sync::None, ..) => None,
            // One edit since the last sync, in a server that counts bytes:
            // just that edit. Its range is in the text before it, and what
            // it put in is in the text now. (With several, only the last
            // one's text is still where it was put, so the whole text goes.)
            (Sync::Incremental, Encoding::Utf8, Some([edit])) => {
                let inserted = buffer.byte_text(edit.start_byte..edit.new_end_byte);
                Some(vec![json!({
                    "range": {
                        "start": { "line": edit.start.0, "character": edit.start.1 },
                        "end": { "line": edit.old_end.0, "character": edit.old_end.1 },
                    },
                    "text": inserted,
                })])
            }
            _ => Some(vec![json!({ "text": buffer.text() })]),
        };
        let synced = self.documents.get_mut(&document.id()).expect("checked");
        synced.version += 1;
        synced.buffer_id = buffer.id();
        synced.edit_seq = buffer.edit_seq();
        let (uri, version) = (synced.uri.clone(), synced.version);
        if let Some(changes) = changes {
            self.notify(
                "textDocument/didChange",
                json!({
                    "textDocument": { "uri": uri, "version": version },
                    "contentChanges": changes,
                }),
            );
        }
    }

    /// Closes `id` on the server.
    pub fn close(&mut self, id: DocumentId) {
        if let Some(synced) = self.documents.remove(&id) {
            self.notify(
                "textDocument/didClose",
                json!({ "textDocument": { "uri": synced.uri } }),
            );
        }
    }

    /// Asks the server to shut down; it exits once it answers.
    pub fn shutdown(&mut self) {
        if self.state == State::Ready {
            self.request("shutdown", Value::Null, Pending::Shutdown);
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(stderr: &[u8]) -> VecDeque<String> {
        let kept = Mutex::new(VecDeque::new());
        keep_stderr(stderr, &kept);
        kept.into_inner().unwrap()
    }

    #[test]
    fn stderr_keeps_the_last_lines() {
        let text: String = (0..30).map(|i| format!("line {i}\r\n")).collect();
        let lines = kept(text.as_bytes());
        assert_eq!(lines.len(), STDERR_LINES);
        assert_eq!(lines.front().unwrap(), "line 10");
        assert_eq!(lines.back().unwrap(), "line 29");
    }

    #[test]
    fn a_long_stderr_line_is_cut_and_the_last_unended_one_kept() {
        let mut text = vec![b'x'; 3 * STDERR_LINE_BYTES];
        text.extend_from_slice(b"\nno newline");
        let lines = kept(&text);
        assert_eq!(lines[0].len(), STDERR_LINE_BYTES);
        assert_eq!(lines[1], "no newline");
    }

    #[test]
    fn last_words_skip_blank_lines_and_the_backtrace_hint() {
        let lines: VecDeque<String> = [
            "thread 'main' panicked",
            "boom",
            "",
            "note: run with `RUST_BACKTRACE=1` env",
        ]
        .map(String::from)
        .into();
        assert_eq!(last_words(&lines), Some("boom"));
        assert_eq!(last_words(&VecDeque::new()), None);
    }

    #[cfg(unix)]
    #[test]
    fn programs_are_found_on_the_path_if_they_can_run() {
        use std::os::unix::fs::PermissionsExt;
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let write = |dir: &Path, mode| {
            let p = dir.join("ls-x");
            std::fs::write(&p, "").unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
            p
        };
        write(a.path(), 0o644);
        let runnable = write(b.path(), 0o755);
        let path = std::env::join_paths([a.path(), b.path()]).unwrap();
        assert_eq!(
            find_program("ls-x", Some(&path)),
            Some(runnable.clone()),
            "skips one that can't run"
        );
        assert_eq!(find_program("nope", Some(&path)), None);
        assert_eq!(find_program("ls-x", None), None);
        let full = runnable.display().to_string();
        assert_eq!(
            find_program(&full, None),
            Some(runnable),
            "a path is used as is"
        );
    }
}
