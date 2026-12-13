//! Application wiring: owns the editor, commands, keymap and UI state, and
//! runs the event loop.

mod background;
pub mod crash;
mod inbox;
mod session;
mod themes;
pub use session::default_dir as session_dir;
mod macros;
mod mouse;
mod mouse_hover;
mod normal;
mod repeat;
mod sources;
mod terminal;
mod watch_files;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use repeat::{ChangeRecorder, EditStamp};

use crossterm::event::{self, Event};
use inbox::{Arrival, Inbox};
use ratatui::{DefaultTerminal, Frame};

use crate::clipboard::{self, Clipboard};
use crate::commands::{CommandRegistry, Invocation};
use crate::config::StatusElement;
use crate::config::{Config, Theme};
use crate::editor::{Editor, Message, Mode};
use crate::events::{self, EventKind};
use crate::input::{InputHandler, KeyCode, KeyPress, Keymap, Lookup, Outcome, paste_keys};
use crate::plugins::PluginHost;
use crate::syntax::SyntaxEngine;
use crate::ui::{self, Views};

/// Upper bound on keys handled between redraws, so the screen still updates
/// during a very long paste.
const MAX_KEYS_PER_FRAME: usize = 256;

/// Drawing panicking this many times running ends the editor.
const MAX_DRAW_FAILURES: u32 = 3;

/// The pointer moving with no button held (which only changes its shape).
fn is_pointer_move(event: &Event) -> bool {
    matches!(event, Event::Mouse(m) if m.kind == event::MouseEventKind::Moved)
}

/// Keys collected while replaying, to act on as one when `<PasteEnd>`
/// comes.
enum ReplayedBlock {
    /// A paste's text.
    Paste(String),
    /// A completion step's keys (see `repeat::completion_keys`).
    Completion(Vec<KeyPress>),
}

pub struct App {
    editor: Editor,
    commands: CommandRegistry,
    keymap: Keymap,
    /// Where things were last drawn, for the mouse.
    screen_map: ui::ScreenMap,
    /// What a drag that's going on is doing.
    dragging: Option<mouse::Drag>,
    /// The last click: when, where, and how many in a row (for double and
    /// triple clicks).
    last_click: Option<(Instant, ratatui::layout::Position, u8)>,
    /// The mouse pointer's shape wanted over what's under it (a CSS name).
    pointer: &'static str,
    /// Where the pointer last was, for a paste (a file dropped on the
    /// terminal pastes its path) to go where it was dropped.
    pointer_at: Option<ratatui::layout::Position>,
    /// Where the pointer's resting, until its hover's due.
    hover_wait: Option<mouse_hover::HoverWait>,
    /// The pointer's moving changed what's shown (its hover went).
    hover_changed: bool,
    /// Open files watched for changes made by other programs (see
    /// `watch_files.rs`), once the event loop's started.
    watching: Option<watch_files::Watching>,
    /// The keymap with the open popup's and the shown sidebar view's own
    /// keys, while they have some.
    popup_keymap: Option<Keymap>,
    theme: Theme,
    /// The themes there are, and which is in use.
    themes: themes::Themes,
    /// The user's own `[theme]`, laid over the chosen theme.
    user_theme: toml::Table,
    input: InputHandler,
    /// Scroll state per window and buffer.
    views: Views,
    changes: ChangeRecorder,
    syntax: SyntaxEngine,
    macros: macros::MacroState,
    /// The Lua runtime, created when the first plugin loads.
    plugins: Option<PluginHost>,
    /// The config's keys and hooks, to start again from when plugins
    /// reload (dropping what they registered).
    config_keys: Keymap,
    /// The user's own `[keys]`, for building the keys again when `keymap`
    /// changes, and the keymap they were built for.
    user_keys: toml::Table,
    /// Where sessions are kept (`restore-session`), if anywhere.
    session_dir: Option<std::path::PathBuf>,
    keymap_preset: crate::config::KeymapPreset,
    config_hooks: HashMap<EventKind, Vec<String>>,
    /// The config's languages, before plugins add theirs.
    config_languages: crate::config::Languages,
    /// Where `init.lua` and `plugins/` were loaded from, for reloading.
    plugin_config_dir: Option<std::path::PathBuf>,
    /// True while `.` feeds the last change back in, so it isn't re-recorded.
    replaying: bool,
    /// A paste or completion being replayed key by key (from a macro or
    /// `.`), between `<PasteStart>` or `<Completed>` and `<PasteEnd>`.
    replayed_block: Option<ReplayedBlock>,
    /// Work running on other threads (the file picker's listing).
    background: background::Background,
    /// The last error from each plugin status function, so it's shown once.
    plugin_status_errors: HashMap<String, String>,
    /// Language servers for the open files.
    /// Shared with the editor's formatter, which waits on it mid-command.
    lsp: std::rc::Rc<std::cell::RefCell<crate::lsp::Lsp>>,
    /// The coding agent (`agent`), talked to over ACP.
    agents: crate::agent::Agents,
    /// The agent sidebar's spinner's frame, as last drawn.
    agent_spinner: Option<usize>,
}

impl Default for App {
    fn default() -> Self {
        Self::new(Config::default())
    }
}

impl App {
    pub fn new(config: Config) -> Self {
        let (commands, mut unknown_hook_commands) = base_commands(&config.hooks);
        let mut editor = Editor::new(config.editor.clone());
        editor.languages = config.languages.clone();
        let mut app = Self {
            editor,
            commands,
            keymap: config.keys.clone(),
            config_keys: config.keys,
            user_keys: config.user_keys,
            session_dir: None,
            keymap_preset: config.editor.keymap,
            config_hooks: config.hooks,
            config_languages: config.languages,
            plugin_config_dir: None,
            popup_keymap: None,
            screen_map: ui::ScreenMap::default(),
            dragging: None,
            last_click: None,
            pointer: "default",
            pointer_at: None,
            hover_wait: None,
            hover_changed: false,
            watching: None,
            theme: config.theme,
            themes: themes::Themes::default(),
            user_theme: config.user_theme,
            input: InputHandler::default(),
            views: Views::default(),
            changes: ChangeRecorder::default(),
            syntax: SyntaxEngine::default(),
            macros: macros::MacroState::default(),
            plugins: None,
            replaying: false,
            replayed_block: None,
            background: background::Background::default(),
            plugin_status_errors: HashMap::new(),
            lsp: Default::default(),
            agents: crate::agent::Agents::new(config.agents.clone()),
            agent_spinner: None,
        };
        app.editor
            .agent_chat_mut()
            .set_names(config.agents.keys().cloned().collect());
        let formatter = crate::lsp::LspFormatter::new(std::rc::Rc::clone(&app.lsp));
        app.editor.set_formatter(Box::new(formatter));
        let mode = app.editor.options.clipboard;
        let provider = app.editor.options.clipboard_provider;
        app.editor
            .registers
            .set_clipboard(clipboard::for_provider(provider), mode);
        app.validate_keymap();
        app.refresh_menu_hints();
        // ferra's own theme is in place; another waits for its pack.
        if app.editor.options.color_theme == themes::BUILT_IN {
            app.themes.applied = themes::BUILT_IN.into();
        }
        // VS Code's keys start out typing.
        app.input.set_modeless(app.editor.modeless());
        app.editor.keymap_switched();
        if !unknown_hook_commands.is_empty() {
            unknown_hook_commands.sort_unstable();
            let text = format!(
                "Hooks reference unknown commands: {}",
                unknown_hook_commands.join(", ")
            );
            app.editor.set_message(Message::error(text));
        }
        app
    }

    /// `>`, `@` or `:` typed first in the quick-open box (Ctrl+P): the
    /// command palette, the file's symbols, or a line to go to, as in VS
    /// Code. Backspace on the `>` or `@` goes back to files.
    fn follow_quick_open(&mut self) {
        let Some(prefix) = self.editor.take_quick_open_switch() else {
            return;
        };
        match prefix {
            '>' => {
                self.execute("command_palette", Invocation::default());
                if let Some(picker) = self.editor.picker_mut() {
                    picker.set_quick_open(Some('>'));
                }
            }
            '@' => {
                // The language server sends them; the picker opens then.
                self.editor.set_mode(Mode::Normal);
                self.editor.quick_open_waits_for('@');
                self.execute("symbol_picker", Invocation::default());
                if self
                    .editor
                    .message()
                    .is_some_and(|m| m.severity == crate::editor::Severity::Error)
                {
                    self.editor.quick_open_gave_up();
                }
            }
            ':' => {
                self.editor.set_mode(Mode::Normal);
                self.editor.ask_goto_line();
            }
            _ => {}
        }
    }

    /// The mode the editor rests in: normal with Vim's keys, insert with
    /// VS Code's. Its keys are the ones shown in menus and the splash.
    fn home_mode(&self) -> Mode {
        if self.editor.modeless() {
            Mode::Insert
        } else {
            Mode::Normal
        }
    }

    /// After a command: if `keymap` changed (`:set`, the settings editor),
    /// the keys are built again for it, the user's and plugins' over them.
    fn follow_keymap_option(&mut self) {
        let preset = self.editor.global_options().keymap;
        if preset == self.keymap_preset {
            return;
        }
        self.keymap_preset = preset;
        match crate::config::keymap_for(preset, &self.user_keys) {
            Ok(keys) => self.config_keys = keys,
            Err(error) => {
                self.editor.set_message(Message::error(error));
                return;
            }
        }
        if self.plugins.is_some() {
            // Plugins' keys go back on top.
            let message = self.editor.message().cloned();
            self.reload_plugins(false);
            if let Some(message) = message {
                self.editor.set_message(message);
            }
        } else {
            self.keymap = self.config_keys.clone();
            self.popup_keymap = None;
            self.refresh_menu_hints();
        }
        self.input.reset();
        self.input.set_modeless(self.editor.modeless());
        self.editor.keymap_switched();
    }

    /// Every binding, for the keybinding editor: its keys, mode and where
    /// it comes from, and every command with no keys; by command.
    fn binding_rows(&self) -> Vec<crate::editor::keybindings::BindingRow> {
        use crate::editor::keybindings::{BindingRow, BindingSource};
        use crate::input::parse_keys;
        let user_line = |mode: Mode, keys: &[KeyPress]| -> Option<String> {
            let toml::Value::Table(table) = self.user_keys.get(mode.id())? else {
                return None;
            };
            table.iter().find_map(|(notation, command)| {
                (parse_keys(notation).ok()?.as_slice() == keys)
                    .then(|| command.as_str().unwrap_or_default().to_string())
            })
        };
        let describe = |command: &str| {
            self.commands
                .get(command)
                .map(|c| c.description.clone())
                .unwrap_or_default()
        };
        let mut rows = Vec::new();
        let mut bound = std::collections::HashSet::new();
        for mode in Mode::ALL {
            for (keys, command) in self.keymap.bindings(mode) {
                let source = if self.config_keys.command_at(mode, &keys) != Some(command.as_str()) {
                    BindingSource::Plugin
                } else if user_line(mode, &keys).as_deref() == Some(command.as_str()) {
                    BindingSource::User
                } else {
                    BindingSource::Keymap
                };
                bound.insert(command.clone());
                rows.push(BindingRow {
                    description: describe(&command),
                    command,
                    keys,
                    mode: Some(mode),
                    source,
                });
            }
        }
        // The keymap's bindings the user took away.
        if let Ok(defaults) = crate::config::keymap_for(self.keymap_preset, &toml::Table::new()) {
            for mode in Mode::ALL {
                let Some(toml::Value::Table(table)) = self.user_keys.get(mode.id()) else {
                    continue;
                };
                for (notation, command) in table {
                    let (Ok(keys), Some("")) = (parse_keys(notation), command.as_str()) else {
                        continue;
                    };
                    if let Some(command) = defaults.command_at(mode, &keys) {
                        rows.push(BindingRow {
                            description: describe(command),
                            command: command.to_string(),
                            keys,
                            mode: Some(mode),
                            source: BindingSource::Removed,
                        });
                    }
                }
            }
        }
        for command in self.commands.commands() {
            if !bound.contains(&command.name) {
                rows.push(BindingRow {
                    command: command.name.clone(),
                    description: command.description.clone(),
                    keys: Vec::new(),
                    mode: None,
                    source: BindingSource::Unbound,
                });
            }
        }
        let mode_order = |m: Option<Mode>| m.map_or(usize::MAX, |m| m as usize);
        rows.sort_by(|a, b| {
            (
                &a.command,
                mode_order(a.mode),
                crate::editor::keybindings::notation(&a.keys),
            )
                .cmp(&(
                    &b.command,
                    mode_order(b.mode),
                    crate::editor::keybindings::notation(&b.keys),
                ))
        });
        rows
    }

    /// Makes the keybinding editor's changes: the user's keys changed (and
    /// `config.toml` with them), then the keys built again.
    fn apply_key_edits(&mut self) {
        use crate::input::parse_keys;
        let edits = self.editor.take_key_edits();
        if edits.is_empty() {
            return;
        }
        let file = self.editor.config_file().map(std::path::Path::to_path_buf);
        let mut said = Vec::new();
        for edit in &edits {
            let mode = edit.mode.id();
            let notation = crate::editor::keybindings::notation(&edit.keys);
            let table = self
                .user_keys
                .entry(mode)
                .or_insert_with(|| toml::Value::Table(toml::Table::new()));
            let toml::Value::Table(table) = table else {
                continue;
            };
            // The user's lines for these keys, however they're written.
            let same: Vec<String> = table
                .keys()
                .filter(|n| parse_keys(n).is_ok_and(|k| k == edit.keys))
                .cloned()
                .collect();
            for old in &same {
                table.remove(old);
                if let Some(file) = &file
                    && let Err(error) = crate::config::edit::write_key(file, mode, old, None)
                {
                    self.editor.set_message(Message::error(error));
                    return;
                }
            }
            if let Some(command) = &edit.command {
                table.insert(notation.clone(), toml::Value::String(command.clone()));
                if let Some(file) = &file
                    && let Err(error) =
                        crate::config::edit::write_key(file, mode, &notation, Some(command))
                {
                    self.editor.set_message(Message::error(error));
                    return;
                }
            }
            said.push(match edit.command.as_deref() {
                Some("") => format!("{notation} in {mode}: taken away"),
                Some(command) => format!("{notation} in {mode}: {command}"),
                None => format!("{notation} in {mode}: back to the keymap's"),
            });
        }
        // Rebuilt, the plugins' keys back on top.
        match crate::config::keymap_for(self.keymap_preset, &self.user_keys) {
            Ok(keys) => self.config_keys = keys,
            Err(error) => {
                self.editor.set_message(Message::error(error));
                return;
            }
        }
        let message = self.editor.message().cloned();
        if self.plugins.is_some() {
            self.reload_plugins(false);
        } else {
            self.keymap = self.config_keys.clone();
            self.popup_keymap = None;
            self.refresh_menu_hints();
        }
        let rows = self.binding_rows();
        self.editor.keybindings_show(rows, None);
        match message.filter(|m| m.severity == crate::editor::Severity::Error) {
            Some(warning) => self.editor.set_message(warning),
            None => {
                let mut text = said.join(", ");
                if file.is_none() {
                    text.push_str(" (not saved: there's no config file)");
                }
                self.editor.set_message(Message::info(text));
            }
        }
    }

    /// Warns about bindings to commands that don't exist (usually typos).
    fn validate_keymap(&mut self) {
        let mut unknown: Vec<String> = self
            .keymap
            .bound_commands()
            .into_iter()
            .filter(|(_, command)| !self.commands.contains(command))
            .map(|(mode, command)| format!("{command} ({})", mode.id()))
            .collect();
        if !unknown.is_empty() {
            unknown.sort();
            let text = format!("Keymap references unknown commands: {}", unknown.join(", "));
            self.editor.set_message(Message::error(text));
        }
    }

    pub fn editor(&self) -> &Editor {
        &self.editor
    }

    pub fn editor_mut(&mut self) -> &mut Editor {
        &mut self.editor
    }

    pub fn commands_mut(&mut self) -> &mut CommandRegistry {
        &mut self.commands
    }

    /// Loads Lua plugins: the installed packages (`plugins.toml`, from
    /// the folder `set_plugin_paths` gave), then from `config_dir`
    /// `init.lua` and `plugins/*.lua`, so those can set packages up.
    /// Problems are shown on the message line (and returned, so they can be
    /// shown again after startup messages); a broken plugin doesn't stop the
    /// others, or the editor, from loading.
    pub fn load_plugins(&mut self, config_dir: &std::path::Path) -> Option<String> {
        // Theme packs' themes come with them.
        self.themes.installed.clear();
        let errors = self.load_plugins_from(config_dir);
        self.reapply_theme();
        errors
    }

    fn load_plugins_from(&mut self, config_dir: &std::path::Path) -> Option<String> {
        self.plugin_config_dir = Some(config_dir.to_path_buf());
        let paths = self.editor.plugin_paths().cloned();
        let packages = match &paths {
            Some(paths) => crate::plugins::packages::wanted(paths),
            None => Ok(Default::default()),
        };
        let has_plugins = config_dir.join("init.lua").is_file()
            || config_dir.join("plugins").is_dir()
            || !matches!(&packages, Ok(p) if p.is_empty());
        if !has_plugins {
            return None;
        }
        let mut errors = Vec::new();
        if let Err(error) = self.plugin_host() {
            errors.push(error);
        } else {
            match (&paths, packages) {
                (Some(paths), Ok(packages)) => {
                    for (name, wanted) in &packages {
                        if paths.dir(name).is_dir() {
                            errors.extend(self.load_package(&paths.root(name, wanted)));
                        } else {
                            errors.push(format!(
                                "{name} is in plugins.toml but not installed \
                                 (:plugin_install installs it)"
                            ));
                        }
                    }
                }
                (_, Err(error)) => errors.push(error),
                (None, Ok(_)) => {}
            }
            if let Some(host) = &self.plugins {
                errors.extend(host.load_dir(config_dir));
            }
        }
        errors.extend(self.install_plugins());
        // A `plugin:name` status line element no plugin provides.
        let layout = &self.editor.options.statusline_layout;
        for element in layout
            .left
            .iter()
            .chain(&layout.center)
            .chain(&layout.right)
        {
            if let StatusElement::Plugin(name) = element
                && !self.plugins.as_ref().is_some_and(|p| p.has_status(name))
            {
                errors.push(format!(
                    "statusline-layout: no plugin provides plugin:{name}"
                ));
            }
        }
        if errors.is_empty() {
            return None;
        }
        self.offer_compiler_for(&errors);
        let text = format!("Plugin errors: {}", errors.join("; "));
        self.editor.set_message(Message::error(text.clone()));
        Some(text)
    }

    /// Loads one plugin from source (`name` is used in error messages).
    pub fn load_plugin(&mut self, name: &str, source: &str) -> Result<(), String> {
        self.plugin_host()?.load(name, source)?;
        let errors = self.install_plugins();
        match errors.is_empty() {
            true => Ok(()),
            false => Err(errors.join("; ")),
        }
    }

    /// Loads the package in `dir`: adds the languages it brings, then runs
    /// its Lua. Returns what went wrong. (Commands it registers wait for
    /// `install_plugins`.)
    fn load_package(&mut self, dir: &std::path::Path) -> Vec<String> {
        let mut errors = self.add_pack_themes(dir);
        match crate::plugins::packages::Manifest::read(dir) {
            Ok(manifest) if !manifest.languages.is_empty() => {
                let options = self.editor.global_options().clone();
                for (language, file_type) in manifest.languages {
                    if let Err(e) = self.editor.languages.add(&language, file_type, &options) {
                        errors.push(format!("{}: {e}", manifest.name));
                    }
                }
                // Open buffers in the new languages get their options.
                self.editor.refresh_options();
            }
            // Reported by the host, below, with the plugin's name.
            Ok(_) | Err(_) => {}
        }
        if let Ok(manifest) = crate::plugins::packages::Manifest::read(dir) {
            for (language, spec) in &manifest.grammars {
                let known = self.editor.languages.names().any(|n| n == language);
                let result = if known {
                    crate::plugins::grammars::load(dir, language, spec)
                } else {
                    Err(format!(
                        "grammars.{language}: there's no language {language} \
                         (add [languages.{language}])"
                    ))
                };
                if let Err(e) = result {
                    errors.push(format!("{}: {e}", manifest.name));
                }
            }
        }
        match self.plugin_host() {
            Ok(host) => errors.extend(host.load_package(dir).err()),
            Err(e) => errors.push(e),
        }
        errors
    }

    /// If a grammar in `errors` (`name: ...`) couldn't be built for want of
    /// a C compiler, offers to install one.
    fn offer_compiler_for(&mut self, errors: &[String]) {
        let Some(error) = errors
            .iter()
            .find(|e| crate::plugins::grammars::needs_compiler(e))
        else {
            return;
        };
        let grammar = error
            .split(':')
            .next()
            .unwrap_or("plugin's")
            .trim()
            .to_string();
        self.editor.offer_compiler(&grammar);
        // Not opened by a key: its keys are bound now.
        self.after_background_popup();
    }

    /// Where plugin packages are installed and recorded.
    pub fn set_plugin_paths(&mut self, paths: crate::plugins::packages::PluginPaths) {
        self.editor.set_plugin_paths(paths);
    }

    /// `:plugin_reload` (and after updating or removing): a fresh Lua
    /// state, the commands and keys back to the built-ins and config, and
    /// every plugin loaded again. Says so if `announce` (errors always,
    /// and they're returned).
    pub fn reload_plugins(&mut self, announce: bool) -> Option<String> {
        let config_dir = self
            .plugin_config_dir
            .clone()
            .or_else(|| self.editor.plugin_paths().map(|p| p.config.clone()));
        let Some(config_dir) = config_dir else {
            let error = "No config folder to load plugins from".to_string();
            self.editor.set_message(Message::error(error.clone()));
            return Some(error);
        };
        self.plugins = None;
        (self.commands, _) = base_commands(&self.config_hooks);
        self.keymap = self.config_keys.clone();
        self.refresh_menu_hints();
        self.editor.languages = self.config_languages.clone();
        self.popup_keymap = None;
        self.plugin_status_errors.clear();
        let shown = self.editor.clear_plugin_ui();
        if self.editor.popup().is_some() {
            self.editor.close_popup();
        }
        let error = self.load_plugins(&config_dir);
        // Buffers in a language that went away lose its options.
        self.editor.refresh_options();
        if let Some(name) = shown {
            self.editor.show_plugin_view_again(&name);
        }
        if error.is_none() && announce {
            self.editor.set_message(Message::info("Plugins reloaded"));
        }
        error
    }

    /// A plugin job's results: records them, loads what changed and says
    /// how it went.
    fn finish_plugin_job(&mut self, done: background::PackageDone) {
        use crate::plugins::packages;
        use background::PackageDone;
        let Some(paths) = self.editor.plugin_paths().cloned() else {
            return;
        };
        let installed_text = |i: &packages::Installed| {
            format!(
                "{} {} ({})",
                i.manifest.name,
                i.manifest.version,
                i.short_commit()
            )
        };
        match done {
            PackageDone::Installed(Err(error)) => self
                .editor
                .set_message(Message::error(format!("Plugin not installed: {error}"))),
            PackageDone::Installed(Ok(installed)) => {
                let installed = *installed;
                let done = format!("Installed {}", installed_text(&installed));
                let message = match packages::record(&paths, &installed) {
                    Err(error) => {
                        Message::error(format!("{done}, but couldn't record it: {error}"))
                    }
                    Ok(()) => {
                        // Only the new one loads: the others are unchanged.
                        let name = &installed.manifest.name;
                        let mut errors = installed.warnings.clone();
                        let root = installed.source.root(&paths.dir(name));
                        errors.extend(self.load_package(&root));
                        errors.extend(self.install_plugins());
                        self.offer_compiler_for(&errors);
                        if errors.is_empty() {
                            Message::info(done)
                        } else {
                            Message::error(format!(
                                "{done}, but it failed to load: {}",
                                errors.join("; ")
                            ))
                        }
                    }
                };
                self.editor.set_message(message);
            }
            PackageDone::Checked(Err(error)) => self.editor.set_message(Message::error(error)),
            PackageDone::Checked(Ok(checked)) => self.editor.plugin_show_updates(checked),
            PackageDone::Browsed(Ok(index)) => self.editor.plugin_show_index(index),
            PackageDone::Refreshed(index) => self.editor.plugin_index_refreshed(index),
            PackageDone::Browsed(Err(error)) => self.editor.set_message(Message::error(error)),
            PackageDone::Updated(results) => {
                let mut done = Vec::new();
                let mut errors = Vec::new();
                for result in results {
                    match result.and_then(|updated| {
                        let background::Updated {
                            name,
                            commit,
                            version,
                            warnings,
                        } = updated;
                        packages::lock(&paths, &name, &commit)?;
                        let short = &commit[..commit.len().min(7)];
                        Ok((format!("{name} {version} ({short})"), warnings))
                    }) {
                        Ok((text, warnings)) => {
                            done.push(text);
                            errors.extend(warnings);
                        }
                        Err(error) => errors.push(error),
                    }
                }
                self.after_plugin_changes("Updated", done, errors);
            }
            PackageDone::Restored(results) => {
                let mut done = Vec::new();
                let mut errors = Vec::new();
                for result in results {
                    match result.and_then(|installed| {
                        packages::record(&paths, &installed)?;
                        Ok((installed_text(&installed), installed.warnings))
                    }) {
                        Ok((text, warnings)) => {
                            done.push(text);
                            errors.extend(warnings);
                        }
                        Err(error) => errors.push(error),
                    }
                }
                self.after_plugin_changes("Installed", done, errors);
            }
        }
    }

    /// After updating or restoring: reloads if anything changed, then says
    /// what did and what failed.
    fn after_plugin_changes(&mut self, verb: &str, done: Vec<String>, errors: Vec<String>) {
        let mut errors = errors;
        if !done.is_empty() {
            errors.extend(self.reload_plugins(false));
        }
        self.offer_compiler_for(&errors);
        let message = match (done.is_empty(), errors.is_empty()) {
            (_, true) => Message::info(format!("{verb} {}", done.join(", "))),
            (true, false) => Message::error(errors.join("; ")),
            (false, false) => {
                Message::error(format!("{verb} {}; {}", done.join(", "), errors.join("; ")))
            }
        };
        self.editor.set_message(message);
    }

    fn plugin_host(&mut self) -> Result<&PluginHost, String> {
        if self.plugins.is_none() {
            self.plugins = Some(PluginHost::new()?);
        }
        Ok(self.plugins.as_ref().expect("just created"))
    }

    fn install_plugins(&mut self) -> Vec<String> {
        let Some(host) = &self.plugins else {
            return Vec::new();
        };
        let errors = host.install(&mut self.commands, &mut self.keymap);
        self.editor.add_sidebar_views(host.take_new_views());
        self.refresh_menu_hints();
        errors
    }

    /// The keys menus show beside their items, from the keymap (normal
    /// mode's), as the find box labels them (⌃ on macOS).
    fn refresh_menu_hints(&mut self) {
        use crate::editor::menu_bar::{MENUS, TEXT_MENU, TREE_MENU, TREE_ROOT_MENU};
        let mac = cfg!(target_os = "macos");
        let home = self.home_mode();
        // The bar's and the text's menus show the keys where you type; the
        // file tree's, the sidebar's.
        let items = MENUS
            .iter()
            .flat_map(|menu| menu.items.iter().flatten())
            .chain(TEXT_MENU.iter().flatten())
            .map(|item| (item, home))
            .chain(
                TREE_MENU
                    .iter()
                    .chain(TREE_ROOT_MENU)
                    .flatten()
                    .map(|item| (item, Mode::Sidebar)),
            );
        let hints = items
            .filter_map(|((_, command), mode)| {
                let keys = self.keymap.hint_keys(mode, command)?;
                Some((command.to_string(), ui::find::key_label(&keys, mac)))
            })
            .collect();
        self.editor.set_menu_hints(hints);
    }

    /// Before drawing: calls the `lines` function of the plugin view the
    /// sidebar shows, if it needs making. An error shows as its one line
    /// (and as a message).
    fn make_plugin_view(&mut self) {
        // The Outline's lines are ferra's own.
        if self.editor.plugin_view_to_make().as_deref() == Some(crate::editor::outline::OUTLINE) {
            self.editor.make_outline_lines();
            return;
        }
        let (Some(plugins), Some(name)) = (&self.plugins, self.editor.plugin_view_to_make()) else {
            return;
        };
        let mut cx = crate::commands::Context {
            editor: &mut self.editor,
            registry: &self.commands,
            count: None,
            register: None,
            args: &[],
            bang: false,
            char_arg: None,
            range: None,
            arg_text: "",
        };
        let lines = match plugins.view_lines(&name, &mut cx) {
            Ok(lines) => lines,
            Err(error) => {
                let error = format!("sidebar view {name}: {error}");
                self.editor.set_message(Message::error(error.clone()));
                vec![vec![crate::editor::popup::PopupSpan {
                    text: error,
                    style: Some("ui.message.error".into()),
                }]]
            }
        };
        self.editor.set_plugin_view_lines(&name, lines);
    }

    /// Opens files at startup, one buffer each, showing the first.
    /// Opens the files named on the command line, or with none, shows the
    /// splash screen.
    pub fn open_all(&mut self, paths: &[std::path::PathBuf]) {
        if paths.is_empty() {
            self.editor.show_splash();
            return;
        }
        let mut first = None;
        for path in paths {
            self.open(path);
            first.get_or_insert(self.editor.document.id());
        }
        if let Some(id) = first {
            self.editor.switch_to(id);
        }
        // A popup plugins opened while loading (a C compiler's offer) keeps
        // the keys.
        self.editor.refocus_popup();
    }

    /// Opens a file, reporting any failure on the message line (the editor
    /// carries on with whatever buffer it had).
    pub fn open(&mut self, path: &std::path::Path) {
        if let Err(error) = self.editor.open(path) {
            self.editor.set_message(Message::error(error.to_string()));
        }
        self.dispatch_events();
    }

    pub fn should_quit(&self) -> bool {
        self.editor.should_quit()
    }

    /// Runs the event loop until the user quits.
    pub fn run(mut self, terminal: &mut DefaultTerminal) -> std::io::Result<()> {
        terminal::enable_bracketed_paste()?;
        terminal::enable_focus_reporting()?;
        self.lsp.borrow_mut().enable();
        // A terminal that doesn't answer is used the old way.
        let enhanced_keys = self.editor.options.kitty_keyboard
            && terminal::enable_keyboard_enhancement().unwrap_or(false);
        // From here on, the input's read on a thread (asking the terminal,
        // as above, can't be done after).
        let inbox = Inbox::start()?;
        self.watch_files();
        let mut shape = None;
        // Mouse reporting follows the `mouse` option (`:set mouse` too).
        let mut mouse = false;
        let mut pointer = "default";
        // When a half-typed key sequence gives up waiting.
        let mut deadline: Option<Instant> = None;
        // Drawn after input, and otherwise only when something changes (a
        // server's message, a background job's results): waking to check
        // for those doesn't redraw.
        let mut redraw = true;
        // Panics are caught (see `crash`); drawing failing this many times
        // running gives up.
        crash::install();
        let mut draw_failures = 0;
        while !self.should_quit() {
            if let Some(report) = crash::take_thread_panic() {
                self.editor
                    .set_message(Message::error(format!("{report} (details in :log)")));
                redraw = true;
            }
            // What the sources have (see `sources.rs`): taken in before
            // each draw, and each time round while they're busy.
            redraw |= self.update();
            if redraw {
                match crash::catching(|| terminal.draw(|frame| self.draw(frame))) {
                    Ok(drawn) => {
                        drawn?;
                        draw_failures = 0;
                    }
                    Err(panic) => {
                        draw_failures += 1;
                        if draw_failures >= MAX_DRAW_FAILURES {
                            return Err(self.give_up(&panic));
                        }
                        self.caught_panic("drawing", &panic);
                        // The half-drawn frame mustn't be diffed against.
                        terminal.clear()?;
                        continue;
                    }
                }
                // The shell's terminal takes the size its panel was drawn at.
                self.editor.apply_terminal_size();
                redraw = false;
            }

            let wanted = self
                .editor
                .options
                .cursor_shape
                .for_mode(self.editor.mode());
            let wanted = if let Some(asked) = self.editor.terminal_cursor_shape() {
                // What the panel's program asked for (Vim's bar in insert).
                asked
            } else if self.editor.replacing() {
                (self.editor.options.cursor_shape.replace, false)
            } else if self.editor.modeless() && self.editor.mode() == Mode::Visual {
                // A selection with VS Code's keys ends at the cursor: a bar.
                (self.editor.options.cursor_shape.insert, false)
            } else {
                (wanted, false)
            };
            if shape != Some(wanted) {
                terminal::set_cursor_shape(wanted.0, wanted.1)?;
                shape = Some(wanted);
            }
            if self.editor.take_terminal_bell() {
                terminal::ring_bell()?;
            }
            if mouse != self.editor.options.mouse {
                mouse = self.editor.options.mouse;
                terminal::set_mouse_capture(mouse)?;
            }
            if mouse && pointer != self.pointer {
                pointer = self.pointer;
                terminal::set_pointer_shape(pointer)?;
            }

            // Wait for input, for a half-typed key sequence to time out, for
            // a source that's waiting on time (checking open files is one),
            // or for a background thread to send something (it wakes the
            // loop, see `inbox.rs`).
            let hover_due = self.hover_due();
            let due = [deadline, hover_due, self.sources_due()]
                .into_iter()
                .flatten()
                .min();
            let wait = due.map(|due| due.saturating_duration_since(Instant::now()));
            let event = match inbox.next(wait) {
                Some(Arrival::Input(event)) => event,
                Some(Arrival::Failed(error)) => return Err(error),
                // Timed out, or woken: what's due is done, and what the
                // sources have is taken in at the top. (Checked when woken
                // too, so a busy shell can't hold the timers off.)
                None | Some(Arrival::Wake) => {
                    let now = Instant::now();
                    if deadline.is_some_and(|due| now >= due) {
                        self.handle_key_timeout();
                        deadline = None;
                        redraw = true;
                    }
                    if hover_due.is_some_and(|due| now >= due) {
                        self.show_pending_hover();
                        redraw = true;
                    }
                    continue;
                }
            };
            // Handle every key that's already waiting before drawing again,
            // so a burst of input (fast typing, key repeat, a paste) costs
            // one redraw and one re-highlight rather than one per key. The
            // pointer moving only changes its shape: no redraw for that.
            redraw = !is_pointer_move(&event);
            self.handle_event_caught(event);
            let mut handled = 1;
            while handled < MAX_KEYS_PER_FRAME && !self.should_quit() {
                match inbox.try_next() {
                    Some(Arrival::Input(event)) => {
                        redraw |= !is_pointer_move(&event);
                        self.handle_event_caught(event);
                        handled += 1;
                    }
                    // Taken in at the top, after these keys.
                    Some(Arrival::Wake) => {}
                    Some(Arrival::Failed(error)) => return Err(error),
                    None => break,
                }
            }
            redraw |= std::mem::take(&mut self.hover_changed);
            deadline = self.key_deadline();
        }
        // No more reports from the terminal first: the mouse's would come
        // in while the rest is done, and be echoed into the shell once ferra's
        // gone (`0;9;18m` after the prompt).
        if mouse {
            terminal::set_mouse_capture(false)?;
        }
        terminal::disable_focus_reporting()?;
        // What's open, for the next start here.
        if let Err(error) = self.save_session() {
            crate::log::error(&format!("saving the session: {error}"));
        }
        self.lsp.borrow_mut().shutdown();
        if enhanced_keys {
            terminal::disable_keyboard_enhancement()?;
        }
        if pointer != "default" {
            terminal::set_pointer_shape("default")?;
        }
        terminal::disable_bracketed_paste()?;
        terminal::restore_cursor_shape()?;
        // What was already on its way, read and dropped.
        terminal::drain_input();
        Ok(())
    }

    /// Handles `event`, reporting a panic on the message line rather than
    /// crashing.
    fn handle_event_caught(&mut self, event: Event) {
        let what = match &event {
            Event::Key(key) => format!("handling the key {:?}", key.code),
            Event::Mouse(mouse) => format!("handling the mouse ({:?})", mouse.kind),
            Event::Paste(_) => "pasting".into(),
            _ => "handling an event".into(),
        };
        if let Event::Mouse(mouse) = &event
            && matches!(
                mouse.kind,
                event::MouseEventKind::Down(_) | event::MouseEventKind::Up(_)
            )
        {
            crate::log::note_input(|| format!("[{:?} {},{}]", mouse.kind, mouse.column, mouse.row));
        }
        if let Err(panic) = crash::catching(|| self.handle_event(event)) {
            self.caught_panic(&what, &panic);
        }
    }

    /// A panic was caught while doing `what`: the log gets the editor's
    /// state (the hook wrote the panic itself), the message line says so.
    fn caught_panic(&mut self, what: &str, panic: &str) {
        crate::log::debug(
            "ERROR",
            &format!(
                "caught a panic while {what}; the editor carried on. Its state:\n{}",
                self.editor.debug_state()
            ),
        );
        self.editor.set_message(Message::error(format!(
            "ferra hit a bug while {what}: {panic} (details in :log)"
        )));
    }

    /// Drawing kept failing: saves unsaved buffers to the recovery folder
    /// and returns the error that ends the editor.
    fn give_up(&mut self, panic: &str) -> std::io::Error {
        let recovery =
            crate::log::default_path().and_then(|p| p.parent().map(|dir| dir.join("recovery")));
        let saved = recovery
            .as_deref()
            .map(|dir| self.editor.save_recovery(dir))
            .unwrap_or_default();
        let mut report = format!("ferra kept failing to draw the screen: {panic}");
        if !saved.is_empty() {
            report.push_str("\nUnsaved changes were saved to:");
            for path in &saved {
                report.push_str(&format!("\n  {}", path.display()));
            }
        }
        crate::log::error(&report);
        crate::log::debug(
            "ERROR",
            &format!("Its state:\n{}", self.editor.debug_state()),
        );
        if let Some(path) = crate::log::path() {
            report.push_str(&format!("\nThe details are in {}", path.display()));
        }
        std::io::Error::other(report)
    }

    fn handle_event(&mut self, event: Event) {
        match event {
            Event::Key(event) => {
                if let Some(key) = KeyPress::from_event(event) {
                    self.handle_key(key);
                }
            }
            Event::Paste(text) => self.handle_paste(&text),
            Event::FocusGained => self.handle_focus_gained(),
            Event::Mouse(event) => self.handle_mouse(event),
            _ => {}
        }
    }

    /// The terminal came back into focus: another program may have changed
    /// open files meanwhile. Public so tests can trigger it.
    pub fn handle_focus_gained(&mut self) {
        self.editor.check_disk_changes();
        // Git may have run meanwhile (a commit, `git add`).
        self.editor.git_refresh_all();
        self.dispatch_events();
    }

    /// With `watch-files`, checking open files for changes made by other
    /// programs when one's heard (see `watch_files.rs`): as on focus,
    /// unmodified buffers are reloaded and others warned about. Only between
    /// commands in normal mode, so a reload never lands mid-insert or
    /// mid-command. Public so tests can trigger it. Returns whether anything
    /// shown may have changed.
    pub fn check_files_while_idle(&mut self) -> bool {
        if !self.editor.options.watch_files {
            return false;
        }
        let mut changed = false;
        if self.can_reload() {
            self.editor.check_disk_changes();
            self.dispatch_events();
            changed = true;
        }
        // Files made or deleted outside ferra (by the agent, a command):
        // the tree shows them.
        if self.editor.refresh_tree_if_changed() {
            // The filter's files listed again, if it's open.
            self.start_background_requests();
            changed = true;
        }
        changed
    }

    /// Whether a buffer reloading can't land in the middle of something:
    /// the editor's resting between commands.
    fn can_reload(&self) -> bool {
        // With VS Code's keys, insert mode is where the editor rests. Typing
        // in the agent's box or the terminal isn't in a buffer, so a reload
        // can't land mid-edit there (and that's when the agent or a command
        // changes files). Nor do the file tree's keys, the git view's or
        // the Problems/Output panel's: they move about or act at once, and
        // whatever asks first (a name, a commit message, "discard?") is an
        // input box or a popup, which waits. A key they're still waiting
        // for (`gg`) isn't idle input, so that waits too.
        let elsewhere = matches!(
            self.editor.mode(),
            Mode::Agent | Mode::Terminal | Mode::Sidebar | Mode::Git | Mode::Panel
        );
        self.is_idle()
            || ((self.editor.resting() || elsewhere)
                && self.input.is_idle()
                && self.replayed_block.is_none())
    }

    /// Text pasted into the terminal (bracketed paste). It goes in exactly as
    /// copied: no auto-indent, no key bindings, one undo step (see
    /// `App::paste`). Macros and `.` record it as `<PasteStart>`, its text
    /// and `<PasteEnd>`, and put it in the same way when replayed.
    ///
    /// Recorded as keys, as Neovim does internally (`input::paste_keys`: a
    /// key per character, `<CR>` for a line break, `<Tab>` for a tab), but
    /// as a whole, and the text put in at once rather than fed through
    /// `handle_key` one key at a time, which would be slow for a big paste.
    /// When keys are replayed (a macro, `.`, `:normal`), `process_key`
    /// collects those between the markers into `App::paste` instead of
    /// running them as bindings, then puts the text in the same way. A
    /// collecting paste isn't idle, so `.` records it as part of the change
    /// it's in. A `<PasteStart>` with no `<PasteEnd>` (a macro edited by
    /// hand) is put in when the playback ends, so it can't swallow later
    /// keys. A count on `.` doesn't multiply a paste. A paste that brings
    /// its own indentation replaces the auto-indent on an otherwise blank
    /// line.
    pub fn handle_paste(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        // Dropped on the agent sidebar (or images, with it shown): into
        // its box.
        let over_agent = self
            .pointer_at
            .and_then(|at| self.target_at(at))
            .is_some_and(|target| matches!(target, ui::Target::Agent(_)));
        if self.editor.agent_chat().shown()
            && self.editor.mode() != Mode::Agent
            && (over_agent || crate::editor::agent::only_images(&text))
        {
            self.editor.set_mode(Mode::Agent);
        }
        let keys = paste_keys(&text);
        for &key in &keys {
            self.record_macro_key(key);
        }
        if self.replaying {
            self.paste(&text);
            return;
        }
        self.tracked(&keys, |app| app.paste(&text));
    }

    /// Puts in pasted `text`.
    ///
    /// In insert mode it's typed at the cursor (and joins the insert
    /// session); on a line that's only indentation so far, a paste with its
    /// own indentation replaces it. In normal and visual mode it's put in
    /// before the cursor, like `P`. Prompts and pickers take the first line;
    /// the find box all of it.
    fn paste(&mut self, text: &str) {
        self.input.reset();
        self.editor.note_key_for_completion();
        self.editor.end_completion_unless_used();
        self.editor.note_key_for_hover();
        self.editor.end_hover_unless_used();
        // Several cursors: each gets the text, or (as many lines as
        // cursors) a line each, as in VS Code.
        if self.editor.has_extra_cursors()
            && matches!(self.editor.mode(), Mode::Insert | Mode::Visual)
        {
            let lines: Vec<&str> = text.trim_end_matches('\n').split('\n').collect();
            let each = lines.len() == self.editor.extra_cursors().len() + 1;
            let mut order: Vec<crate::core::Position> =
                std::iter::once(self.editor.document.cursor())
                    .chain(self.editor.extra_cursors().iter().map(|c| c.cursor))
                    .collect();
            order.sort();
            let _ = self.editor.for_each_cursor(|editor| {
                let at = editor.document.cursor();
                let piece = match order.iter().position(|&p| p == at) {
                    Some(i) if each => lines[i],
                    _ => text,
                };
                editor.paste_over_selection(piece);
                Ok(())
            });
            return;
        }
        match self.editor.mode() {
            Mode::Insert => {
                // On a line that's only (auto-)indentation so far, a paste
                // that brings its own indentation replaces it rather than
                // adding to it.
                if self.editor.replacing() {
                    // Typed over the text, as if each char were typed.
                    text.chars().for_each(|c| self.editor.insert_text_char(c));
                    return;
                }
                let doc = &mut self.editor.document;
                let cursor = doc.cursor();
                let line = doc.buffer().line(cursor.row);
                let only_indent_before =
                    cursor.col > 0 && line.chars().take(cursor.col).all(char::is_whitespace);
                if only_indent_before && text.starts_with([' ', '\t']) {
                    doc.delete(cursor.with_col(0), cursor);
                    doc.set_cursor(cursor.with_col(0));
                }
                doc.insert_str(text);
                self.editor.note_typed(text);
            }
            // The find box takes it all: a line break in it finds across
            // lines.
            Mode::Find if !self.editor.search_typing() => {
                self.editor
                    .find_edit(|field| text.chars().for_each(|c| field.push(c)));
            }
            Mode::Command | Mode::Picker | Mode::Find | Mode::Input => {
                let first_line = text.lines().next().unwrap_or_default();
                first_line
                    .chars()
                    .for_each(|c| self.editor.insert_text_char(c));
                self.editor.search_symbols_after_key();
            }
            Mode::Visual if self.editor.modeless() => {
                self.editor.paste_over_selection(text);
                self.editor.document.commit();
            }
            Mode::Normal | Mode::Visual | Mode::OperatorPending => {
                self.editor.set_mode(Mode::Normal);
                let doc = &mut self.editor.document;
                let end = doc.insert(doc.cursor(), text);
                doc.set_cursor(end.with_col(end.col.saturating_sub(1)));
                self.editor.finish_command();
            }
            Mode::Terminal => self.editor.terminal_paste(text),
            Mode::Settings => self.editor.settings_paste(text),
            Mode::Agent => self.editor.agent_paste(text),
            Mode::Keybindings | Mode::Panel => {}
            Mode::Popup | Mode::Git => {}
            Mode::Sidebar => self.editor.tree_filter_paste(text),
        }
    }

    /// Puts in a replayed paste or completion: at its `<PasteEnd>`, or when
    /// that never came (a macro edited by hand), at the end of the
    /// playback, so it doesn't swallow the keys after it.
    fn finish_open_paste(&mut self) {
        match self.replayed_block.take() {
            Some(ReplayedBlock::Paste(text)) => self.paste(&text),
            Some(ReplayedBlock::Completion(keys)) => {
                self.editor
                    .put_completed(&repeat::completed_from_keys(&keys));
            }
            None => {}
        }
    }

    /// Replaces the clipboard behind `"+` (the system one by default).
    /// Tests use an in-memory clipboard.
    pub fn use_clipboard(&mut self, clipboard: Box<dyn Clipboard>) {
        let mode = self.editor.options.clipboard;
        self.editor.registers.set_clipboard(clipboard, mode);
    }

    /// Calls the Lua functions behind `plugin:name` status line elements, so
    /// the status line can show what they return. An error is shown once
    /// (until it changes), and the element is left empty.
    fn refresh_plugin_statuses(&mut self) {
        let Some(plugins) = &self.plugins else {
            return;
        };
        let layout = &self.editor.options.statusline_layout;
        let names: Vec<String> = layout
            .left
            .iter()
            .chain(&layout.center)
            .chain(&layout.right)
            .filter_map(|element| match element {
                StatusElement::Plugin(name) if plugins.has_status(name) => Some(name.clone()),
                _ => None,
            })
            .collect();
        for name in names {
            let mut cx = crate::commands::Context {
                editor: &mut self.editor,
                registry: &self.commands,
                count: None,
                register: None,
                args: &[],
                bang: false,
                char_arg: None,
                range: None,
                arg_text: "",
            };
            let text = match plugins.status(&name, &mut cx) {
                Ok(text) => {
                    self.plugin_status_errors.remove(&name);
                    text
                }
                Err(error) => {
                    let error = format!("plugin:{name}: {error}");
                    if self.plugin_status_errors.get(&name) != Some(&error) {
                        self.editor.set_message(Message::error(error.clone()));
                        self.plugin_status_errors.insert(name.clone(), error);
                    }
                    String::new()
                }
            };
            self.editor.set_plugin_status(&name, text);
        }
    }

    /// The agents (tests give them a fake one).
    pub fn agents_mut(&mut self) -> &mut crate::agent::Agents {
        &mut self.agents
    }

    /// Sends the language servers what's waiting and takes in what they
    /// said (a source: see `sources.rs`). Returns whether anything changed
    /// that's shown.
    fn update_lsp(&mut self) -> bool {
        self.lsp.borrow_mut().update(&mut self.editor)
    }

    /// The language servers, to replace how they're started (tests).
    pub fn lsp_mut(&mut self) -> std::cell::RefMut<'_, crate::lsp::Lsp> {
        self.lsp.borrow_mut()
    }

    pub fn draw(&mut self, frame: &mut Frame) {
        // The Outline and breadcrumbs' symbols, asked for if out of date.
        self.editor.ask_for_outline();
        self.refresh_plugin_statuses();
        self.make_plugin_view();
        self.editor.update_git_changes();
        if !self.editor.options.inlay_hints {
            self.editor.clear_inlay_hints();
        }
        let pending = self.input.pending_display();
        let open = self.editor.highlighted_documents();
        if self.syntax.cached_count() > open.len() || self.editor.syntax_trees.count() > open.len()
        {
            self.syntax.retain(&open);
            self.editor.syntax_trees.retain(&open);
        }

        let splash = if self.editor.splash_visible() {
            self.splash_entries()
        } else {
            Vec::new()
        };
        // The find box's key hints, from the keymap (so rebinding shows).
        let find_keys = if self.editor.mode() == Mode::Find {
            ui::FindKeys::from_keymap(&self.keymap)
        } else {
            ui::FindKeys::default()
        };
        let input_keys = if self.editor.input_box().is_some() {
            let label = |command| {
                self.keymap
                    .hint_keys(Mode::Input, command)
                    .map(|keys| ui::key_label(&keys, cfg!(target_os = "macos")))
            };
            ui::InputKeys {
                submit: label("input_submit"),
                cancel: label("input_cancel"),
            }
        } else {
            ui::InputKeys::default()
        };
        let terminal_keys = if self.editor.terminal_panel().is_some() {
            let label = |mode, command| {
                self.keymap
                    .hint_keys(mode, command)
                    .map(|keys| ui::key_label(&keys, cfg!(target_os = "macos")))
            };
            // With VS Code's keys, `terminal_normal` is back to the editor.
            let normal = label(Mode::Terminal, "terminal_normal");
            let (normal, leave) = if self.editor.modeless() {
                (None, label(Mode::Terminal, "terminal_leave").or(normal))
            } else {
                (normal, label(Mode::Terminal, "terminal_leave"))
            };
            ui::TerminalKeys {
                normal,
                leave,
                hide: label(Mode::Terminal, "terminal_toggle"),
                focus: label(self.home_mode(), "terminal_toggle"),
            }
        } else {
            ui::TerminalKeys::default()
        };
        // While the theme picker's open, its selection's theme.
        let theme = self.drawing_theme().clone();
        self.screen_map = ui::draw(
            frame,
            &self.editor,
            &theme,
            &mut self.views,
            &pending,
            self.editor
                .options
                .syntax_highlighting
                .then_some(&mut self.syntax),
            &ui::KeyHints {
                splash,
                find: find_keys,
                terminal: terminal_keys,
                input: input_keys,
                hover_open: self.editor.hover().and_then(|_| {
                    self.keymap
                        .hint_keys(self.editor.mode(), "hover_open")
                        .map(|keys| ui::key_label(&keys, cfg!(target_os = "macos")))
                }),
            },
        );
    }

    /// The splash screen's menu, with the keys actually bound (so a
    /// rebinding shows up), leaving out commands that aren't bound.
    fn splash_entries(&self) -> Vec<ui::SplashEntry> {
        let bound = |command: &str| {
            self.keymap
                .keys_for(self.home_mode(), command)
                .map(|keys| keys.iter().map(ToString::to_string).collect::<String>())
        };
        let entry = |keys: Option<String>, description| {
            keys.map(|keys| ui::SplashEntry { keys, description })
        };
        [
            entry(Some(":e <file>".into()), "open a file"),
            entry(bound("file_picker"), "find a file"),
            entry(bound("command_palette"), "browse commands"),
            entry(bound("insert_mode"), "start writing"),
            entry(Some(":q".into()), "quit"),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// The keymap for the current mode: with a popup's or a sidebar
    /// view's own keys while it has focus.
    fn mode_keymap(&self) -> &Keymap {
        match (&self.popup_keymap, self.editor.mode()) {
            (Some(overlay), Mode::Popup | Mode::Sidebar) => overlay,
            _ => &self.keymap,
        }
    }

    /// After a key: a popup it opened, or a sidebar view it showed, gets its
    /// keys bound (in a copy of the keymap); a popup without focus from
    /// before goes.
    fn after_popup_key(&mut self) {
        let popup_opened = self.editor.take_popup_keys_changed();
        let view_changed = self.editor.take_view_keys_changed();
        if !popup_opened {
            self.editor.end_popup_unless_new(true);
        }
        if popup_opened || view_changed {
            self.bind_popup_keys();
        }
    }

    /// After background results (which can open a popup, as
    /// `:plugin_update` does): binds the new popup's or view's keys, so the
    /// first key typed in it works.
    fn after_background_popup(&mut self) {
        let popup_opened = self.editor.take_popup_keys_changed();
        let view_changed = self.editor.take_view_keys_changed();
        if popup_opened || view_changed {
            self.bind_popup_keys();
        }
    }

    /// The keymap with the open popup's and the shown view's own keys.
    fn bind_popup_keys(&mut self) {
        let popup_keys = self.editor.popup().map_or(&[][..], |p| p.keys.as_slice());
        let view_keys = self.editor.plugin_view_keys();
        self.popup_keymap = (!popup_keys.is_empty() || !view_keys.is_empty()).then(|| {
            let mut keymap = self.keymap.clone();
            for (mode, keys) in [(Mode::Popup, popup_keys), (Mode::Sidebar, &view_keys)] {
                for (notation, command) in keys {
                    // Checked when the plugin made them.
                    if let Ok(keys) = crate::input::parse_keys(notation) {
                        keymap.bind(mode, &keys, command.clone());
                    }
                }
            }
            keymap
        });
    }

    /// When the key timeout should end the sequence being typed, if any.
    fn key_deadline(&self) -> Option<Instant> {
        let millis = self.editor.options.key_timeout;
        (millis > 0 && self.input.has_pending_keys())
            .then(|| Instant::now() + Duration::from_millis(millis))
    }

    /// Handles one key press. Public so tests can drive the app directly.
    pub fn handle_key(&mut self, key: KeyPress) {
        // Keys pressed for the keybinding editor are taken as they come,
        // bound or not (Alt ones too).
        if self.editor.mode() == Mode::Keybindings && self.editor.keybindings_recording() {
            self.editor.clear_message();
            self.editor.keybindings_field_key(key);
            self.apply_key_edits();
            return;
        }
        let key = self.as_legacy(key);
        if let Some([esc, key]) = self.split_alt(key) {
            self.handle_key(esc);
            self.handle_key(key);
            return;
        }
        self.record_macro_key(key);
        // Never the terminal panel's keys: what's typed there (a password
        // at a sudo prompt) mustn't end up on disk. (Debug builds only.)
        if self.editor.mode() != Mode::Terminal {
            crate::log::note_input(|| key.to_string());
        }
        if self.replaying {
            self.process_key(key);
            return;
        }
        self.tracked(&[key], |app| app.process_key(key));
    }

    /// The key timeout passed with a key sequence half typed (see
    /// [`InputHandler::timeout`]). Public so tests can trigger it.
    /// It's recorded as a `<Timeout>` key, so `.` and macros end the
    /// sequence at the same point.
    pub fn handle_key_timeout(&mut self) {
        if self.input.has_pending_keys() {
            self.handle_key(KeyPress::plain(KeyCode::Timeout));
        }
    }

    /// Ends the half-typed sequence, for a `<Timeout>` key.
    fn end_pending_keys(&mut self) {
        let mode = self.editor.mode();
        let keymap = match (&self.popup_keymap, mode) {
            (Some(overlay), Mode::Popup | Mode::Sidebar) => overlay,
            _ => &self.keymap,
        };
        let outcomes = self.input.timeout(mode, keymap);
        self.apply_outcomes(outcomes);
        self.after_popup_key();
    }

    /// With the kitty keyboard protocol, `<C-[>`, `<C-i>` and `<C-m>` arrive
    /// as themselves rather than as `<Esc>`, `<Tab>` and `<CR>`. `<C-[>` is
    /// always `<Esc>` (Vim users press it for that); the others act as Tab
    /// and Enter unless a binding in the current mode uses them, so binding
    /// `<C-i>` is how to get it apart from Tab.
    fn as_legacy(&self, key: KeyPress) -> KeyPress {
        match key.legacy_equivalent() {
            Some(legacy)
                if key.code == KeyCode::Char('[')
                    || !self.mode_keymap().uses(self.editor.mode(), key) =>
            {
                legacy
            }
            _ => key,
        }
    }

    /// Terminals send Alt+x as Esc then x, so Esc quickly followed by a key
    /// (`<Esc>` then `j`, typed fast or pasted) arrives as Alt+j. Like
    /// Neovim, an Alt key with no binding in this mode is taken as Esc
    /// followed by the key.
    fn split_alt(&self, key: KeyPress) -> Option<[KeyPress; 2]> {
        if !key.modifiers.alt
            || self.mode_keymap().lookup(self.editor.mode(), &[key]) != Lookup::NoMatch
        {
            return None;
        }
        let mut modifiers = key.modifiers;
        modifiers.alt = false;
        Some([
            KeyPress::plain(KeyCode::Esc),
            KeyPress::new(key.code, modifiers),
        ])
    }

    fn edit_stamp(&self) -> EditStamp {
        EditStamp {
            document: self.editor.document.id(),
            edits: self.editor.document.edit_count(),
        }
    }

    /// Runs `handle`, recording keys for `.` and firing change events.
    fn tracked(&mut self, keys: &[KeyPress], handle: impl FnOnce(&mut Self)) {
        let before = self.edit_stamp();

        // Record each sequence from idle to idle, for `.`.
        if self.is_idle() {
            self.changes.begin(before);
        }
        if !keys.is_empty() && self.input.is_idle() && self.replayed_block.is_none() {
            self.changes.mark_binding_start();
        }
        for &key in keys {
            self.changes.push(key);
        }
        // Counts are marked so `.` with a count can replace them all. Only
        // normal-mode counts (not a visual selection's motion counts).
        let counts_count = matches!(self.editor.mode(), Mode::Normal | Mode::OperatorPending);
        handle(self);
        if !keys.is_empty() && counts_count && self.input.took_count() {
            self.changes.mark_count();
        }
        if let Some(shape) = self.editor.take_visual_shape() {
            self.changes.note_visual(shape);
        }
        if let Some(completed) = self.editor.take_completed() {
            self.changes.note_completed(completed);
        }
        // `:` commands and picker choices aren't repeated by `.`; a search
        // is, as an operator's motion (`d/foo<CR>`).
        let at_colon_prompt =
            self.editor.mode() == Mode::Command && !self.editor.command_line.prompt().is_search();
        if at_colon_prompt
            || matches!(
                self.editor.mode(),
                Mode::Picker
                    | Mode::Find
                    | Mode::Terminal
                    | Mode::Popup
                    | Mode::Input
                    | Mode::Git
                    | Mode::Agent
            )
        {
            self.changes.note_command_line();
        }
        if self.is_idle() {
            self.changes.finish(self.edit_stamp());
        }

        if self.edit_stamp().edited_since(before) {
            self.editor.emit(events::Event::BufferChanged);
        }
        self.editor.update_splash();
        self.dispatch_events();
    }

    /// Runs hooks for the events queued while handling a key. Hooks can
    /// queue more events, so this repeats, up to a limit that stops two
    /// hooks from triggering each other forever.
    fn dispatch_events(&mut self) {
        const MAX_ROUNDS: usize = 8;
        for _ in 0..MAX_ROUNDS {
            let events = self.editor.take_events();
            if events.is_empty() {
                return;
            }
            // Git first, for the round's events together (one `git
            // status`, however many files a `:wa` saved), so the hooks and
            // plugins below see it read again as before.
            self.editor.git_saw(&events);
            for event in events {
                self.editor.plugin_views_saw(event.kind());
                self.editor.plugin_saw(&event);
                if let Err(error) = self.commands.fire(&event, &mut self.editor) {
                    self.editor.set_message(Message::error(error));
                }
            }
            // A hook's edits form their own undo step.
            self.editor.finish_command();
            // Work the events asked for (fetching the plugin directory to
            // offer a language pack), and a popup they opened.
            self.start_background_requests();
            self.after_background_popup();
        }
        if !self.editor.take_events().is_empty() {
            self.editor.set_message(Message::error(format!(
                "Hooks kept triggering each other; stopped after {MAX_ROUNDS} rounds"
            )));
        }
    }

    /// Normal mode with nothing typed but not yet run: the boundary between
    /// one command sequence and the next.
    fn is_idle(&self) -> bool {
        self.editor.mode() == Mode::Normal && self.input.is_idle() && self.replayed_block.is_none()
    }

    fn process_key(&mut self, key: KeyPress) {
        // A replayed paste or completion: collect it, then put it in.
        if let Some(block) = &mut self.replayed_block {
            match block {
                _ if key.code == KeyCode::PasteEnd => self.finish_open_paste(),
                ReplayedBlock::Paste(text) => text.extend(key.as_pasted()),
                ReplayedBlock::Completion(keys) => keys.push(key),
            }
            return;
        }
        match key.code {
            KeyCode::PasteStart => {
                self.input.reset();
                self.replayed_block = Some(ReplayedBlock::Paste(String::new()));
                return;
            }
            KeyCode::Completed => {
                self.input.reset();
                self.replayed_block = Some(ReplayedBlock::Completion(Vec::new()));
                return;
            }
            KeyCode::PasteEnd => return,
            KeyCode::Timeout => {
                self.end_pending_keys();
                return;
            }
            _ => {}
        }
        // Typing in the settings editor's search box or a value's field.
        if self.editor.mode() == Mode::Settings && self.editor.settings_field_key(key) {
            return;
        }
        if self.editor.mode() == Mode::Keybindings && self.editor.keybindings_field_key(key) {
            return;
        }
        // Typing in the file tree's filter.
        if self.editor.tree_filter_key(key) {
            return;
        }
        self.editor.note_key_for_completion();
        self.editor.note_key_for_hover();
        // A key before the pointer's hover showed: not after it, then.
        self.hover_wait = None;
        let mode = self.editor.mode();
        // A popup's own keys are in a copy of the keymap made for it.
        let keymap = match (&self.popup_keymap, mode) {
            (Some(overlay), Mode::Popup | Mode::Sidebar) => overlay,
            _ => &self.keymap,
        };
        let outcomes = self.input.handle(key, mode, keymap);
        self.apply_outcomes(outcomes);
        self.follow_quick_open();
        self.after_popup_key();
        self.editor.end_completion_unless_used();
        self.editor.snippet_after_key();
        // Half a sequence (the `g` of `gK`, `Ctrl+K` of a chord) leaves
        // the hover for what the whole one does.
        if self.input.has_pending_keys() {
            self.editor.keep_hover();
        }
        self.editor.end_hover_unless_used();
        self.editor.search_symbols_after_key();
    }

    fn apply_outcomes(&mut self, outcomes: Vec<Outcome>) {
        for outcome in outcomes {
            match outcome {
                Outcome::Execute {
                    command,
                    count,
                    register,
                    char_arg: None,
                } if self.commands.takes_char(&command) => {
                    // `f`, `t`, `r`...: the next key is the argument.
                    self.input.hold_last_sequence();
                    self.input.await_char(command, count, register);
                }
                Outcome::Execute {
                    command,
                    count,
                    register,
                    char_arg,
                } => {
                    let keys = if self.commands.takes_keys(&command) {
                        vec![self.input.last_keys()]
                    } else {
                        Vec::new()
                    };
                    let invocation = Invocation {
                        count,
                        register,
                        char_arg,
                        args: &keys,
                        ..Invocation::default()
                    };
                    self.execute(&command, invocation);
                }
                // VS Code's keys, typing over the terminal's selection: the
                // shell's again, and it gets the key.
                Outcome::InsertChar(c)
                    if self.editor.in_scrollback() && self.editor.mode() == Mode::Visual =>
                {
                    let key = crate::input::KeyPress::plain(crate::input::KeyCode::Char(c));
                    self.editor.scrollback_type(key);
                }
                Outcome::InsertChar(c) if self.editor.has_extra_cursors() => {
                    let _ = self.editor.for_each_cursor(|editor| {
                        editor.insert_text_char(c);
                        Ok(())
                    });
                }
                Outcome::InsertChar(c) => {
                    self.editor.insert_text_char(c);
                    // Typed into a view (a hover in a split): say why not.
                    if let Some(refused) = self.editor.refused_edit() {
                        self.editor.set_message(Message::error(refused));
                    }
                }
                Outcome::PassThrough(keys) => self.editor.terminal_keys(&keys),
                // Like Vim, an invalid key after an operator cancels it.
                Outcome::Unbound if self.editor.mode() == Mode::OperatorPending => {
                    self.editor.set_mode(Mode::Normal);
                }
                Outcome::Pending | Outcome::Unbound => {}
            }
        }
        // Typing can ask for work too (the Search view searches as you type).
        self.start_background_requests();

        // A `:s///c` question answered with a key that isn't a character
        // (`<Esc>`) ends the session.
        if self.editor.is_confirming() && !self.input.is_awaiting_char() {
            self.editor.cancel_confirm();
            self.editor.finish_command();
        }

        // Keep e.g. `d` or `df` on display while waiting for the rest.
        if self.editor.mode() != Mode::OperatorPending && !self.input.is_awaiting_char() {
            self.input.release_held();
        }
    }

    /// Runs `command`: at each cursor, if there are several and it's one
    /// that edits or moves (`multi_cursor::PER_CURSOR`); else once, the
    /// extra cursors going if it moved the cursor or changed the text.
    fn execute_at_cursors(&mut self, command: &str, invocation: Invocation) -> Result<(), String> {
        use crate::editor::multi_cursor::{KEEPS_CURSORS, PER_CURSOR};
        if !self.editor.has_extra_cursors() {
            return self.commands.execute(command, &mut self.editor, invocation);
        }
        match command {
            "copy" => return self.editor.copy_at_cursors(false),
            "cut" => return self.editor.copy_at_cursors(true),
            _ => {}
        }
        if PER_CURSOR.contains(&command) {
            let commands = &self.commands;
            return self
                .editor
                .for_each_cursor(|editor| commands.execute(command, editor, invocation));
        }
        let before = (
            self.editor.document.id(),
            self.editor.document.buffer().edit_seq(),
            self.editor.document.cursor(),
        );
        let result = self.commands.execute(command, &mut self.editor, invocation);
        let after = (
            self.editor.document.id(),
            self.editor.document.buffer().edit_seq(),
            self.editor.document.cursor(),
        );
        if before != after && !KEEPS_CURSORS.contains(&command) {
            self.editor.clear_extra_cursors();
        }
        result
    }

    /// Runs a named command, reporting failures on the message line.
    pub fn execute(&mut self, command: &str, invocation: Invocation) {
        crate::log::note_input(|| format!("({command})"));
        self.editor.clear_message();
        // With VS Code's keys there's no leaving insert mode to end an undo
        // step: commands other than typing's end one, before and after.
        let typing = matches!(
            command,
            "delete_left"
                | "delete_right"
                | "accept_or_newline"
                | "insert_newline"
                | "indent_or_tab"
                | "insert_tab"
        );
        let grouping = self.editor.modeless() && !typing;
        if grouping && self.editor.mode() == Mode::Insert {
            self.editor.document.commit();
        }
        if let Err(error) = self.execute_at_cursors(command, invocation) {
            self.editor.set_message(Message::error(error));
            self.note_command_failure();
        }
        if grouping && self.editor.mode() == Mode::Insert {
            self.editor.document.commit();
        }
        self.follow_keymap_option();
        self.follow_theme_option();
        if self.editor.take_theme_picker_request() {
            self.theme_picker();
        }
        if let Some(query) = self.editor.take_keybindings_request() {
            let rows = self.binding_rows();
            let query = (!query.is_empty()).then_some(query.as_str());
            self.editor.keybindings_show(rows, query.or(Some("")));
        }
        self.apply_key_edits();
        if let Some(error) = self.editor.registers.take_clipboard_error() {
            self.editor.set_message(Message::error(error));
        }
        if self.editor.mode() == Mode::OperatorPending {
            self.input.hold_last_sequence();
        }
        self.editor.finish_command();

        // A command that wants the next key (`q` before a register).
        if let Some(command) = self.editor.take_char_request() {
            self.input.hold_last_sequence();
            self.input.await_char(command, None, None);
        }
        if let Some(request) = self.editor.take_repeat_request() {
            self.repeat_last_change(request.count);
        }
        if let Some(request) = self.editor.take_macro_request() {
            self.handle_macro_request(request);
        }
        self.start_background_requests();
        let runs = self.editor.take_normal_queue();
        if !runs.is_empty() {
            self.run_normal(runs);
        }
    }

    /// `.`: feeds the last change's keys back in.
    fn repeat_last_change(&mut self, count: Option<usize>) {
        let Some(change) = self.changes.last_change_mut() else {
            return;
        };
        let pastes = matches!(
            self.keymap.lookup(Mode::Normal, &change.body()),
            Lookup::Command("paste_after" | "paste_before")
        );
        if pastes {
            change.advance_numbered_register();
        }
        // As in Vim, a count given to `.` becomes the change's count, so a
        // later `.` without one uses it too. A visual change has no count
        // of its own (its size is the selection's), so it ignores one.
        let visual = change.visual();
        if let Some(count) = count
            && visual.is_none()
        {
            change.set_count(count);
        }
        let keys = change.keys(None);
        if let Some(shape) = visual {
            self.editor.select_shape(shape);
        }
        self.changes.note_replay();
        self.replaying = true;
        for key in keys {
            self.process_key(key);
        }
        self.finish_open_paste();
        self.replaying = false;
    }
}

/// The built-in commands with the config's hooks, and the hooks' commands
/// that don't exist (`name (event)`).
fn base_commands(hooks: &HashMap<EventKind, Vec<String>>) -> (CommandRegistry, Vec<String>) {
    let mut commands = CommandRegistry::with_builtins();
    let mut unknown = Vec::new();
    for (kind, hook_commands) in hooks {
        for name in hook_commands {
            if !commands.contains(name) {
                unknown.push(format!("{name} ({})", kind.id()));
            }
        }
        commands.on_run_commands(*kind, hook_commands.clone());
    }
    (commands, unknown)
}
