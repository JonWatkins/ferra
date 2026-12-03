<p align="center">
  <img src="docs/logo.svg" alt="ferra" width="460">
</p>

<p align="center">
  A terminal text editor written in Rust, inspired by Vim, Helix, Emacs
  and VS Code: VS Code's keys, or Vim's modes.
</p>

> [!WARNING]
> **ferra is in early development.** It changes quickly, has rough edges,
> and its keys, configuration and plugin API may change between versions.
> It isn't ready to be anyone's main editor yet.

## Features

- **VS Code's keys or Vim's:** without modes as in VS Code (Ctrl+S,
  Shift and the arrows to select, Ctrl+C and Ctrl+V), the default; or
  modal editing Vim-style: motions, operators, text objects, visual and
  block selections, registers, macros, marks, `.` to repeat, `:s` with
  ranges, folding. Switch with `keymap` in the settings editor.
- **Language servers:** diagnostics, completion, hover, go to definition
  and references, rename, code actions, formatting, signature help,
  symbols and inlay hints.
- **Syntax highlighting and indentation** with tree-sitter. Markdown,
  TOML, JSON, YAML and Bash are built in; Rust, Python, JavaScript and
  TypeScript, Go, C and C++, HTML, CSS, Ruby, Java, Lua, Zig and more are
  language packs, offered when you open one of their files.
- **An interface like VS Code's:** a sidebar with the file tree, a find and
  replace box, a terminal panel, pickers for files and commands, split
  windows, and the mouse.
- **Git:** changes in the gutter, Source Control in the sidebar, a
  full-screen git view (stage hunks or single lines, commit, switch and merge
  branches, push and pull, a file's history and blame), merge conflicts
  resolved in the editor, and blame for the cursor's line.
- **Lua plugins:** commands, keys, hooks, status line items, popups,
  sidebar views, pickers, input boxes and decorations.
- **Configurable:** every key, option and colour, in one TOML file.

## Install

Prebuilt binaries for macOS (Apple Silicon and Intel) and Linux (x86_64
and arm64, any distro with glibc 2.28 or newer) are on the
[releases page](https://github.com/JonWatkins/ferra/releases). This script
picks the one for your machine, checks it, and puts it in `~/.local/bin`:

```sh
curl -fsSL https://raw.githubusercontent.com/JonWatkins/ferra/main/install.sh | sh
```

Run it again to update. To pick a release or a folder, end the line with
`| sh -s -- --version v0.1.1 --dir ~/bin` instead. To install
by hand, unpack the archive and put `ferra` on your `PATH`; on macOS, a
binary downloaded with a browser is quarantined, and
`xattr -d com.apple.quarantine ferra` clears it.

To build from source you need [Rust](https://www.rust-lang.org/tools/install)
(`rustup` picks up the version pinned in `rust-toolchain.toml`):

```sh
git clone https://github.com/JonWatkins/ferra.git
cd ferra
cargo install --path .
```

Then `ferra notes.md` opens a file, and `ferra` on its own shows a splash
screen with ways to begin. Language features need the language's server
installed (`rust-analyzer`, `pyright`...; `:lsp` shows what's found), and
the git features need `git`.

## Getting started

| Keys | |
|------|---|
| `i`, `<Esc>` | Start typing, and stop |
| `:w`, `:q`, `ZZ` | Save, quit, save and quit |
| `u`, `<C-r>` | Undo, redo |
| `<Space>f`, `<Space>b` | Find a file, switch buffer |
| `<Space>p` | Every command, to search and run |
| `<Space>e` | The sidebar: files, Git, plugins' views |
| `<Space>/`, `<Space>h` | Find, find and replace |
| `<Space>t` | The terminal panel |
| `<Space>g`, `<Space>l`, `<Space>B` | The git view, the file's history, its blame |
| `K`, `gd`, `<Space>a` | Hover, go to definition, code actions |

`<Space>` is the leader; everything else is in the [user guide](docs/GUIDE.md).

## Configuration

Put your settings in `~/.config/ferra/config.toml`. They're laid over
[the defaults](src/config/default.toml), which list every option, so you
only write what you change:

```toml
[editor]
tab-width = 2
line-numbers = "absolute"   # or "relative", "none"
wrap = false                # scroll long lines sideways

[keys.insert]
"jk" = "normal_mode"
```

## Plugins

Lua files in `~/.config/ferra/plugins/` add commands, keys, hooks and
interface. For example:

```lua
editor.command("hello", "Say hello", function(ctx)
  ctx:message("Hello from " .. (ctx:path() or "a new buffer"))
end)
editor.map("normal", "<Space>H", "hello")
```

See [examples/plugins](examples/plugins) and the guide's
[Lua plugins](docs/GUIDE.md#lua-plugins) section.

Plugins others have published install from inside ferra:
`:plugin_browse` picks one from the
[plugin directory](https://github.com/JonWatkins/ferra-plugins),
`:plugin_install owner/repo` clones any GitHub repository (after asking:
plugins run with your permissions), `:plugin_update` shows new commits and
updates, `:plugin_reload` loads plugins again after a change,
`:plugin_list` shows what's installed and `:plugin_remove name` removes
one. See
[Installing plugins](docs/GUIDE.md#installing-plugins).

## Documentation

- [User guide](docs/GUIDE.md): every key, command and option.
- [Architecture](docs/ARCHITECTURE.md): a map of how ferra is built; the
  decisions behind it are in [docs/adr](docs/adr), and plans are
  [GitHub issues](https://github.com/JonWatkins/ferra/issues).

## Development

```sh
cargo run -- notes.md
cargo test
cargo clippy --all-targets -- -D warnings
```

CI runs formatting, clippy and the tests on Linux and macOS for every pull
request. To release, bump `version` in `Cargo.toml`, merge, then push a
matching tag (`git tag v0.2.0 && git push origin v0.2.0`): the release
workflow builds every platform and publishes the GitHub release.
