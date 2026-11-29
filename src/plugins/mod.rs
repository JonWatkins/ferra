//! Lua plugins.
//!
//! Plugins are Lua files loaded at startup: `init.lua` in the config
//! directory, then every `plugins/*.lua` in name order. They use a global
//! `editor` table to register commands, hooks, key bindings and status line
//! elements:
//!
//! ```lua
//! editor.command("hello", "Insert a greeting", function(ctx)
//!   ctx:insert("hello from Lua")
//! end)
//! editor.on("before-save", function(ctx, event) ... end)
//! editor.map("normal", "<Space>h", "hello")
//! editor.status("words", function(ctx) return "42 words" end)
//! ```
//!
//! Registrations made while a file loads are collected, then installed into
//! the command registry and keymap, the same ones built-in commands use. A
//! callback gets a `ctx` object (see `api.rs`) that's only valid during the
//! call, so a plugin can never hold on to the editor.
//!
//! `plugins/` embeds Lua 5.4 through `mlua`, with Lua bundled so users need
//! nothing installed. `PluginHost` owns the Lua state and sets up the global
//! `editor` table. While a file loads, `editor.command`, `editor.on` and
//! `editor.map` only record registrations, keeping each Lua function in the Lua
//! registry. `PluginHost::install` then adds them to the same `CommandRegistry`
//! and `Keymap` the built-ins use. Each plugin command or hook is an ordinary
//! Rust closure holding the Lua state and the function's registry key, so
//! plugin commands get the palette, `:` execution, key binding, undo, `.` and
//! hooks with no special cases.
//!
//! `editor.status(name, fn)` registers a status line function for a
//! `plugin:<name>` element (`StatusElement::Plugin`, parsed from config
//! strings, so the names are checked: one no plugin registers is reported after
//! loading). The status line is drawn with only `&Editor`, so before each draw
//! `App::refresh_plugin_statuses` calls the functions in the layout, with an
//! ordinary `ctx`, and stores their text on the editor
//! (`Editor::set_plugin_status`); an error is shown once until it changes, and
//! the element is left empty. `ctx:option`/`ctx:set_option` go through
//! `Editor::option_value`/`Editor::set_option`, which use the same TOML-table
//! checks as `:set` (and `:setlocal` with `"local"`), converting Lua values to
//! TOML and back (tables are lists when keyed 1, 2, 3...).
//!
//! Loading order: `init.lua`, then `plugins/*.lua` by name, so later files can
//! override earlier commands and bindings. Errors are collected per file; a
//! broken file doesn't stop the rest. `main` loads plugins before opening the
//! startup files, so `opened` hooks see them.
//!
//! `:plugin_reload` doesn't unregister piece by piece: `App::reload_plugins`
//! drops the `PluginHost` (so `require`'s cache goes too), rebuilds the
//! registry from the built-ins and the config's hooks (`base_commands`), copies
//! the config's keymap back, forgets plugin status texts and sidebar views
//! (showing the same view again if it comes back), and runs `load_plugins`
//! again. Updating, restoring and `:plugin_remove` reload the same way, so
//! removed or replaced code stops running at once. Commands added from Rust
//! with `commands_mut` (tests) don't survive a reload.

mod api;
pub mod grammars;
pub mod packages;
mod popup;
mod prompts;

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use mlua::{Function, Lua, RegistryKey, Value};

use crate::commands::CommandRegistry;
use crate::editor::Mode;
use crate::editor::popup::PopupLine;
use crate::editor::sidebar_views::ViewSpec;
use crate::events::EventKind;
use crate::input::{Keymap, parse_keys};

/// What plugins asked for while loading, waiting to be installed.
#[derive(Default)]
struct Registrations {
    commands: Vec<(String, String, RegistryKey)>,
    hooks: Vec<(EventKind, String, RegistryKey)>,
    maps: Vec<(String, String, String)>,
    statuses: Vec<(String, RegistryKey)>,
    /// Sidebar views: what they are, and their `lines` functions.
    views: Vec<(ViewSpec, RegistryKey)>,
}

pub struct PluginHost {
    lua: Rc<Lua>,
    pending: Rc<RefCell<Registrations>>,
    /// The file being loaded, used to name hooks in error messages.
    current: Rc<RefCell<String>>,
    /// Status line functions (`editor.status`), by name.
    statuses: RefCell<std::collections::HashMap<String, RegistryKey>>,
    /// Sidebar views' `lines` functions, by name.
    views: RefCell<std::collections::HashMap<String, RegistryKey>>,
    /// Views installed since the app last took them (for the editor).
    new_views: RefCell<Vec<ViewSpec>>,
}

impl PluginHost {
    pub fn new() -> Result<Self, String> {
        let host = Self {
            lua: Rc::new(Lua::new()),
            pending: Rc::default(),
            current: Rc::default(),
            statuses: RefCell::default(),
            views: RefCell::default(),
            new_views: RefCell::default(),
        };
        host.install_globals().map_err(|e| api::describe(&e))?;
        Ok(host)
    }

    /// Runs a plugin's source. Its registrations are kept for `install`.
    pub fn load(&self, name: &str, source: &str) -> Result<(), String> {
        *self.current.borrow_mut() = name.to_string();
        self.lua
            .load(source)
            .set_name(format!("@{name}"))
            .exec()
            .map_err(|e| format!("{name}: {}", api::describe(&e)))
    }

    /// Loads the plugin package in `dir` (a clone with `ferra-plugin.toml`):
    /// its `lua/` folder joins the places `require` looks, then its main
    /// file runs. Returns its manifest.
    pub fn load_package(&self, dir: &Path) -> Result<packages::Manifest, String> {
        let folder = dir.file_name().map_or_else(
            || dir.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let manifest = packages::Manifest::read(dir).map_err(|e| format!("{folder}: {e}"))?;
        let name = manifest.name.clone();
        manifest.check_ferra(env!("CARGO_PKG_VERSION"))?;
        let Some(main) = manifest
            .main_file(dir)
            .map_err(|e| format!("{name}: {e}"))?
        else {
            return Ok(manifest);
        };
        let source =
            std::fs::read_to_string(dir.join(&main)).map_err(|e| format!("{name}: {main}: {e}"))?;
        self.add_require_path(&dir.join("lua"))
            .map_err(|e| format!("{name}: {}", api::describe(&e)))?;
        self.load(&format!("{name}/{main}"), &source)?;
        Ok(manifest)
    }

    /// Lets `require("x.y")` find `lua/x/y.lua` (or `lua/x/y/init.lua`)
    /// under `lua_dir`, before anywhere else.
    fn add_require_path(&self, lua_dir: &Path) -> mlua::Result<()> {
        let package: mlua::Table = self.lua.globals().get("package")?;
        let path: String = package.get("path")?;
        let dir = lua_dir.display();
        package.set("path", format!("{dir}/?.lua;{dir}/?/init.lua;{path}"))
    }

    /// Loads `init.lua` and then `plugins/*.lua` (in name order) from
    /// `config_dir`. Returns the errors, one per failing file; the other
    /// files still load.
    pub fn load_dir(&self, config_dir: &Path) -> Vec<String> {
        let mut files = Vec::new();
        let init = config_dir.join("init.lua");
        if init.is_file() {
            files.push(init);
        }
        if let Ok(entries) = std::fs::read_dir(config_dir.join("plugins")) {
            let mut plugins: Vec<_> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "lua"))
                .collect();
            plugins.sort();
            files.extend(plugins);
        }

        let mut errors = Vec::new();
        for path in files {
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            let result = std::fs::read_to_string(&path)
                .map_err(|e| format!("{name}: {e}"))
                .and_then(|source| self.load(&name, &source));
            if let Err(error) = result {
                errors.push(error);
            }
        }
        errors
    }

    /// Installs everything registered since the last call into `registry`
    /// and `keymap`. Returns problems, such as a binding to an unknown mode.
    pub fn install(&self, registry: &mut CommandRegistry, keymap: &mut Keymap) -> Vec<String> {
        let pending = std::mem::take(&mut *self.pending.borrow_mut());
        let mut errors = Vec::new();

        let lua = self.lua.clone();
        registry
            .register(
                popup::KEY_FUNCTION,
                "Popup: run the plugin's function for the key typed",
                move |cx| api::call_popup_key(&lua, cx),
            )
            .takes_keys();

        for (name, description, key) in pending.commands {
            let lua = self.lua.clone();
            let key = Rc::new(key);
            registry.register(name, description, move |cx| api::call(&lua, &key, cx, None));
        }
        for (kind, source, key) in pending.hooks {
            let lua = self.lua.clone();
            let key = Rc::new(key);
            registry.on(kind, source, move |cx, event| {
                api::call(&lua, &key, cx, Some(event))
            });
        }
        self.statuses.borrow_mut().extend(pending.statuses);
        for (spec, key) in pending.views {
            let mut ok = true;
            for (keys, command) in &spec.keys {
                if let Err(e) = parse_keys(keys) {
                    errors.push(format!(
                        "editor.view {}: invalid keys '{keys}': {e}",
                        spec.name
                    ));
                    ok = false;
                }
                if !registry.contains(command) {
                    errors.push(format!(
                        "editor.view {}: unknown command '{command}'",
                        spec.name
                    ));
                    ok = false;
                }
            }
            if ok {
                self.views.borrow_mut().insert(spec.name.clone(), key);
                self.new_views.borrow_mut().push(spec);
            }
        }
        for (mode, keys, command) in pending.maps {
            let Some(mode_value) = Mode::ALL.iter().find(|m| m.id() == mode) else {
                errors.push(format!("editor.map: unknown mode '{mode}'"));
                continue;
            };
            match parse_keys(&keys) {
                Ok(parsed) => keymap.bind(*mode_value, &parsed, command.clone()),
                Err(e) => errors.push(format!("editor.map: invalid keys '{keys}': {e}")),
            }
            if !registry.contains(&command) {
                errors.push(format!("editor.map: unknown command '{command}'"));
            }
        }
        errors
    }

    /// Whether a status line function called `name` is registered.
    pub fn has_status(&self, name: &str) -> bool {
        self.statuses.borrow().contains_key(name)
    }

    /// Calls status line function `name`: its text (`nil` is nothing).
    pub fn status(&self, name: &str, cx: &mut crate::commands::Context) -> Result<String, String> {
        let statuses = self.statuses.borrow();
        let key = statuses
            .get(name)
            .ok_or_else(|| format!("No status function {name}"))?;
        let text: Option<String> = api::call_returning(&self.lua, key, cx, None)?;
        Ok(text.unwrap_or_default())
    }

    /// Views installed since last asked, for the editor's sidebar.
    pub fn take_new_views(&self) -> Vec<ViewSpec> {
        std::mem::take(&mut *self.new_views.borrow_mut())
    }

    /// Calls sidebar view `name`'s `lines` function.
    pub fn view_lines(
        &self,
        name: &str,
        cx: &mut crate::commands::Context,
    ) -> Result<Vec<PopupLine>, String> {
        let views = self.views.borrow();
        let key = views
            .get(name)
            .ok_or_else(|| format!("No sidebar view {name}"))?;
        let value: Value = api::call_returning(&self.lua, key, cx, None)?;
        popup::lines(&value).map_err(|e| e.replace("popup.lines", "lines"))
    }

    /// The global `editor` table plugins register through.
    fn install_globals(&self) -> mlua::Result<()> {
        let lua = &self.lua;
        let editor = lua.create_table()?;
        editor.set("version", env!("CARGO_PKG_VERSION"))?;

        let pending = self.pending.clone();
        editor.set(
            "command",
            lua.create_function(
                move |lua, (name, second, third): (String, Value, Option<Function>)| {
                    // editor.command(name, fn) or editor.command(name, description, fn)
                    let (description, function) = match (second, third) {
                        (Value::Function(f), None) => (String::new(), f),
                        (Value::String(d), Some(f)) => (d.to_str()?.to_string(), f),
                        _ => {
                            return Err(mlua::Error::runtime(
                                "usage: editor.command(name, [description,] function)",
                            ));
                        }
                    };
                    let key = lua.create_registry_value(function)?;
                    pending.borrow_mut().commands.push((name, description, key));
                    Ok(())
                },
            )?,
        )?;

        let pending = self.pending.clone();
        let current = self.current.clone();
        editor.set(
            "on",
            lua.create_function(move |lua, (event, function): (String, Function)| {
                let kind: EventKind = toml::Value::String(event.clone())
                    .try_into()
                    .map_err(|_| mlua::Error::runtime(format!("unknown event '{event}'")))?;
                let key = lua.create_registry_value(function)?;
                let source = current.borrow().clone();
                pending.borrow_mut().hooks.push((kind, source, key));
                Ok(())
            })?,
        )?;

        let pending = self.pending.clone();
        editor.set(
            "map",
            lua.create_function(move |_, (mode, keys, command): (String, String, String)| {
                pending.borrow_mut().maps.push((mode, keys, command));
                Ok(())
            })?,
        )?;

        let pending = self.pending.clone();
        editor.set(
            "status",
            lua.create_function(move |lua, (name, function): (String, Function)| {
                let key = lua.create_registry_value(function)?;
                pending.borrow_mut().statuses.push((name, key));
                Ok(())
            })?,
        )?;

        // editor.view(name, { title, lines = fn, keys, refresh })
        let pending = self.pending.clone();
        editor.set(
            "view",
            lua.create_function(move |lua, (name, spec): (String, mlua::Table)| {
                let usage =
                    |what: &str| mlua::Error::runtime(format!("editor.view {name}: {what}"));
                let lines: Function = spec
                    .get::<Option<Function>>("lines")?
                    .ok_or_else(|| usage("needs a lines function"))?;
                let title = spec
                    .get::<Option<String>>("title")?
                    .unwrap_or_else(|| name.clone());
                let mut keys = Vec::new();
                if let Some(map) = spec.get::<Option<mlua::Table>>("keys")? {
                    for pair in map.pairs::<String, String>() {
                        keys.push(pair.map_err(|_| usage("keys are key = \"command\" pairs"))?);
                    }
                }
                keys.sort();
                let mut refresh = Vec::new();
                if let Some(events) = spec.get::<Option<Vec<String>>>("refresh")? {
                    for event in events {
                        let kind: EventKind = toml::Value::String(event.clone())
                            .try_into()
                            .map_err(|_| usage(&format!("unknown event '{event}'")))?;
                        refresh.push(kind);
                    }
                }
                if name == "files" {
                    return Err(usage("\"files\" is the file tree's name"));
                }
                let icon = spec.get::<Option<String>>("icon")?;
                let key = lua.create_registry_value(lines)?;
                let spec = ViewSpec {
                    name: name.clone(),
                    title,
                    keys,
                    refresh,
                    icon,
                };
                pending.borrow_mut().views.push((spec, key));
                Ok(())
            })?,
        )?;

        lua.globals().set("editor", editor)
    }
}
