//! Reading a popup from Lua (`ctx:popup{...}`), checked so a mistake is the
//! plugin's error, not a popup that half works.
//!
//! ```lua
//! ctx:popup({
//!   name = "todos",                 -- for the plugin's commands
//!   title = "TODOs",
//!   lines = {
//!     "plain text",
//!     { { "bold part", "ui.popup.title" }, { " then plain" } },
//!   },
//!   footer = "⏎ open  q close",
//!   position = "center",            -- or "cursor", "top-right"
//!   width = 60, height = 12,        -- optional: else it fits its lines
//!   select = true,                  -- a list with a selected line
//!   selected = 1,
//!   focus = true,                   -- false: shown until the next key
//!   keys = {                        -- a command's name, or a function
//!     ["<CR>"] = "todos_open",
//!     ["d"] = function(ctx) ... end,
//!   },
//!   on_close = "todos_closed",      -- run when q / <Esc> closes it
//! })
//! ```
//!
//! `ctx:popup{...}` (`plugins/popup.rs`) reads a Lua table into an
//! `editor::popup::Popup`: styled lines (spans with a theme scope), title,
//! footer, position, size, whether it's a list, whether it takes focus, its own
//! keys and an `on_close` command. Everything is checked as it's read (key
//! notation, that each command exists), so a mistake is the plugin's error
//! rather than a popup that half works. The popup's keys run commands, so
//! they go through the registry like any key: undo, hooks, errors and `ctx`
//! work with no special cases, and the editor holds no Lua state. A key that's
//! a Lua function is bound to one command, `plugin_popup_key` (`KEY_FUNCTION`),
//! and the function stays in Lua: `ctx:popup` keeps the popup's functions in
//! the Lua registry by the keys that run them, written as typed (`<cr>` is
//! `<CR>`), replacing the last popup's. The command is `takes_keys`, so the
//! app passes it the keys that ran it, and it calls that one with an ordinary
//! `ctx` (`ctx.args[1]` is the keys). No popup open, or keys without a
//! function, and it does nothing.
//!
//! A popup with focus is `Mode::Popup`. When one opens, the app makes a copy of
//! the keymap with the popup's keys bound in that mode (`App::popup_keymap`)
//! and uses it while the mode lasts; `[keys.popup]` has the moving and closing
//! commands (`commands/builtin/popup.rs`). `popup_close` runs the popup's
//! `on_close` through `cx.registry`; `ctx:popup_close()` from the plugin
//! doesn't, so a plugin closing its own popup can't loop. A popup without focus
//! is dropped after the next key that didn't open it, like the hover.
//! `ui/popup.rs` sizes it to its lines (within the windows' area), places it
//! centred, by the cursor or at the top right of the active window, scrolls it
//! to keep the selection in view, and shows where it's at in the bottom border.

use mlua::{Function, Table, Value};

use crate::commands::CommandRegistry;
use crate::editor::popup::{Popup, PopupLine, PopupPosition, PopupSpan};
use crate::input::parse_keys;

/// The command a popup's key that's a Lua function is bound to: the plugin
/// host keeps the functions (`PluginHost::install`), by the keys that run
/// them.
pub const KEY_FUNCTION: &str = "plugin_popup_key";

/// A popup's keys that are Lua functions, by their keys in key notation.
pub type KeyFunctions = Vec<(String, Function)>;

/// A popup from its Lua table, and its keys that are Lua functions.
pub fn from_table(
    table: &Table,
    registry: &CommandRegistry,
) -> Result<(Popup, KeyFunctions), String> {
    let field = |name: &str| -> Result<Value, String> {
        table
            .get::<Value>(name)
            .map_err(|e| format!("popup.{name}: {e}"))
    };
    let string = |name: &str| -> Result<Option<String>, String> {
        match field(name)? {
            Value::Nil => Ok(None),
            Value::String(s) => Ok(Some(s.to_string_lossy())),
            Value::Integer(i) => Ok(Some(i.to_string())),
            other => Err(format!(
                "popup.{name} should be a string, not {}",
                other.type_name()
            )),
        }
    };
    let number = |name: &str| -> Result<Option<i64>, String> {
        match field(name)? {
            Value::Nil => Ok(None),
            Value::Integer(i) => Ok(Some(i)),
            Value::Number(n) if n.fract() == 0.0 => Ok(Some(n as i64)),
            other => Err(format!(
                "popup.{name} should be a whole number, not {}",
                other.type_name()
            )),
        }
    };
    let flag = |name: &str, default: bool| -> Result<bool, String> {
        match field(name)? {
            Value::Nil => Ok(default),
            Value::Boolean(b) => Ok(b),
            other => Err(format!(
                "popup.{name} should be true or false, not {}",
                other.type_name()
            )),
        }
    };
    let size = |name: &str| -> Result<Option<u16>, String> {
        number(name)?
            .map(|n| {
                u16::try_from(n)
                    .ok()
                    .filter(|&n| n >= 3)
                    .ok_or(format!("popup.{name} should be 3 or more"))
            })
            .transpose()
    };

    let mut keys = Vec::new();
    let mut functions = Vec::new();
    if let Value::Table(map) = field("keys")? {
        let usage = "popup.keys: key = \"command name\" or function pairs";
        for pair in map.pairs::<String, Value>() {
            let (notation, value) = pair.map_err(|e| format!("{usage} ({e})"))?;
            let parsed = parse_keys(&notation).map_err(|e| format!("popup.keys: {e}"))?;
            match value {
                Value::String(command) => {
                    let command = command.to_string_lossy();
                    check_command(registry, &command, "popup.keys")?;
                    keys.push((notation, command));
                }
                Value::Function(function) => {
                    // Found again by the keys as typed, so `<cr>` is `<CR>`.
                    let typed: String = parsed.iter().map(ToString::to_string).collect();
                    functions.push((typed, function));
                    keys.push((notation, KEY_FUNCTION.to_string()));
                }
                other => return Err(format!("{usage}, not {}", other.type_name())),
            }
        }
        keys.sort();
    }
    let on_close = string("on_close")?;
    if let Some(command) = &on_close {
        check_command(registry, command, "popup.on_close")?;
    }
    let position = match string("position")? {
        Some(name) => PopupPosition::parse(&name)?,
        None => PopupPosition::default(),
    };

    let mut popup = Popup {
        name: string("name")?.unwrap_or_else(|| "popup".into()),
        title: string("title")?.unwrap_or_default(),
        lines: lines(&field("lines")?)?,
        footer: string("footer")?.unwrap_or_default(),
        position,
        width: size("width")?,
        height: size("height")?,
        select: flag("select", false)?,
        focus: flag("focus", true)?,
        keys,
        on_close,
        ..Popup::default()
    };
    if let Some(selected) = number("selected")? {
        popup.select((selected.max(1) - 1) as usize);
    }
    Ok((popup, functions))
}

fn check_command(registry: &CommandRegistry, command: &str, what: &str) -> Result<(), String> {
    if registry.contains(command) {
        Ok(())
    } else {
        Err(format!("{what}: no command named {command}"))
    }
}

/// `lines`: a list of strings, or of lists of spans (`{ text, style }` or
/// `{ text = ..., style = ... }`).
pub fn lines(value: &Value) -> Result<Vec<PopupLine>, String> {
    let list = match value {
        Value::Nil => return Ok(Vec::new()),
        Value::Table(list) => list,
        other => {
            return Err(format!(
                "popup.lines should be a list, not {}",
                other.type_name()
            ));
        }
    };
    let mut lines = Vec::new();
    for (i, item) in list.sequence_values::<Value>().enumerate() {
        let item = item.map_err(|e| e.to_string())?;
        let at = || format!("popup.lines[{}]", i + 1);
        let line = match item {
            Value::String(s) => vec![PopupSpan {
                text: s.to_string_lossy(),
                style: None,
            }],
            Value::Table(spans) => {
                let mut line = Vec::new();
                for span in spans.sequence_values::<Value>() {
                    let Value::Table(span) = span.map_err(|e| e.to_string())? else {
                        return Err(format!("{}: each span is {{ text, style }}", at()));
                    };
                    let text: Option<String> = span
                        .get::<Option<String>>("text")
                        .ok()
                        .flatten()
                        .or_else(|| span.get::<Option<String>>(1).ok().flatten());
                    let style: Option<String> = span
                        .get::<Option<String>>("style")
                        .ok()
                        .flatten()
                        .or_else(|| span.get::<Option<String>>(2).ok().flatten());
                    let text = text.ok_or_else(|| format!("{}: a span without text", at()))?;
                    line.push(PopupSpan { text, style });
                }
                line
            }
            other => {
                return Err(format!(
                    "{}: a string or a list of spans, not {}",
                    at(),
                    other.type_name()
                ));
            }
        };
        // A line's own line breaks start new lines.
        let mut current: PopupLine = Vec::new();
        for span in line {
            let mut parts = span.text.split('\n').peekable();
            while let Some(part) = parts.next() {
                if !part.is_empty() {
                    current.push(PopupSpan {
                        text: part.replace('\t', "    "),
                        style: span.style.clone(),
                    });
                }
                if parts.peek().is_some() {
                    lines.push(std::mem::take(&mut current));
                }
            }
        }
        lines.push(current);
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn popup(lua_table: &str) -> Result<Popup, String> {
        let lua = mlua::Lua::new();
        let table: Table = lua.load(lua_table).eval().unwrap();
        let mut registry = CommandRegistry::new();
        registry.register("open_it", "", |_| Ok(()));
        from_table(&table, &registry).map(|(popup, _)| popup)
    }

    #[test]
    fn reads_a_popup() {
        let p = popup(
            r#"{ name = "todos", title = "TODOs", lines = { "a\tb", { { "x", "keyword" }, { text = "y" } }, "two\nlines" },
                 position = "cursor", select = true, selected = 2, keys = { ["<CR>"] = "open_it" }, on_close = "open_it" }"#,
        )
        .unwrap();
        assert_eq!(p.name, "todos");
        assert_eq!(p.position, PopupPosition::Cursor);
        assert_eq!(p.lines.len(), 4);
        assert_eq!(p.lines[0][0].text, "a    b");
        assert_eq!(p.lines[1][0].style.as_deref(), Some("keyword"));
        assert_eq!(p.lines[1][1].text, "y");
        assert_eq!(p.lines[3][0].text, "lines");
        assert_eq!(p.selected(), Some(1));
        assert!(p.focus, "by default");
        assert_eq!(p.keys, [("<CR>".to_string(), "open_it".to_string())]);
    }

    #[test]
    fn a_key_can_be_a_function() {
        let lua = mlua::Lua::new();
        let table: Table = lua
            .load(r#"{ keys = { ["<cr>"] = function() end, ["x"] = "open_it" } }"#)
            .eval()
            .unwrap();
        let mut registry = CommandRegistry::new();
        registry.register("open_it", "", |_| Ok(()));
        let (p, functions) = from_table(&table, &registry).unwrap();
        assert_eq!(
            p.keys,
            [
                ("<cr>".to_string(), KEY_FUNCTION.to_string()),
                ("x".to_string(), "open_it".to_string())
            ]
        );
        let typed: Vec<_> = functions.iter().map(|(keys, _)| keys.as_str()).collect();
        assert_eq!(typed, ["<CR>"], "found by the keys as typed");
    }

    #[test]
    fn mistakes_are_errors() {
        let error = |table| popup(table).unwrap_err();
        assert_eq!(
            error(r#"{ keys = { ["<CR>"] = "nope" } }"#),
            "popup.keys: no command named nope"
        );
        assert!(error(r#"{ keys = { ["<Bad>"] = "open_it" } }"#).starts_with("popup.keys:"));
        assert!(error(r#"{ keys = { x = 3 } }"#).contains("or function pairs, not integer"));
        assert!(error(r#"{ position = "middle" }"#).contains("Unknown popup position"));
        assert!(error(r#"{ lines = { 3 } }"#).contains("popup.lines[1]"));
        assert!(error(r#"{ width = 1 }"#).contains("3 or more"));
        assert!(error(r#"{ focus = "yes" }"#).contains("true or false"));
    }
}
