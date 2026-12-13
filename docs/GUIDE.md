# ferra user guide

Everything ferra does, key by key. For a short introduction see the
[README](../README.md); for how it's built, [ARCHITECTURE.md](ARCHITECTURE.md).

## Starting

```sh
ferra notes.md   # open (or create) a file
ferra a.rs b.rs  # open several files, one buffer each
ferra            # start on the splash screen
```

Save with `Ctrl+S` and quit with `Ctrl+Q` (with Vim's keys, `:w` and
`:q`, or `ZZ` to save and quit).

Started in a folder with no files named, ferra opens what was open when
it last quit there: the files, each at its cursor, the one that was
shown, and the sidebar if it was open (`restore-session = false` turns
that off; sessions are kept in `~/.local/state/ferra/sessions/`).
Otherwise, started without a file, ferra shows a splash screen: the logo, the version
and a few ways to begin (`:e <file>`, finding a file, every command, `:q`).
The keys listed are the ones actually bound, so your own bindings show up
there. It goes away once you type, open a file or split the window.

## Keymaps: VS Code's or Vim's

`keymap` picks the keys: `"vscode"` (the default) or `"vim"`. Change it
in the settings editor (`:settings keymap`) or with `:set keymap=vim`; it
takes effect at once. Your own `[keys]` go over either. The keys every
keymap shares (the sidebar, pickers, the find box, the git view...) are in
[default.toml](../src/config/default.toml), each keymap's editing keys in
[keymaps/vscode.toml](../src/config/keymaps/vscode.toml) and
[keymaps/vim.toml](../src/config/keymaps/vim.toml).

### VS Code's keys

There are no modes: you're always typing. Shift and a move selects (the
selection ends before the cursor, as in VS Code), and typing, `Backspace`
or a paste replaces a selection. `Esc` drops the selection, completion and
search highlights. Undo takes a word at a time, and any command (a move,
a paste) ends an undo step.

With **multiple cursors**, typing, deleting, moving and selecting happen at
each; copying gives a line per cursor, and pasting that at as many cursors
gives each its own (a paste of as many lines as cursors, too). The real
cursor is the newest; the others are a bar past a line's end (or on a
space), an underline on a character.

| Keys | Action |
|------|--------|
| arrows, `Home` `End`, `Ctrl+←` `Ctrl+→` (`⌥←` `⌥→`), `Ctrl+Home` `Ctrl+End`, `PageUp` `PageDown` | Move (`Home` goes to the first non-blank, then the line's start) |
| `Shift` + any of those | Select on the way |
| `Ctrl+A`, `Ctrl+L`, `Ctrl+D` | Select everything / the line (again: the next) / the word, then a cursor at its next match |
| `Ctrl+Shift+L`, `Ctrl+Shift+↑` `Ctrl+Shift+↓` (`Ctrl+Alt+↑` `Ctrl+Alt+↓`), `Ctrl+click`, `Esc` | Multiple cursors: one at every match / one above or below / one where you click (again: take it away) / back to one |
| `Ctrl+C` `Ctrl+X` `Ctrl+V` | Copy / cut / paste with the system clipboard (nothing selected: the whole line) |
| `Ctrl+Z`, `Ctrl+Y` (`Ctrl+Shift+Z`) | Undo / redo |
| `Ctrl+Backspace` (`⌥Backspace`), `Ctrl+Delete` | Delete a word back / forward |
| `Tab` `Shift+Tab` | Indent / outdent (the selected lines, with a selection); in a snippet, its next / previous place |
| `Alt+↑` `Alt+↓`, `Shift+Alt+↑` `Shift+Alt+↓` | Move the line (or selected lines) / copy it up or down |
| `Ctrl+Shift+K`, `Ctrl+Enter`, `Ctrl+Shift+Enter`, `Ctrl+/` | Delete the line / a new line below / above / comment in or out |
| `Ctrl+N`, `Ctrl+S`, `Ctrl+P` (`Ctrl+O`), `Ctrl+W`, `Ctrl+Tab` `Ctrl+Shift+Tab` (`Ctrl+PageDown` `Ctrl+PageUp`), `Ctrl+Q` | A new file (saving asks its name; `Tab` completes folders and files in the box) / save / open a file / close the tab / the window's next and previous tab / quit |
| `F1` (`Ctrl+Shift+P`), `F10`, `Alt` + a menu's letter, `Ctrl+G` | The command palette / the menu bar / a menu / the `:` line (`:42` goes to line 42) |
| `Ctrl+F`, `Ctrl+H`, `Ctrl+Shift+F` | Find / replace / find in files |
| `Ctrl+B`, `Ctrl+Shift+E`, ``Ctrl+` ``, `Ctrl+\` | The sidebar / its focus / the terminal panel / split the window |
| `Ctrl+Space`, `F2`, `F12`, `Shift+F12`, `Ctrl+.`, `Shift+Alt+F`, `F8` `Shift+F8`, `Ctrl+Shift+O`, `Ctrl+T`, `Ctrl+K Ctrl+I`, `Ctrl+K Ctrl+V` | The language server: complete / rename / definition / references / code actions / format / next and previous problem / symbols in the file / in the project / hover / the hover in a split |

Quitting (`Ctrl+Q`, File → Quit) or closing a buffer (`Ctrl+W`) with
unsaved changes asks what to do with them, as VS Code does: `s` saves
them first, `d` doesn't, `Esc` cancels. (With Vim's keys, `:q` and `:bd`
refuse instead, and `:qa!`, `:wqa` and `:bd!` say which.)

These are VS Code's Linux and Windows keys: in a terminal on a Mac, `⌘`
belongs to the terminal (`⌘C` and `⌘V` still copy and paste through it).
`Ctrl+Shift` and a letter needs a terminal with the kitty keyboard
protocol (kitty, WezTerm, Ghostty, foot, recent iTerm2); elsewhere it's
`Ctrl` and the letter, and `F1` and the menu bar are always there. In
iTerm2, set Profiles → Keys → Left Option key to "Esc+" for the `Alt` keys.

### Vim's keys

| Mode    | Keys | Action |
|---------|------|--------|
| Normal  | `h` `j` `k` `l` / arrows | Move |
| Normal  | `w` `b` `e` | Word forward / backward / end |
| Normal  | `0` `^` `$` | Line start / first non-blank / end |
| Normal  | `gg` `G` (`5gg`, `5G`) | First / last line (or line 5) |
| Normal  | `f` `t` `F` `T` + char | To / just before the next (or previous) char on the line |
| Normal  | `;` `,` | Repeat the last `f`/`t`/`F`/`T` / in the other direction |
| Normal  | `%`, `50%` | Matching bracket; with a count, that percent of the way through the file |
| Normal  | `{` `}` | Previous / next empty line (paragraph) |
| Normal  | `<C-d>` `<C-u>` | Scroll half a screen down or up, the cursor with it (`3<C-d>`: 3 screen rows; with wrapping, the whole lines that fit) |
| Normal  | `<C-f>` `<C-b>` (`<PageDown>` `<PageUp>`) | Scroll a screen down or up, the cursor to the top (or bottom) of the new screen, just past the `scroll-off` margin; at the start (or end) of the file, nothing moves (`3<C-f>`: 3 screens) |
| Normal  | `<C-e>` `<C-y>` | Scroll a line down / up, the cursor staying put while it's in sight (with wrapping, a screen row: the top line can start partway, marked `<<<`) |
| Normal  | `zz` `zt` `zb` (`z.` `z<CR>` `z-`) | Scroll the cursor line to the middle / top / bottom (and go to its first non-blank) |
| Normal  | `H` `M` `L` (`3H`) | Top / middle / bottom line on screen; motions too (`dL`) |
| Normal  | `gj` `gk` (`g<Down>` `g<Up>`) | Down / up a screen row, through the rows of a wrapped line |
| Normal  | `za` `zc` `zo` | Toggle / close / open the fold at the cursor (a line and the lines indented under it) |
| Normal  | `zM` `zR`, `zf` + motion | Close / open every fold; fold any lines (`zfip`, visual `zf`) |
| Normal  | `zj` `zk` | Next / previous line that starts a fold |
| Normal  | `r` + char | Replace characters (`3rx`) |
| Normal  | `R` | Replace mode: type over the text (`<BS>` puts it back; `3Rab<Esc>` types it three times) |
| Normal  | `>` `<` + motion, `>>` `<<` | Indent / outdent lines (`>ip`, `3>>`; visual `>` `<`) |
| Normal  | `<S-Tab>` | Outdent the line, like `<<` (`3<S-Tab>`) |
| Insert  | `<S-Tab>` `<C-d>`, `<C-t>` | Outdent / indent the line by one level as you type, the cursor staying on its text (`<Tab>` puts in a level at the cursor); in a snippet, `<Tab>` `<S-Tab>` go to its next / previous place |
| Normal  | `=` + motion, `==` | Re-indent lines by the language's rules (`gg=G` for the whole file; visual `=`) |
| Normal  | `gu` `gU` `g~` + motion, `guu`... | Lowercase / uppercase / toggle case (visual `u` `U` `~`) |
| Normal  | `gcc`, `gc` + motion (`gcap`, `gcj`), visual `gc` | Toggle comments on those lines, using the file's language |
| Normal  | `gq` + motion (`gqip`, `gqq`), visual `gq`; `gw` | Reflow those lines to `text-width` (79), keeping indentation, comment markers (` * ` in `/* */` comments too) and list items; `gw` leaves the cursor put. In a buffer whose language server can format part of a file, `gq` has the server format the lines instead, as Neovim does; otherwise, with `format-program` set (`:setlocal fp=fmt\ -w\ 60`, Vim's `formatprg`), `gq` runs them through that program. `gw` always reflows. `auto-wrap` breaks lines as you type past it |
| Normal  | `~` | Toggle case under the cursor and move on |
| Normal  | `<C-a>` `<C-x>` (`5<C-a>`) | Add to / take from the number under or after the cursor: decimal (`-` signs, leading zeros kept), `0x` hex, `0b` binary |
| Visual  | `<C-a>` `<C-x>`, `g<C-a>` `g<C-x>` | The same for the first number on each selected line; the `g` forms make a sequence (+1, +2, +3...) |
| Normal  | `J`, `gJ` | Join lines (`3J`, visual `J`); `gJ` joins exactly, without adding a space or removing indentation |
| Normal  | `i` `a` `I` `A` `o` `O` | Enter insert mode; with a count, what you type goes in that many times (`80i-<Esc>`, `3oitem<Esc>`) |
| Normal  | `d` `c` `y` + motion/text object | Delete / change / yank (`dw`, `c$`, `yiw`, `di(`, `2d3w`) |
| Normal  | `dd` `cc` `yy` | Operate on whole lines |
| Normal  | `x` `X` `D` `C` `s` `S` `Y` | Shortcuts (`dl` `dh` `d$` `c$` `cl` `cc` `yy`) |
| Normal  | `p` `P` | Paste after / before |
| Normal  | `"a` (prefix) | Use register `a` (`"ayy`, `"ap`; `"A` appends, `"_` discards, `"0` last yank) |
| Normal  | `"/`, `":`, `"%`, `".` | Read-only registers: the last search, the last `:` command, the file name (`"%p`), the last inserted text |
| Normal  | `"1`-`"9`, `"-` | Recent deletes of a line or more (`"1` newest), and the last delete within a line. `"1p` then `.` pastes `"2`, `"3`... |
| Normal  | `u` `<C-r>` | Undo / redo |
| Normal  | `.` | Repeat the last change (`3.` replaces its counts: after `d2w`, deletes three words; later `.` keep the 3). After a visual change, it acts on as much text again from the cursor |
| Normal  | `q{a-z}` … `q` | Record a macro (`qA` appends); the statusline shows `recording @a` |
| Normal  | `@{a-z}`, `@@`, `@:` | Play a macro (`10@a`), the last one, or the last `:` command |
| Normal  | `m{a-z}`, `m{A-Z}` | Set a mark in this buffer / a global mark that jumps across buffers |
| Normal  | `'{mark}`, `` `{mark} `` | Jump to a mark's line / exact position (also after operators: `d'a`) |
| Normal  | `''`, ` `` ` | Back to where the cursor was before the last jump (again to toggle) |
| Normal  | `<C-o>`, `<C-i>` / `<Tab>` | Back / forward through the jump list, across buffers (`3<C-o>`) |
| Normal  | `g;`, `g,` | Older / newer place in the change list; `'.` is the last change |
| Normal  | `gi` | Insert where insert mode was last left in this buffer (`` `^ `` goes there) |
| Normal  | `gf` | Open the file named under the cursor, looked for in `path` (by default beside this file, then in the working directory; `:set path+=src/**` searches below `src`) with `suffixes-add`'s endings too (`:setlocal sua=.rs` finds `util.rs` from `util`); `name:12` or `name:12:5` goes to that line and column |
| Normal  | `gx` | Open the URL under the cursor in the browser (or, if there isn't one, the file `gf` would open, in its default app) |
| Normal  | `<C-^>` (Ctrl-6) | Switch to the alternate buffer (`:b#`) |
| Normal  | `/` `?` | Search forward / backward (regex; matches preview as you type) |
| Normal  | `n` `N` | Next / previous match |
| Visual  | `/` `?` | Search extends the selection to the match (`v/foo<CR>d`); `<Esc>` keeps the selection as it was |
| Normal  | `d/foo<CR>`, `y?bar<CR>`, `dn`, `cN` | Searches work as motions after an operator: up to (not including) the match; `d2/x` uses the second match |
| Normal  | `*` `#` | Search forward / backward for the word under the cursor |
| Normal  | `v` `V` `<C-v>` `gv` | Select characters / lines / a block / reselect the last selection |
| Visual  | motions, text objects | Extend the selection / select an object (`viw`, `vi(`) |
| Visual  | `d` `x` `c` `s` `y` | Delete / change / yank the selection |
| Visual  | `D` `X` `C` `S` `Y` | Same, on whole lines |
| Visual  | `p` `P` | Replace the selection (`p` keeps the replaced text, so it can swap) |
| Visual  | `>` `<`, `<Tab>` `<S-Tab>` | Shift the selected lines (`3>` three times); `.` repeats on as many lines |
| Visual  | `o` | Move to the other end of the selection (`O`: other side of the row, in a block) |
| Visual  | `v` `V` `<C-v>` `<Esc>` | Switch selection kind / leave |
| Block   | `d` `y` `c` `u` `U` `~` | Act on the rectangle; `y` then `p` pastes it back as a column |
| Block   | `I` `A` | Type on the first row; `<Esc>` copies it to every row (`A` pads short rows) |
| Block   | `$` | Extend every row to its own end (`$A;` appends to each line) |
| Block   | `D` `C` | Delete / change from the block to each row's end |
| Block   | `p` | A one-line register fills every row; a block replaces it column for column |
| Block   | `>` `<` | Shift the text from the block's left edge (text left of the block stays put) |
| Normal  | `:` | Command line |
| Normal  | `3j`, `2dd`, `3u`, ... | Counts work with every command |
| Insert  | `<Esc>` | Back to normal mode |
| Insert  | `<C-r>{register}` | Insert a register's text (`<C-r>"` the last yank, `<C-r>.` the last insert, `<C-r>+` the clipboard) |
| Insert  | `<C-n>` `<C-p>` | Complete the word before the cursor from the open buffers' words (nearest first); again for the next / previous match, round to what you typed |
| Insert  | `<C-x><C-f>` | Complete a file name: from the directory the path before the cursor names, beside the current file (`<C-x><C-f>` again goes into a directory) |
| Insert  | `<C-x><C-l>` | Complete the whole line from the lines that start with what you've typed on it, nearest above first |
| Insert  | `<C-s>` | The signature of the call you're typing (it also comes up by itself after `(`); again, the next overload |
| Insert  | `<C-Space>` `<C-x><C-o>` | The language server's completions (they also come up by themselves as you type: see [Language servers](#language-servers)) |
| Insert  | `<Tab>` | With the language server's completions up: take the chosen one (or the first) |
| Insert  | `<C-y>` `<C-e>` | While completing: keep the match / put back what you typed (any other key keeps it and carries on) |
| Command | `<CR>` / `<Esc>` | Run / cancel |

Text objects: `iw` `aw`, `ip` `ap` (paragraph), `i"` `a"`, `i'` `a'`, `` i` `` `` a` ``, `i(` `a(`
(`ib`), `i{` `a{` (`iB`), `i[` `a[`, `i<` `a<`.

**System clipboard:** `"+` (and `"*`) is the system clipboard: `"+yy`
copies a line out, `"+p` pastes text in (text ending in a line break pastes
as whole lines). Set `clipboard = "unnamed"` under `[editor]` to make every
yank, delete and `p` use it, or `"off"` to never touch it.

Over SSH (or on a machine with no system clipboard), `"+` copies to the
clipboard of the computer you're sitting at instead, through your terminal
(an OSC 52 escape sequence, supported by iTerm2, kitty, WezTerm, Alacritty,
Windows Terminal, foot and others; in tmux, `set -g set-clipboard on`).
That only goes one way: paste with your terminal (Cmd/Ctrl+Shift+V).
`clipboard-provider = "system"` or `"terminal"` picks one always. Pasting into the
terminal (Cmd/Ctrl+V) inserts the text exactly as copied, with no
auto-indent, as one undo step. `.` and macros repeat pastes too.

**Guides and bracket colours:** faint lines mark each level of
indentation (the block the cursor's in, a little brighter), carried
through blank lines inside a block (`indent-guides`). Brackets are
coloured by how deeply they're nested, in three colours that go round,
skipping those in strings and comments (`bracket-colors`, the
`ui.bracket.1` to `.3` scopes). With the cursor on a bracket (or just
after one, typing), it and its pair are highlighted (`match-brackets`,
`ui.bracket.match`). All three are on as shipped.

**Brackets and quotes:** typing `(`, `[`, `{`, `"`, `'` or `` ` `` puts
in its closer after the cursor (before a space, the line's end or a
closing bracket; a quote not straight after a letter, so `don't` and
Rust's `&'a` stay as typed). Typing the closer then steps over it, and
Backspace between an empty pair takes both. With VS Code's keys, typing
one over a selection wraps it (and keeps it selected). `auto-pairs =
false` turns it off.

**Indentation:** in Rust, JSON, TOML, JavaScript, TypeScript, Go, C, C++,
Bash, HTML and CSS, indentation follows the syntax tree. Enter and `o`
start a line at the right depth (Enter between `{}` opens an indented line
inside), a closing bracket typed first on a line jumps back to its opening
line's level, and `=` re-indents (`==`, `=ip`, `gg=G`). So do Bash's
`fi`, `done`, `else` and friends, and closing tags in HTML. Other files keep
the indentation of the line above, one level more after an opening bracket
or a trailing `:` in Python and YAML. In Python, a line after `return`,
`pass`, `break`... goes back a level, and typing the `:` of `else:`,
`elif ...:`, `except ...:` or `finally:` lines it up with its `if` or
`try`. In Python and YAML, where indentation is meaning, `=` re-indents
too, keeping each line in the block it's in (making the levels the file's
own, and bracketed lines one level in), and moving a YAML block scalar's
text (`key: |`) with its key; it won't while the file has a syntax error.

Each file is indented the way it already is: tabs, or however many spaces
its lines step in by, worked out from its first 1000 lines when it's
opened (and again on `:e!`). That covers `>>`, Tab, `=` and new lines.
Files with nothing indented yet use `expand-tab` and `shift-width`, and
`detect-indent = false` turns detection off. `:indent` shows the style in
use; `:indent tabs`, `:indent 2` (or `:indent spaces 2`) set it for the
buffer, and `:indent auto` looks at the text again.

A level is `tab-width` columns wide unless `shift-width` (Vim's
`shiftwidth`, `:set sw=4`) says otherwise. Narrower than a tab and
indenting with tabs, levels are made of tabs then spaces, as in many C
projects: with `tab-width = 8` and `shift-width = 4`, `>>` and Tab go
4 spaces, a tab, a tab and 4 spaces... (Tab after text goes on to the next
level's column). A tab-indented file whose levels already step that way
is detected as such (`:indent` shows "tabs, levels of 4"), and keeps its
width per level whatever `shift-width` says.

Macros are stored in their register as key notation (`A;<Esc>j`), so
`"ap` pastes one to edit and `"ay$` yanks it back. Playback stops at the
first failing command. Text pasted into the terminal while recording is
kept between `<PasteStart>` and `<PasteEnd>` (`A<PasteStart>two<CR>lines<PasteEnd><Esc>`),
and goes back in as a paste: exactly, without auto-indent or insert-mode
bindings like `jk`.

## The command line

The `:` and `/`/`?` prompts support:

| Keys | Action |
|------|--------|
| `<Tab>` / `<S-Tab>` | Complete command names, file paths (`:e`, `:w`, `:sp`, `:vs`, `:files`) and buffer names (`:b`); again to cycle |
| `<Up>` `<Down>` (`<C-p>` `<C-n>`) | History, matching what you've typed (`:e<Up>` recalls earlier `:e` commands). Separate for `:` and searches |
| `<Left>` `<Right>`, `<Home>` `<End>` (`<C-b>` `<C-e>`) | Move the cursor |
| `<Del>`, `<C-w>`, `<C-u>` | Delete a character / the word before the cursor / everything before it |
| `<C-r>{register}` | Insert a register's first line (`/<C-r>"` searches for what you yanked) |
| `<C-r><C-w>`, `<C-r><C-a>` | Insert the word / WORD under the cursor (`:s/<C-r><C-w>/new/`) |

## Find and replace

Besides Vim's `/` and `:s`, there's a find box like VS Code's, at the top
right of the window: `<Space>/` to find, `<Space>h` to find and replace
(in normal or visual mode).

```text
╭────────────────────────────────────────────────────────────╮
│ Find       total                       2 of 3        ≡  ⌃L │
│                                                            │
│ Replace    NUM                         AB  ⌃T              │
│                                                            │
│  Aa  Match case ⌃A    W  Whole word ⌃W    .*  Regex ⌃R     │
╰──────── ⏎ replace one  ⌃⏎ replace all  Tab find  Esc close ╯
```

Each toggle shows its key and is highlighted when on; the bottom edge
shows the keys for the field you're in. They're the keys actually bound
(rebind them in `[keys.find]` and the box follows), drawn as `⌃A` on macOS
and `C-a` elsewhere. It finds as you
type: the cursor goes to the first match, every match is
highlighted (the current one in its own colour), and the box counts them.
It starts with the selection, or the word under the cursor (or, once
you've searched, what you looked for last), selected so typing replaces it.
Opened from a selection of whole lines, a block, or text across lines, it
finds only in that selection (in selection, `≡`, on): the selection is
tinted (`ui.find.scope`), and replace all replaces only inside it.

| Keys (in the box) | Action |
|-------------------|--------|
| `<CR>` (`<C-n>`) | Next match; in the replace field, replace this match and go to the next |
| `<C-p>`, `<S-CR>` | Previous match (`<S-CR>` needs the kitty keyboard protocol) |
| `<Up>` / `<Down>` | What you searched for before, newest first, and back to what you typed; in the replace field, what you replaced with. The searches are shared with `/` and `?` |
| `<Tab>` | Between the find and replace fields (showing the replace field) |
| `<C-a>`, `<C-w>`, `<C-r>` | Toggle match case (`Aa`), whole words (`W`), regex (`.*`). VS Code's `<A-c>` `<A-w>` `<A-r>` work too where the terminal sends Alt (on macOS, with Option set to act as Alt) |
| `<C-t>` (`<A-p>`) | Toggle preserve case (`AB`, after the replace field): each replacement takes the case of what it replaces, so replacing `foo` with `bar` makes `Foo` `Bar` and `FOO` `BAR` (and `foo_BAR` with `baz_qux`, `baz_QUX`) |
| `<C-l>` (`<A-l>`) | Toggle in selection (`≡`, after the count): find and replace only in the selection the box opened from, or else the last one (`gv`'s) |
| `<C-CR>` (`<A-a>`) | Replace all (one undo step). `<C-CR>` needs the kitty keyboard protocol (Ghostty, kitty, WezTerm, iTerm2); elsewhere use `<A-a>` |
| `<Left>` `<Right>`, `<Home>` `<End>` (`<C-e>`), `<BS>` `<Del>` `<A-BS>` `<C-u>` | Edit the field |
| `<Esc>` | Close it, the cursor left at the match |

Text is found as it's typed, ignoring case, unless the toggles say
otherwise; with `.*` it's a Rust regex, and the replacement can use `$1`,
`${name}`.

Matches can run across lines. Paste text with line breaks into the find
field (shown as `↵`) to find it as it is, or with `.*` on use `\n` in the
pattern; `\n` in the replacement puts a line break in. As in VS Code, a
regex matches across lines only when it has `\n`, `\r` or `\W` in it, so
`\s` and `[^x]` still stop at the end of a line. With in selection on, a
match across lines must be inside the selection all the way. `/` finds
across lines the same way, but `:s` doesn't.

Closing it clears the highlights, as VS Code does; `n` and `N`
carry on with the same search and highlight its matches again (`:noh`
hides them). The colours are the
`ui.find.*` scopes and `ui.search.current`.

## Substitute and ranges

`:[range]s/pattern/replacement/[flags]` replaces matches, using the same
regex syntax as search:

```text
:s/foo/bar/          first `foo` on this line
:%s/foo/bar/g        every `foo` in the file
:5,10s/\s+$//        trailing spaces on lines 5-10
:s/(\w+), (\w+)/\2, \1/   swap two words (\1, \2 = groups; & = whole match)
:s#/usr#/opt#        any punctuation works as the delimiter
:s/b/~!/             ~ is the previous replacement (\~ for a literal ~)
```

Flags: `g` every match on the line, `c` confirm each one, `i`/`I`
ignore/respect case, `n` count only, `e` no error if nothing matches. An
empty pattern reuses the last search, and the substituted pattern becomes the
search for `n`. The whole substitution is one undo step, even with `c`.

With `c`, each match is shown with `replace with … (y/n/a/q/l)?`: `y`
replaces it, `n` skips it, `a` replaces it and all the rest, `l` replaces it
and stops, `q` or `<Esc>` stops.

`&` (or `:&`, or `:s` alone) repeats the last substitution on this line
without its flags; `:&&` keeps them; `g&` repeats it on every line, with its
flags, for the last search. They take ranges too (`:%&&`).

`:[range]g/pattern/command` runs a `:` command on every line matching the
pattern (the whole file by default); `:v` or `:g!` on every line that
doesn't. The lines are found first, so deleting some doesn't skip others:

```text
:g/TODO/d            delete every line with TODO
:v/\S/d              delete blank lines
:g/^fn/s/foo/bar/g   substitute only on lines starting with fn
:g/pattern           count matching lines and go to the last
:g/^fn/normal >>     indent every line starting with fn
```

`:[range]normal keys` (`:norm`) runs normal-mode keys as if typed: on each
line of the range from its start, or at the cursor with no range.
`:%normal A;` appends `;` to every line. An unfinished command (still in
insert mode) ends as if with `<Esc>`, and the whole run is one undo step.
Keys use the same notation as config and macros (`A;<lt>Esc>0x` types
`A;`, presses Esc, then `0x`); text that isn't valid notation, like
`i<div>`, is typed as it is.

`|` puts several commands on one line: `:%s/a/b/g | w`. `:g`, `:v`,
`:normal` and `:sort` take everything after them, so `:g/TODO/s/TODO/DONE/ | normal A!`
runs both commands on each TODO line. In `:s`, a `|` inside the pattern or
replacement is regex alternation (`:s/cat|dog/pet/g`); only one after it
starts the next command. In other commands, `\|` is a literal `|`.

Ranges work before any `:` command: `%` (the whole file), `5`, `5,10`, `.`
(this line), `$` (the last), offsets like `.+3` and `$-1`, and `'<,'>` (the
last visual selection; `:` in visual mode fills it in). A range alone jumps
to its line (`:42`, `:$`). `:[range]d` and `:[range]y` delete or yank whole
lines.

### Folding

Folds come from indentation, so they work in any language: a line folds
with the lines indented under it, and a closing `}`, `)` or `]` after them.
A closed fold shows as its first line and `⋯ N more lines`; `j` and `k`
step over it, and `dd`, `yy`, `>>` and other line operators take all of it.
Searches, mark jumps and undo open a fold they land in; changing text
inside one opens it too. With VS Code's keys (or `fold-column = "on"`), a
column left of the line numbers shows where folds are: `▸` on a closed
one, `▾` on a line that starts one, `│` beside the lines inside.
`:set fold-column`, `:set nofold-column` and `:set fold-column!` show,
hide or flip it, and `:set fold-column=auto` goes back to following the
keymap. With the mouse on, clicking a `▸` or `▾` opens or closes that
fold, in either keymap.

### Sorting

`:sort` sorts the lines in a range (`:'<,'>sort` from a visual selection),
or the whole file, as one undo step:

```
:sort              by the text (capitals before lowercase)
:sort i            ignoring case
:sort n            by the first number in each line (lines without one first)
:sort! u           reversed, keeping only the first of identical lines
:sort /=\s*/       by what follows the first `=` on each line
:sort r /\d\+/     by the match itself
```

As in Vim, the sort is stable, lines a pattern doesn't match keep their
order before the sorted ones, and `//` is the last search.

## Buffers and the picker

| Keys / command | Action |
|----------------|--------|
| `<Space>b`, `:ls` | Buffer picker (starts on the previous buffer, so `<Space>b<CR>` toggles) |
| `<Space>f`, `:files [dir]` | File picker: fuzzy-find a file under the current directory (respects `.gitignore`). It opens at once and fills in as files are found, so you can start typing straight away |
| `<Space>p` | Command palette: every command, with its description |
| `<Space>r`, `:reg` | Register picker: what each register holds; choosing one pastes it after the cursor |
| `]b` `[b`, `:bn` `:bp` | Next / previous buffer |
| `]d` `[d` | Next / previous diagnostic (see [Language servers](#language-servers)) |
| `K` | Hover: what the language server says about the symbol under the cursor (`K` again scrolls) |
| `gK` | Open the hover in a split beside the code, to search and copy from |
| `gd` `gD` `gy` | Go to the definition, declaration, or type's definition |
| `gr` `gI` | References, implementations: gone to if there's one, else listed in a picker |
| `<Space>d`, `<Space>D` | Diagnostics: this file's errors and warnings, or the whole project's, in a picker (errors first) |
| `<Space>s`, `<Space>S` | Symbols: this file's (functions, types, methods), or search the project's as you type, to go to one |
| `<Space>a` | Code actions: the language server's fixes and changes for the cursor (or the visual selection), in a picker |
| `<F2>` `<Space>n`, `:rename name` | Rename the symbol under the cursor everywhere (the keys start `:rename` with its name to edit) |
| `:b 2`, `:b name`, `:b #` | Switch by number, part of the name, or to the previous buffer |
| `:bd` | Close the buffer (`:bd!` discards changes) |
| `:wa`, `:wqa` | Write all / write all and quit |

In a picker, type to fuzzy-filter, move with `<C-n>`/`<C-p>` (or arrows,
`<Tab>`), `<CR>` to choose, `<Esc>` to close.

The file picker is the quick-open box (`Ctrl+P` with VS Code's keys), as
VS Code's: typed first, `>` switches it to the commands (the command
palette opens that way, `F1`), `@` to the file's symbols, and `:` to a
line to go to (`42`, or `42:7`). Backspace on the `>` or `@` goes back to
files. Each buffer keeps its own
cursor, scroll position and undo history. `:e path` opens another buffer
without closing the current one, and `:q` refuses while *any* buffer has
unsaved changes.

## The mouse

With `mouse = true` (the default):

- **Click** in the text to move the cursor there (and to that window, if
  it's another one); in insert mode you stay in insert mode. **Double
  click** selects the word, **triple click** the line, and **dragging**
  selects (visual mode, so `d`, `y`, `c`... act on it).
- **The wheel** scrolls what's under the pointer: a window, the sidebar,
  the terminal panel's history (unless its program takes the mouse), the
  picker or a popup.
- In the **sidebar**, a click on a file opens it, on a folder opens or
  closes it, and on a tab shows that view. A click on the **terminal
  panel** goes to it, dragging there selects its text (terminal-normal
  mode, with either keymap), and a program there that asks for the mouse
  (Vim, `htop`, tmux, lazygit) gets its clicks, drags and wheel.
- In the **picker** and plugins' list popups, a click chooses. In a
  question (`y move it   n cancel`, `s save   d don't save   Esc
  cancel`), a click on a key or the words after it is that key. In the
  **find box**, a click flips a toggle or puts the cursor in a field. A
  click outside one of these closes it (from the find box, the click then
  goes on into the text).
- **Drag** the sidebar's edge, the terminal panel's title row, the line
  left of its list of shells, or the line between two windows to resize
  them.
- **Ctrl+click** on a word goes to its definition (with VS Code's keys,
  **Ctrl+Shift+click**: Ctrl+click adds a cursor). **⌥+click** does too, in
  terminals that pass it on. On a URL, the same click opens it in the
  browser, as `gx` (or Go → Open Link) does.
- **Rest the pointer** on a word to see what the language server says about
  it, under any problem there (`mouse-hover`, `mouse-hover-delay`); with
  **Ctrl** held, the definition's own lines instead. Moving off it, a key or
  a click closes it; the wheel over it scrolls it, and its **⧉ split** chip
  opens it in a split.
- **Drag** a tab along its row to reorder it, or onto another window to move
  it there; a file or folder in the tree onto a folder (or below the files,
  for the project's folder) to move it, after asking; a file from the tree
  into a window to open it there.
- **Right-click** in the text for a menu of what can be done there (go to
  the definition or references, rename, format, code actions, cut, copy,
  paste, reveal the file in Finder, copy its path, its history); the cursor
  goes where you clicked first, unless there's a selection. In the file
  tree, it's on the entry clicked: new file and folder, reveal in Finder,
  find in files, copy the path, rename, move to the bin, collapse all;
  below the files, new file and folder in the project's folder. Each item
  shows its keys.

In terminals that let programs set the mouse pointer (kitty, Ghostty,
WezTerm, foot, and iTerm2 from 3.7), it's a hand over things to click, a
text bar over text, and arrows over edges to drag. iTerm2 3.6 and earlier
keep their own pointer while a program uses the mouse.

While the terminal app reports the mouse, its own text selection needs
Shift held while dragging (Option in iTerm2 and Terminal.app); `:set
nomouse` (or `mouse = false`) hands the mouse back to the terminal.

## The sidebar

`<Space>e` opens the file tree on the left, with the current file selected,
and moves to it; `<Space>e` (or `<Esc>`) goes back to the editor, leaving
it open. `:explorer` (or `:Explore`) opens and closes it, as does `q` in it.

```text
 FERRA                        │   1 fn main() {
                              │   2     println!("hi");
 ▾ src                        │   3 }
   ▸ ui                       │
     main.rs                ● │
   Cargo.toml                 │
```

| Keys (in the tree) | Action |
|--------------------|--------|
| `j` `k`, arrows | Down / up (with a count: `3j`) |
| `gg` `G` | First / last row |
| `<CR>` | Open or close the folder, or open the file |
| `l`, `→` | Open the folder (or go into an open one), or open the file |
| `h`, `←` | Close the folder, or go to the folder it's in |
| `zM` | Close every folder |
| `/` (`Ctrl+F` with VS Code's keys) | Filter the tree by typing (below) |
| `R` | List the files again (a saved new file shows up by itself) |
| `a`, `A` | A new file / folder in the selected folder (asks its name; `a/b.txt` makes the folders on the way); a new file opens |
| `m` (`F2`) | Rename the selected file or folder (open buffers follow it) |
| `d` (`Del`) | Move it to the bin (asks first): macOS's Trash, or the freedesktop trash |
| `y`, `Y` | Copy its path from the working directory / its full path |
| `<Tab>` `<S-Tab>` | The next / previous view, when plugins add some (see [Lua plugins](#lua-plugins)) |
| `:` `<Space>f` `<Space>b` `<Space>p` | As in normal mode |

It lists the folder ferra started in, folders first, leaving out what
`.gitignore` ignores and `.git` (dotfiles like `.github` are shown). The
current file is highlighted and files with unsaved changes have a `●`.
Switching buffers reveals the new one's file in the tree (opening the
folders down to it), focus staying in the editor; `tree-follows-buffer =
false` turns that off. `sidebar-width` (36 columns, at most half the screen) sets its width; the
colours are the `ui.sidebar.*` theme scopes.

To find a file in the tree, press `/` (`Ctrl+F` with VS Code's keys) and
type: a field opens under the title, and the tree shows only the files and
folders whose names have what you typed in them, with the folders down to
them, all open. It searches the whole project, not only the folders you've
opened, and highlights what matched. Lowercase matches either case; a
capital makes it match case. With a `/` in it, it matches the path from
the project folder (`ui/vi` finds `src/ui/view.rs`).

```text
 FERRA                 2 found

  view

 ▾ src
   ▾ ui
       view.rs
 ▾ tests
     view.rs
```

`<CR>`, `↓` or `Tab` go from the field to the rows, where the tree's keys
work on what's shown: `<CR>` opens the file (the filter stays, as in VS
Code) or closes and opens a folder, and `/` goes back to the field. A
folder that matched with nothing under it is opened in the whole tree.
`<Esc>`, in the field or the rows, clears the filter: the whole tree is
back, with the row you were on still selected. `R` lists the files again
for the filter too.

### The menu bar

Along the top is a menu bar, as a desktop app has: File, Edit, View, Go,
Git, Terminal and Help, each a list of commands with their keys beside
them (from your keymap). Click a title to open its menu, or press F10 (for
File), or Alt and the underlined letter: `Alt+F` File, `Alt+D` Edit,
`Alt+V` View, `Alt+O` Go, `Alt+G` Git, `Alt+T` Terminal, `Alt+H` Help.
In a menu, `j`/`k` or the arrows move, `<CR>` (or a click) runs the item,
`←`/`→` open the menu beside it, and `<Esc>` closes it.

On a Mac it's ⌥ and the letter, and that works even if the terminal isn't
set to send ⌥ as Alt: ferra takes the characters ⌥ types (`ƒ` for ⌥F,
`∂` for ⌥D...) in normal mode and the sidebar, where they can't be text.
The letters avoid ⌥E, ⌥U, ⌥I, ⌥N and ⌥\`, which the Mac keeps for
accents. `menu-bar = false` hides the bar (F10 still opens the menus).

### The tab bar

Along the top of the windows, a tab for each open buffer, as in VS Code:
the active window's buffer is highlighted, `●` marks unsaved changes.
Click a tab to show its buffer; click its `×` (or middle-click it) to
close it (with VS Code's keys, unsaved changes ask first). Two files with
the same name show their folders; with more tabs than fit, the bar keeps
the active one in sight. `tab-bar = false` turns it off; the colours are
the `ui.tabbar.*` scopes.

```text
 ▎ main.rs × │  lib.rs ● │  Cargo.toml × │
```

### The Outline and breadcrumbs

The Outline (the activity bar's `≣`, or `:sidebar_view outline`) lists the
file's symbols, as its language server gives them: functions, types,
their methods and fields, nested, each with its kind's icon. The one the
cursor's in is selected as you move; `<CR>` (or a click) goes to one.

The breadcrumbs, above the text, show the file's path from the working
folder and the symbols the cursor is in:

```text
 src › app › mod.rs › ◆ App › ƒ run
```

Click a folder (or the file) to show it in the sidebar, a symbol to go to
it. `breadcrumbs = false` turns them off; their colours are the
`ui.breadcrumbs.*` scopes. Both ask the language server again after an
edit (at most twice a second); without one, the breadcrumbs show the path
and the Outline says where symbols come from.

### The activity bar

Down the left edge, always there, is the activity bar, as in VS Code: an
icon for each of the sidebar's views (the files, Search, Source Control,
and any plugins add), with the gear for the settings at the bottom. Clicking an
icon shows its view (opening the sidebar, with focus); clicking the one
shown hides the sidebar. The gear opens the [settings
editor](#the-settings-editor).

```text
 ▎    │ FERRA                │   1 fn main() {
 ▎ ☰  │ ▾ src                │   2     println!("hi");
 ▎    │   ▸ ui               │   3 }
      │     main.rs        ● │
   ⎇  │   Cargo.toml         │
```

`icons = "nerd"` draws VS Code's own icons (its codicons), for a terminal
font from [Nerd Fonts](https://www.nerdfonts.com); the default, `"plain"`,
uses symbols every font has. With `"nerd"`, the file tree and the file
picker show each file's icon too, coloured by its type (the Seti icons VS
Code's file icons come from), and folders open and closed folder icons in
place of `▸` and `▾`. A plugin's view can name its icon
(`editor.view(name, { icon = "✎", ... })`); otherwise it's the first
letter of its title. `activity-bar = false` turns the bar off, and the
sidebar shows a row of tabs for its views instead. The colours are the
`ui.activitybar.*` scopes.

### Search

`<Space>F` (or the activity bar's search icon) finds in every file of the
project, as VS Code's search does: type in the Search view's field and the
results come in as you type, grouped by file, with each file's count.

```text
 SEARCH
  alpha               Aa  W  .*

  Replace                AB  All
 3 results in 2 files
 ▾ notes.txt                 1
    Alpha is first
 ▾ main.rs src               2
    alpha();
    fn alpha() {}
```

The field takes the find box's keys: `<C-a>` match case, `<C-w>` whole
words, `<C-r>` a regex (or click the toggles). `<CR>`, `<Down>` or `<Tab>`
go to the results, where `j`/`k` move, `<CR>` opens the match (or folds a
file's matches away), and `/` goes back to the field; `<Esc>` goes back to
the editor, the view left open. Opening a match makes the search the last
one, so `n` and `N` carry on in the file. `R` searches again.

It searches the folder ferra started in, leaving out what `.gitignore`
ignores (and hidden files, as the file picker does: `[editor.file-picker]`
sets both), binary files and files over 4 MB, and stops at 10,000 matches.
Open files with unsaved changes are searched as they are in ferra, not as
saved.

To replace, `<Tab>` from the query to the replace field (or click it):
the results then show each match struck through with its replacement
after it (with a regex, `$1` and `$2` are its groups; with `AB`, `<C-t>`,
in the case of the match, as in the find box). `<CR>` there (or
`<C-CR>`, or the `All` chip) replaces every match, after saying how many
in how many files; `r` in the results replaces the selected match's line,
or all of the selected file's. A file's replacements are one edit in its
buffer (files that aren't open are opened, in the background), so `u`
in a file undoes them, and nothing's written until you save: `:wa`
saves them all. A line that's changed since the search isn't replaced
(`R` searches again).

## The bottom panel

Under the windows, the bottom panel has three tabs, as VS Code's:

```text
 PROBLEMS 3   OUTPUT   TERMINAL               ↵ go   Tab next   Esc editor   q hide
 ▾ src/main.rs  2
   ⊗ mismatched types  rustc                                     [Ln 3, Col 9]
   ⚠ unused variable: `x`  rustc                                 [Ln 7, Col 5]
```

- **Problems** (`:problems`, `Ctrl+Shift+M` with VS Code's keys, or a
  click on the status bar's errors and warnings): every error and warning
  in the open files, by file. `j`/`k` move, `<CR>` (or a click) goes to
  one.
- **Locations** (`:locations`), once the coding agent has given a list
  (`show_locations`: "these places need changing"): its places, by file,
  each with a note. `j`/`k` move, `<CR>` (or a click) goes to one. A new
  list replaces it.
- **Output** (`:output`, `Ctrl+Shift+U`): the messages ferra has shown,
  timed, and what language servers log. `j`/`k` scroll back; it follows
  the end otherwise.
- **Terminal**: a shell, below.

`:panel` (`Ctrl+J`) shows the panel at the tab it was last on, or hides
it; `<Tab>`/`<S-Tab>` go through the tabs, as do clicks on them; `<Esc>`
goes back to the text, leaving it open; `q` hides it. Its keys are in
`[keys.panel]`, its height is `terminal-height`.

### The terminal

`<Space>t` (or `:terminal`) opens a shell in a panel under the windows, as
in VS Code, and moves to it; the shell starts the first time. While it has
focus, every key goes to the shell, except:

| Keys (in the panel) | Action |
|---------------------|--------|
| `<C-\><C-n>` | Terminal-normal mode: the shell's text as a buffer to move in, search and yank from (below). With VS Code's keys, back to the editor |
| ``<C-`>`` | Hide the panel; the shell keeps running, and `<Space>t` shows it again |
| `<S-PageUp>` `<S-PageDown>` | Scroll back through what's gone off the top (typing goes back to the bottom) |
| ``<C-~>`` (``Ctrl+Shift+` ``) | Another shell (`:terminal-new`) |
| `<C-PageDown>` `<C-PageUp>` | The next or previous shell (`:terminal-next`, `:terminal-prev`) |

The title row shows the first two, and at its right end `+` (a new
shell) and `×` (end the one shown); with `icons = "nerd"` they're VS Code's
icons. With two or more shells, they're listed down the panel's right
side, each with its title, as VS Code's tabs; click one to show it, and
drag the line left of the list to resize it (`terminal-list-width`, 22
columns, at most half the panel).
Colours, full-screen programs (`htop`, `vim`, `less`) and pastes work,
and so does the mouse in a program that asks for it (`:set mouse=a` in
Vim, `htop`, tmux with `mouse on`): clicks, drags and the wheel over its
screen go to it, a click giving the panel focus too, and the pointer's an
arrow there. Until it asks, the wheel scrolls the panel's history.
While the panel has focus, the cursor takes the shape its program asks
for (Vim's bar in insert mode), else `cursor-shape.terminal`. A program's
bell is ignored, as Neovim's `belloff=all` ignores it; with
`terminal-bell = true` it rings the terminal ferra runs in, from any shell,
shown or not.

**Terminal-normal mode**, as Neovim's: `<C-\><C-n>` turns the panel into a
read-only buffer of the shell's text (what's scrolled off, then the
screen; a line the terminal wrapped is one line), with the cursor where
the shell's was. Every key works there as in a window: motions, `/` and
`?`, visual mode, `y` and the registers, `"+y` to the clipboard, `:w
file` to save it. It's the text as it was when you came in; nothing in it
can be changed. `i` (or `a`, `o`, any way into insert mode) goes back to
the shell, and so does `<Space>t`; `<C-w>k`, `<C-w>w` or a click in a
window goes back to the editor, the panel left open. **Dragging** over
the shell's screen (when its program hasn't taken the mouse) does the
same with the mouse: the text stays where it is and the drag selects it.
With VS Code's keys that's the way in: `Ctrl+C` copies the selection, and
typing, `Esc` or a click goes back to the shell (what's typed goes to it).

When a shell exits, a key closes it (one that exits while it isn't shown
goes at once); `:terminal-close` ends the one shown any time, and the
panel closes with the last. The coding agent's `read_terminal` reads the
one shown. `terminal-height` (12 rows) sets its height, and `shell` the
shell (`$SHELL` by default).

Ending a shell (closing it, or quitting ferra) ends everything it
started, even programs that ignore the hangup (`nohup`, `trap '' HUP`).
`terminal-close = "hangup"` only hangs up, as closing a terminal app's
window does, so those keep running. Either way a shell that won't go is
killed after a second, so quitting never hangs on one. A program that
starts a session of its own (a daemon, `setsid`) is left alone. ``<C-`>`` and ``<C-~>`` need a terminal with
the kitty keyboard protocol (Ghostty, kitty, WezTerm, iTerm2); elsewhere
use `<C-\><C-n>` and `<C-w>k`, and `:terminal-new` or the `+`.

## The coding agent

ferra talks to coding agents (Claude Code, Gemini CLI, and others that
speak ACP, the Agent Client Protocol), each its own program, set up in
`[agents]` in the config; the editor option `agent` says which one to use
(`claude` by default). They aren't installed for you. For Claude Code:

```sh
npm install -g @agentclientprotocol/claude-agent-acp   # or pnpm add -g
```

`Ctrl+Alt+B` (or `:agent_sidebar`, or Agent ▸ Toggle Agent Sidebar) shows
the agent's sidebar on the right of the windows, with its box focused, and
hides it again; `:agent` (`<Space>A` with Vim's keys) shows it and focuses
the box. The agent starts the first time. The file tree can be open
at the same time. The header shows the agent and the mode it's in; click
the mode (or `:agent_mode`) to change it, or the agent's name (or
`:agent_choose`) to talk to another one. Drag the sidebar's edge to resize
it (`agent-width`, 50 columns).

| Keys (in the box) | Action |
|-------------------|--------|
| `<CR>` | Send what's typed |
| `<S-CR>` `<A-CR>` `<C-j>` | A new line |
| `<S-Tab>` | The agent's next mode (Claude Code's: Default, Accept Edits, Plan...) |
| `<C-c>` | Stop the turn it's working on |
| `<C-o>` | Show every tool call's output and changes (again: hide them) |
| `<Up>` `<Down>` `<PageUp>` `<PageDown>` | Scroll the chat (or the wheel); with the slash list shown, Up and Down move through it |
| `<Tab>` | Fill in the slash command chosen in the list |
| `<Esc>` | Put the slash list away; else back to the text (the sidebar stays) |

The chat shows what you asked, what the agent says, its plan, and each tool
call it makes (✓ done, ◐ running, ✗ failed) with the files it changed and
how many lines; click a tool call to see its output and its changes line by
line. When the agent asks permission (to run a command, say), its options
show as buttons above the box: click one, or press its number with nothing
typed. Files it reads come from their buffers, so it sees unsaved changes.
`:agent_stop` (Agent ▸ Stop Agent) ends the agent's program.

Type `/` at the start of the box for the agent's slash commands (Claude
Code's `/compact`, `/review`, your own commands and skills...): a list over
the chat, narrowed as you type, each with what it does. `<CR>` runs the one
chosen, or, for one that takes something after its name, fills it in with a
hint of what to type (`/review [branch]`); `<Tab>` fills it in either way;
click a row to choose it. A few are ferra's own: `/clear` (or
`:agent_new`, Agent ▸ New Conversation) starts a new conversation, the
agent forgetting this one and the chat clearing; `/model` and `/effort`
list the agent's models and how hard it thinks.

Under the box are the agent's settings as chips, its model and effort
(and others it has, such as Claude Code's Fast mode): click one, or use
`:agent_model` (Agent ▸ Choose Model) or `:agent_config` (Agent ▸ Agent
Settings), to change it. On the right is how much of its context the
conversation fills, and what it's cost so far, as the agent reports them
(`42k / 200k · $0.31`).

Each message tells the agent what you're looking at: the file and where
the cursor is, what's selected (in visual mode, or a VS Code selection),
and the other files open (`agent-context = false` stops this). Type `@` in
the box to pick a file to mention: its path goes in, and the file goes with
the message.

Images go with a message too, for agents that take them (Claude Code
does). `<C-v>` in the box pastes an image from the clipboard (a screenshot
copied with ⌃⇧⌘4, say); drop an image file on the sidebar (the terminal
pastes its path) and it goes in the same way. Either shows in the box as
`[Image #1]`: take that out and the image isn't sent. Another file dropped
on the sidebar is mentioned (`@path`). Image files dropped anywhere go to
the agent's box while its sidebar is shown. An image can be 5 MB at most.

ferra also gives the agent tools of its own, as Claude Code's IDE
extensions do:

| Tool | What it does |
|------|--------------|
| `editor_state` | What's open and selected, the symbol the cursor's in, the lines on screen, the last places changed, what's selected in the Problems panel and the Search and Source Control views, a merge's conflicts, and the terminal |
| `read_buffer` | A file as the editor has it, unsaved changes and all |
| `read_terminal` | The terminal panel's text (scrollback too) and what's running in it |
| `buffer_changes` | Your changes as a diff: a file as the editor has it (unsaved edits too) against the saved file, or against git ("review what I wrote") |
| `edit_buffer` | Replaces text in a file's buffer (one change, or several as one): you see it as it happens, `u` undoes it, and it's saved unless you had unsaved changes there. Its answer says what the language server finds wrong in the file afterwards |
| `create_file`, `close_file` | Makes a new file; closes a file's buffer |
| `show_locations` | Puts a list of places in the panel's Locations tab, for you to step through |
| `move_file` | Moves or renames a file, the language server updating its imports first (undoable edits) and its buffer following |
| `get_diagnostics` | The language servers' errors and warnings |
| `lsp_definition` | Where a symbol's defined (or its type, implementations, declaration) |
| `lsp_references`, `lsp_hover`, `lsp_symbols` | Its uses (or the functions that call it, or that it calls), its type and docs, a file's or the project's symbols |
| `lsp_rename`, `lsp_code_actions`, `lsp_apply_code_action`, `lsp_format` | Renaming everywhere, fixes and refactors (with no line: the file's own, such as organize imports and fix all), formatting, by the language server |
| `language_servers` | Which language servers are running, busy, missing or stopped (and why), and what they've logged |
| `open_file` | Shows you a file |

The agent's told to prefer them to its own Read, Edit and Write tools and
to searching. Files it opened only to read or ask about close when its turn
ends (not ones with tabs or unsaved changes). The chat names them in words ("References to area",
"Edit src/main.rs"). They're served while the agent runs,
on a socket only you can use, through `ferra --mcp-bridge`, which the agent
starts; the agent asks your permission to use them as for its own tools.

## Git

In a git repository, the gutter marks what's changed since you last
staged (`git add`), as VS Code's does: a green bar beside added lines, a
blue one beside changed lines, and a red mark where lines were removed.
They follow your edits as you type. To mark what's changed since the
last commit instead, so staged changes keep their marks until they're
committed, set `git-base = "head"` under `[editor]` (or `:set
git-base=head`); `]c`, `[c` and the status line's counts follow it.

```text
   1▎fn main() {          (changed)
   2▁    let a = 1;       (lines removed below)
   3     let b = 2;
   4▎    let c = 3;       (added)
```

| Keys / command | Action |
|----------------|--------|
| `]c` `[c` | Next / previous change (with a count, that many on) |
| `:git_refresh` | Read the gutter's base (what's staged, or `HEAD` with `git-base = "head"`) again (also done on save, when the terminal regains focus, on leaving the terminal panel and, with `watch-files`, as soon as git's heard changing the repository) |

The status line shows the branch and the file's changed lines (`⎇ main
+1 ~1 -1`); it's the `git` element of `statusline-layout`.

Resting the cursor on a line in normal mode shows who last changed it,
after it in grey, as VS Code's GitLens does:

```text
   12     let files = parse(args);  Jon Watkins, 3 days ago • Parse the command line
```

It counts your unsaved edits (a line you've added says `You • not
committed yet`), runs in the background, and goes while you type.
`:git_blame` (or `git-blame = false`) turns it off.

### In the sidebar

The file tree colours changed files and shows git's letter beside them (`M`
modified, `A` added, `U` untracked, `!` a conflict), and tints folders with
changes inside. The sidebar's **Git** tab (`<Tab>` in the sidebar, or
`:git_view`) is Source Control, as in VS Code:

```text
  Files   Git
 SOURCE CONTROL        ⎇ main
 STAGED (1)
  M lib.rs  src
 CHANGES (1)
  U notes.md

 s stage  u unstage
 x discard  c commit
```

| Keys (in the Git tab) | Action |
|-----------------------|--------|
| `j` `k` | Select a file |
| `<CR>`, click | Its change side by side (see below) |
| `o` | Open the file |
| `s` / `u` | Stage / unstage it |
| `S` / `U` | Stage / unstage everything |
| `x` | Throw away its unstaged changes (asks first; an untracked file is deleted) |
| `c` | Commit what's staged: asks for the message |
| `R` | Read git's status again |

### The git view

`<Space>g` (or `:git`) opens a full-screen git view, in the style of
lazygit, over the editor; `q` closes it.

```text
╭ [1] Files ───────────╮╭ [4] long.txt (unstaged) ─────────────╮
│ STAGED (1)           ││ @@ -1,6 +1,6 @@                       │
│  M long.txt          ││  line 2                               │
│ CHANGES (1)          ││ -line 3                               │
│  M long.txt          ││ +LINE 3                               │
╰──────────────────────╯│  line 4                               │
╭ [2] Branches (2) ────╮│                                       │
│ * main               ││                                       │
│   feature            ││                                       │
╰──────────────────────╯│                                       │
╭ [3] Commits ─────────╮│                                       │
│ f165f72 thirty lines ││                                       │
╰──────────────────────╯╰───────────────────────────────────────╯
 j/k hunks  s stage the hunk  ⌃d/⌃u scroll  Esc back  q close
```

The right-hand panel shows the diff of what's selected: a file's unstaged
or staged changes, a commit, or a branch's log. The code in it is
highlighted in its file's language, added and removed lines tinted (the
theme's `ui.git.side.added` and `ui.git.side.removed`, as side by side)
with the `+` or `-` in the diff's colour; a file in no language is coloured
as a plain diff.

To stage only some of a hunk, `<CR>` on it picks lines, as lazygit does:
`j` `k` move between its added and removed lines (marked `▌`), `v`
starts a range (within the hunk), and `s` stages them (`u` unstages,
in a staged change). The rest stays as it was: a removed line you leave
out stays in, and an added one stays out. You keep picking in what's
left; `<Esc>` goes back to hunks.

| Keys (in the git view) | Action |
|------------------------|--------|
| `1` `2` `3` `4`, `<Tab>` `<S-Tab>`, click | Go to a panel |
| `j` `k`, click | Move (between hunks, in a file's diff) |
| `<CR>`, `l` | Into the file's diff, to pick hunks; on a hunk, pick lines in it |
| `<Esc>`, `h` | Back out of a range of lines, picking lines, the diff (or close the view) |
| `s`, `<Space>` | Stage the file (or unstage a staged one), the hunk, or the lines picked |
| `u` | Unstage the file, the hunk, or the lines picked |
| `a` / `A` | Stage / unstage everything |
| `x` | Discard the file's unstaged changes (asks first) |
| `c` | Commit what's staged (asks for the message) |
| `<C-d>` `<C-u>`, `J` `K`, the wheel | Scroll the diff |
| `R` | Read everything again |
| `f` / `p` / `P` | Fetch / pull / push, in the background |
| `<CR>`, `<Space>` (on a branch) | Switch to it |
| `n` | Make a branch where you are, and switch to it (asks for the name) |
| `d` / `D` | Delete the selected branch (asks first) / even if it isn't merged |
| `C` | Amend the last commit: what's staged goes into it, and its message opens to edit (says if it's been pushed) |
| `z` | Stash every change, untracked files too (asks for an optional message) |
| `Z` | Pick a stash to put back (it's dropped once it's back) |
| `H` | The selected file's history, in place of the commits; `H` or `<Esc>` there goes back to the whole log |
| `B` | The selected file's blame: who last changed each line |
| `v` | The selected file's change side by side |
| `M` | Merge the selected branch into the current one (asks first); while a merge has conflicts, abort it (asks first) |
| `q` | Close |

Fetching, pulling and pushing run in the background with git's progress
as the message (`Pushing: Writing objects: 45%`); the first push of a
branch sets its upstream, as `git push -u` does. They use your credential
helpers and ssh agent, and fail with a message rather than wait for a
password to be typed. Stashing and putting a stash back are refused
while buffers have unsaved changes, as switching branch is; open files
show the result. The sidebar's Git tab takes `f`, `p`, `P`, `C`, `z`
and `Z` too,
`:git_branch` picks a branch to switch to from anywhere, and the status
line shows how far ahead and behind its upstream the branch is (`⎇ main
↑2 ↓1`). Switching is refused while buffers have unsaved changes; after
it (and a pull), open files show what's now on disk.

A file's history lists the commits that changed it, newest first,
following it back through renames, and each shows only what it did to
that file (a rename as one). `<Space>l` (or `:git_history`) opens it for
the file you're editing; `:git_history path` for any file in the
repository.

A file's change side by side, as VS Code shows it (`<CR>` or a click
in the Git tab, `v` here, `:git_diff` for the file you're editing): the
version before on the left and after on the right (what's staged and
your working copy, or for a staged change `HEAD` and what's staged),
unchanged lines level, changed ones coloured, and `╱` filler where one
side has lines the other hasn't. Both sides are highlighted. `]c` and
`[c` jump between changes, `<CR>` opens the file at that line, and
`<Esc>` goes back. It's read-only for now.

`<Space>B` (or `:git_blame_view`) shows the whole file you're editing
with who last changed each line, as it is now (lines you've changed say
`Not committed`). Each run of lines from one commit is headed by its
summary, author and age, with a bar down it coloured by how recent the
change is among the file's (brightest for the newest; `ui.git.blame.*`
in the theme). The code is highlighted, the selected line's commit is
picked out, and its hash, author and date are along the bottom. `<CR>` opens that commit's diff, `H` the
file's history, and `<Esc>` goes back to where you were.

### Merge conflicts

When a merge (`M` on a branch, or a pull) stops on conflicts, the files
in conflict are listed first, under **Merge conflicts**, in the git view
and the sidebar's Git tab, the Files panel says `(merging)`, and the
status line says `merging`. `<CR>` on one opens it at its first
conflict. Each conflict is tinted, our side (the current branch's) and
theirs (the one merged in) in different colours, with a note on its
markers saying which keys keep which:

```text
   3 <<<<<<< HEAD          current change · <Space>co keep · <Space>cb keep both
   4     let x = 3;
   5 =======
   6     let x = 2;
   7 >>>>>>> feature       incoming change · <Space>ct keep
```

| Keys / command | Action |
|----------------|--------|
| `]x` `[x` | Next / previous conflict (with a count, that many on) |
| `<Space>co` | Keep ours (the current change) |
| `<Space>ct` | Keep theirs (the incoming change) |
| `<Space>cb` | Keep both, ours first |

Each is one undo step, and the cursor has to be in the conflict (on
a marker or either side). The status line counts the conflicts left in
the file (`merging !2`); you can also just edit the text and delete the
markers yourself. Save, then stage the file (`s`): it's refused while
markers are left or the buffer is unsaved. Once every file's staged,
`c` commits the merge with git's message (`Merge branch 'feature'`) to
edit. `M` aborts the merge instead, putting everything back as it was
before it. A rebase's conflicts are marked and resolved the same way,
though rebases aren't run or continued from ferra yet.

`git = false` turns all of this off. ferra runs the `git` command, so it
needs git installed; commits run your hooks, and their errors show as
messages.

## Windows

| Keys / command | Action |
|----------------|--------|
| `<C-w>v`, `:vs [file]` | Split side by side (optionally opening a file) |
| `<C-w>s`, `:sp [file]` | Split top and bottom |
| `<C-w>h` `j` `k` `l` (or arrows), `<C-w>w` | Move to the window in that direction / the next one |
| `<C-w>c`, `:close` | Close the window (its buffer stays open) |
| `<C-w>o`, `:only` | Close every other window |
| `<C-w>+` `<C-w>-` | Taller / shorter by [count] lines (`5<C-w>+`) |
| `<C-w>>` `<C-w><` | Wider / narrower by [count] columns |
| `<C-w>_` `<C-w>\|` | As tall / as wide as possible (or [count] lines / columns) |
| `<C-w>=` | Make every window the same size |
| `<C-w>x` | Swap with the next window in the row or column |
| `<C-w>r` `<C-w>R` | Rotate the windows in the row or column down / up |
| `<C-w>H` `J` `K` `L` | Move the window to the far left / bottom / top / right (full height or width) |
| `:resize N`, `:res +N`, `:res -N` | Set the height, or change it (`:resize` alone: as tall as possible) |
| `:vertical resize N` | The same for the width (`:vert res +5`) |
| `:q`, `<C-w>q` | Close the window; quits from the last one |
| `:qa` | Quit (refuses while any buffer has unsaved changes; `:qa!` doesn't) |

Each window has its own cursor and scroll position, so two windows can show
different parts of the same file. Edits show up in every window on that
buffer.

Along the bottom of the screen is the status bar, as in VS Code: one
coloured bar the full width, under the activity bar and the sidebar too.
On the left, the mode, the git branch, the file's errors and warnings and
its name (`●` when it has unsaved changes); on the right, the cursor's
line and column, the indentation, the encoding, the line endings and the
language:

```text
 NORMAL  ⎇ main  ⊗ 0  ⚠ 1  src/main.rs ●    Ln 12, Col 5  Spaces: 4  UTF-8  LF  Rust
```

Its items do things when clicked, as in VS Code: the branch picks
another, the errors and warnings list them, `Ln 12, Col 5` asks for a
line to go to (`12`, or `12:5`), `Spaces: 4` changes the indentation,
`UTF-8` the encoding the file is saved in, `LF` its line endings
(`:line_ending crlf`), and the language picks another for the buffer
(`:language toml`; `:language auto` goes back to what its name says). The
file's name shows it in the sidebar, and a language server's progress
opens `:lsp`.

With `icons = "nerd"` its icons are VS Code's own. Its colour is the
`ui.statusbar` scope.

`statusline-style = "classic"` words it tersely instead (`12:5`, the
encoding only when it isn't UTF-8, errors as `E1 W2` only when there are
some), in the `ui.statusline.*` colours. And `statusline = "windows"` gives
every window its own status line, as Neovim does: the active one shows the
mode and is highlighted, the others show their file and cursor position,
dimmed. Between stacked windows the status line takes the place of the
separator, so it costs no space.

What the status bar (or the active window's status line) shows is up to
you, as in Helix: list elements for its left, center and right.

```toml
[editor.statusline-layout]
left = ["mode", "file-base-name", "modified"]
center = ["file-type"]
right = ["file-line-ending", "separator", "position-percentage", "position"]
```

Elements: `mode`, `file-name` (shortened from the left to fit),
`file-base-name`, `modified`, `position`, `position-percentage`,
`total-lines`, `file-type`, `file-encoding` (in the classic style, only
when not plain UTF-8), `file-line-ending`, `indent` (`Spaces: 2`, or
`2 spaces` in the classic style), `diagnostics`, `git`, `lsp-progress`,
`pending-keys`,
`recording`, `separator`, `spacer`, and `plugin:<name>` for what a Lua
plugin's `editor.status` function returns (see [Lua plugins](#lua-plugins)).
Elements with nothing to show take no space.

Window sizes are kept as proportions, so they survive resizing the terminal.
Splitting or closing a window evens out its neighbours again, as Vim does.

## Files

| Command | Action |
|---------|--------|
| `:w` / `:w path` | Save, or write to `path` (a scratch buffer adopts it) |
| `:wq`, `:x`, `ZZ` | Save and quit (`:x`/`ZZ` only write if there are changes) |
| `:q` | Quit; refuses if there are unsaved changes |
| `:q!`, `ZQ` | Quit, discarding changes |
| `:e path` / `:e!` | Open a file in a new buffer (or switch to it) / reload the current one (`u` brings back what it discarded) |
| `:checktime` | Check every open file for changes made by other programs |
| `:fenc`, `:fenc utf-8` | Show the file's encoding, or convert it (saved on `:w`) |
| `:indent`, `:indent tabs` / `2` / `auto` | Show how the buffer indents, or set it (see Indentation) |

A trailing `!` overrides safety checks: unsaved changes, a file that changed
on disk since it was read, writing over an existing file, or writing a file
whose permissions make it read-only (`:w` refuses one, as Neovim does). Such a
file shows `[RO]` from when it's opened (a lock with Nerd Font icons) after its
name in the status line, on its tab and in the file tree, and the open message
says `[readonly]`; you can still edit it, and `:w!` still writes it. Changing
its permissions while it's open updates the mark at the next check. Saves are
atomic and keep line endings (LF/CRLF), a missing final newline, file
permissions and symlinks. Hard-linked files, files owned by someone else,
and files in read-only directories are saved in place, so every name still
sees the change and the owner stays the same (the original is backed up
until the write succeeds).

Files keep their encoding. A byte-order mark (UTF-8 or UTF-16) is
recognised and kept; otherwise valid UTF-8 is UTF-8, and anything else is
read as Windows-1252 (Latin-1 plus a few symbols), set by
`fallback-encoding` under `[editor]` (`"shift_jis"`, `"gbk"`..., or
`"utf-8"` to refuse such files). The encoding shows in the status line when
it isn't plain UTF-8, and saving writes it back the same way. A character
the encoding can't hold stops the save with a message (convert with
`:fenc utf-8`), so nothing is silently replaced.

When another program changes an open file (git, a formatter, a tool
editing alongside you), the editor hears about it from the system and
checks it straight away if you're idle in normal mode (otherwise as soon as
you are), and also when its terminal comes back into focus or you switch to
that buffer. On a network filesystem the system may not say, so focus and
switching buffers are what notice there. A buffer without unsaved changes reloads itself,
keeping the cursor and marks (`u` undoes the reload). One with unsaved
changes keeps them and warns you: `:e!` loads the new version, `:w!` keeps
yours. Git is listened for the same way: staging, committing or switching
branches in another terminal shows in the gutter, the status line and
Source Control a moment later. `watch-files = false` leaves it to focus,
buffer switches and `:checktime`.

Search patterns use Rust [regex syntax](https://docs.rs/regex/latest/regex/#syntax),
plus Vim's `\<` and `\>` word boundaries. Case is "smart" by default
(case-sensitive only if the pattern has a capital letter). Matches stay
highlighted until `:noh` or `<Esc>` in normal mode. See `[editor.search]` in the defaults.

Any command can also be run by name, e.g. `:goto_line 10`, or `:42` to jump
to a line.

## Syntax highlighting

Markdown, TOML, JSON, YAML and Bash are highlighted with tree-sitter out
of the box. Every other language is a language pack from the [plugin
directory](https://github.com/JonWatkins/ferra-plugins): Rust, Python,
JavaScript (with JSX), TypeScript and TSX, Go, C, C++, HTML, CSS, Ruby,
Java, PHP, Elixir, Lua, Zig, Nix and Dockerfile so far. Open a file of one
of those and ferra offers its pack (`y` installs it, see [Installing
plugins](#installing-plugins)); or `:plugin_install rust`. A pack brings
the language's highlighting, indentation, comments and language server
settings. The status line shows the language.

Languages inside other languages are highlighted too: Markdown's bold,
italics, links and code spans, fenced code blocks in their own language
(` ```rust `, ` ```py `), `<script>` and `<style>` in HTML, and the
contents of Rust macro calls.

Each file's syntax tree is kept and updated as you edit, and only the lines
on screen are highlighted, so typing stays instant in files of tens of
thousands of lines.

A file's language comes from its name (`Makefile`, `.bashrc`), its extension,
or for scripts without one, the `#!` line (`#!/usr/bin/env python3`). The
rules are the `[languages]` table in the config, so you can add your own:

```toml
[languages.python]
extensions = ["py", "pyi", "star"]   # replaces the list, so keep the defaults

[languages.bash]
file-names = [".bashrc", "my-tool"]
```

A language can also set `tab-width`, `shift-width`, `expand-tab`, `auto-indent`,
`text-width`, `auto-wrap`, `format-on-save`, `format-program`, `path` and `suffixes-add` for its buffers, over `[editor]` (a buffer's
`:setlocal`, or a `:set` in it, still wins). By default Go and Makefiles
indent with tabs, and commit messages (`COMMIT_EDITMSG`) wrap at 72 as
you type:

```toml
[languages.python]
options = { tab-width = 4, text-width = 88 }
```

Languages without a built-in grammar (`make`, `git-commit`, or ones you
add) aren't highlighted, but still get their comment marker and options.

Colours are theme scopes (`keyword`,
`function`, `string`, `comment`, `type`...), each falling back to its
parent, so `function.method` uses `function` unless you set it:

```toml
[theme]
"keyword" = { fg = "#ff79c6", modifiers = ["bold"] }
"comment" = "#6272a4"
```

Turn it off with `syntax-highlighting = false` under `[editor]`.

## Language servers

ferra talks to language servers for errors and warnings as you type, and
to show and go to what the cursor is on. It
doesn't install them: each language names its server in the `[languages]`
table, and ferra starts it when you open a file in that language, in the
project's root (the nearest folder with one of the server's `roots`, such
as `Cargo.toml`, else the one with `.git`). The servers the built-in
languages and the language packs use (most of these languages are packs:
see [Syntax highlighting](#syntax-highlighting)):

| Language | Server | Install |
|----------|--------|---------|
| Rust | `rust-analyzer` | `rustup component add rust-analyzer` |
| Python | `pyright-langserver` | `npm i -g pyright` |
| JavaScript, TypeScript, TSX | `typescript-language-server` | `npm i -g typescript typescript-language-server` |
| Go | `gopls` | `go install golang.org/x/tools/gopls@latest` |
| C, C++ | `clangd` | Xcode tools, or `brew install llvm` |
| Bash | `bash-language-server` | `npm i -g bash-language-server` |
| TOML | `taplo` | `cargo install taplo-cli --features lsp` |
| JSON, HTML, CSS | `vscode-json-language-server`, ... | `npm i -g vscode-langservers-extracted` |
| YAML | `yaml-language-server` | `npm i -g yaml-language-server` |
| Markdown | `marksman` | `brew install marksman` |

If a server isn't installed, opening such a file says so once, quietly,
and everything else works as before. `:lsp` lists the servers: running
(and what they're busy with), starting, stopped (and why) or not found.
While a server works, the status line says what on (`rust-analyzer:
Indexing 45%`). `:lsp-restart` restarts the buffer's server (or `:lsp-restart
gopls`, or `all`), for one that's stuck or stopped or whose config you
changed, and tries again servers that weren't found, so one installed
since starts without restarting ferra. A server that stops by itself is
started again, unless it's stopped five times in three minutes; then it's
left stopped until `:lsp-restart`.

Problems are underlined, with the line number coloured and the first one's
message after the line (`● expected i32, found &str`). `]d` and `[d` go to
the next and previous one and show its message in full; the status line
counts errors and warnings (`E1 W2`).

`K` shows what the server knows about the symbol under the cursor (its
signature and documentation) in a popup, with code highlighted in its
language; `K` again scrolls a long one, and any other key closes it.
`gK` (VS Code's keys: `Ctrl+K Ctrl+V`), or a click on the **⧉ split** chip on
its border, opens it in a split beside the code instead: a read-only buffer
(`[hover] name`) that stays while you work, where `/` searches and text can
be selected and copied. Another hover opened that way replaces its text;
closing the window (`:q`, `Ctrl+W`) closes it.
`gd` goes to the definition, `gD` the declaration and `gy` the definition
of its type; `gr` lists the references and `gI` the implementations (of a
trait or interface). A single place is gone to straight away, opening its
file if need be; several are listed in a picker, with each line's text.
Each go-to is a jump, so `<C-o>` comes back.

In insert mode the server's completions come up as you type: after two
letters of a word, or a character it completes after (`.`, `::`). The menu
shows each with its type or kind, the letters typed picked out. Nothing
goes in until you choose: `<C-n>` and `<C-p>` put the items in turn,
`<Tab>` or `<C-y>` takes the chosen one (or the first), and `<C-e>` puts
back what you typed. The item chosen with `<C-n>` has its documentation
beside the menu (with its full signature, when the menu cuts it short).
Typing more of the word narrows the list (those
starting with what you typed first); anything else (a space, `<Esc>`,
moving) closes it. Taking an item also makes the edits that come with it,
such as rust-analyzer adding `use std::collections::HashMap;`. Set
`auto-complete = false` under `[editor]` to have it only on `<C-Space>`
or `<C-x><C-o>`. `<C-n>` without the menu up still completes words from
the buffers, as in Vim.

Some items are **snippets** with places to fill in, such as a call's
arguments (`area(width, height)`). Taking one puts the cursor on the
first: with VS Code's keys its placeholder is selected, and with Vim's
you're in insert mode at its start with it drawn as selected. Either way,
typing replaces it, and so does `<BS>`/`Backspace`. `<Tab>` goes on to the
next place and `<S-Tab>`/`Shift+Tab` back. A place that comes up twice
(`$1 == $1`) changes in both as you type. The last `<Tab>` leaves the
cursor at the snippet's end (or where the server wants it), and then
`<Tab>` indents again. Moving out of the snippet, `<Esc>` or leaving insert
mode ends it too. While it lasts, its places are drawn with
`ui.snippet.placeholder`. `.` puts the snippet back as you filled it in.
`snippet_next` and `snippet_prev` are the same moves as commands, to bind.

Typing a call (`area(`) shows its signature above the line, with the
argument you're on picked out and its documentation below; it follows
as you type the arguments, and goes when the call's closed or you leave
insert mode. `<C-s>` asks for it anywhere in a call. A function with
overloads says which one it's showing at the popup's bottom edge (`1/2`);
`<C-s>` while it's up shows the next, and typing on keeps to the one you
picked.

`:format` (or `:fmt`) has the server format the file, as one change (`u`
undoes it), keeping the cursor on its text. Given lines (`:'<,'>format`
from a visual selection, `:5,10format`), it formats only those, if the
server can format part of a file (`gq` does the same). To format on every save, set
`format-on-save`, for one language or all:

```toml
[languages.rust]
options = { format-on-save = true }   # or format-on-save = true in [editor]
```

Saving waits up to 2 seconds for the server; if it can't format (none
running, an error, too slow), the file is saved as it is and the message
says why.

`<F2>` (or `<Space>n`) renames the symbol under the cursor: it starts
`:rename` with the current name for you to edit, and on `<CR>` the server
changes it everywhere it's used, in this file and others. Each file's
changes are one undo step; files that weren't open are opened in the
background and left unsaved, as the message says, so `:wa` saves them
(or `:b` to look first).

Resting the cursor on a symbol in normal mode highlights its other uses
in view (`highlight-references = false` under `[editor]` turns it off).

Inlay hints show what a server knows but the code doesn't say, in grey in
the text: variables' types, parameters' names, closing labels (`let
files: Vec<PathBuf> = cli::parse(args: …)`). They're asked for once
you've paused typing, for the lines on screen and a screen either side
(and again as you scroll further), so a huge file is no slower; they
move with your edits in between, and take room like
text: lines wrap around them, and the cursor, clicks and `gj`/`gk` step
over them. `:inlay_hints` (or `inlay-hints = false`) turns them off; their
colours are `ui.virtual.inlay-hint.type` and `.parameter`.

`<Space>d` lists this file's errors and warnings in a picker, errors
first, to filter and go to; `<Space>D` lists every open file's and those
the servers have found in files that aren't open (rust-analyzer checks
the whole crate on `:w`). Opening one of those shows its diagnostics
straight away.

`<Space>s` lists the file's symbols (`area`, "method in Circle") in a
picker, to filter and go to; `<Space>S` searches the whole project's, the
server looking again as you type. Either is a jump, so `<C-o>` comes back.

`<Space>a` lists what the server can do at the cursor, or for the
selection in visual mode: quick fixes for the diagnostics there
(rust-analyzer's "Import `std::collections::HashMap`"), and refactors
(TypeScript's "Convert parameters to destructured object", gopls's "Add
test for Area"). Choosing one makes its changes, in any files it names,
as with rename.

With `code-action-sign = true` under `[editor]`, a `◆` in the gutter, left
of the line number, says `<Space>a` would find something: once the cursor
has rested a moment on a line (in normal mode, or between keys with VS
Code's), the server's asked, and asked again when its diagnostics change,
as a quick fix comes with its error. Moving off the line or editing hides
it until the server's asked again. Without line numbers it goes after the
line's text. Its colour is `ui.gutter.code-action`. It's off by default,
as it's one more request each time the cursor stops.

Some servers check more when you save: rust-analyzer finds syntax errors
as you type, but type and borrow errors come from `cargo check`, which it
runs on `:w`. And it only checks files that are part of a crate (in the
module tree from `main.rs` or `lib.rs`); for others it says "This file is
not included in any crates".

```toml
[languages.python]
language-server = { command = "pylsp" }          # another server

[languages.json]
language-server = { command = "vscode-json-language-server", args = ["--stdio"],
                    settings = { json = { validate = { enable = true } } } }

[languages.yaml]
language-server = { enabled = false }            # off for one language
```

`settings` are the server's own settings, as in its documentation. Turn
them all off with `lsp = false` under `[editor]`.

## Configuration

### The settings editor

`:settings` (or the activity bar's gear, or File → Settings) opens every
`[editor]` option in the windows' place, as VS Code's Settings does: the
categories down the left, each setting's name, description and value on
the right. A bar left of a name marks one changed from its default.

```text
 Settings                                              1 changed
 ⌕  Search settings (/)
────────────────────────────────────────────────────────────────
 Editing         │▎Tab Width
 Display         │ Width of a tab stop, and of one indent level.
 Workbench       │  2
 Search          │
 Files           │ Expand Tab
 …               │ Indent with spaces (true) or tab characters…
                 │  [✓] on
 ↵ change  h/l choose  u reset  / search  Tab categories  e config.toml  q close
```

`j`/`k` move through the settings, `<Tab>` to the categories and back.
`<CR>` (or `<Space>`, or a click on the value) flips a switch, takes the
next choice, or starts typing a number or text (`<CR>` sets it, `<Esc>`
doesn't); `l`/`h` take the next and previous choice, and step a number up
and down (`+`/`-` too). `u` puts a setting back to its default. `/`
searches every setting's name and description (`:settings tab` opens it
searching for "tab"); `<Esc>` in the box clears it. `e` opens
`config.toml` itself, for what the editor doesn't do (the status line's
lists, languages, the theme, keys), and `q` or `<Esc>` closes it. Opening a
file closes it too.

A change applies at once, as `:set` would, and is saved to `config.toml`
straight away: the file's comments and order stay as they were, and a
setting put back to its default is taken out of it. The descriptions are
the comments in [the defaults](../src/config/default.toml). Its keys are
in `[keys.settings]`, its colours the `ui.settings.*` scopes.

### The keybinding editor

`:keybindings` (or File → Keyboard Shortcuts, `K` in the settings editor,
`Ctrl+K Ctrl+S` with VS Code's keys) lists every command with its keys,
the mode they're for and where they come from: the keymap, your
`[keys]` ("user"), a plugin, or one of the keymap's you took away
("removed"). Commands without keys are listed too, so anything can be
bound.

```text
 Keyboard Shortcuts                                     5 of 683
 ⌕  write
────────────────────────────────────────────────────────────────
 Command                         Keys          Mode       Source
 write                           ⌃S            insert     keymap
 write                           ⌃K            visual     user
 write_all                       —
 Save the file, or write to [path] (! to overwrite)
 ↵ change  a add  d remove  u reset  / search  r search by keys  q close
```

`/` searches commands and their descriptions (`:keybindings save` opens
it searching); `r` searches by pressing keys instead, listing every
binding they start. `<CR>` (or a click on the selected row) changes the
binding: press the new keys, then `<CR>` to keep them or `<Esc>` not to.
While you press them, any other binding in that mode they'd clash with
(the same keys, or a sequence one starts) is shown, and keeping them
says what they were taken from. `a` adds keys besides the command's
others, `d` takes a binding away, `u` puts back the keymap's, and `e`
opens `config.toml`. A command without keys is bound in the mode you
rest in (normal with Vim's keys, insert with VS Code's).

Changes take effect at once and are saved to `config.toml`'s
`[keys.<mode>]`, keeping the file's comments: a new binding is
`"<C-j>" = "join_lines"`, and one of the keymap's taken away is
`J = ""`. A plugin's keys are changed in the plugin. Its own keys are in
`[keys.keybindings]`.

### Colour themes

`:theme` (File → Color Theme…) lists the colour themes: ferra's own,
Ferra Dark, and those of the theme packs you've installed. Each is shown
as the selection moves to it; `<CR>` keeps it (saved to `config.toml` as
`color-theme`), `<Esc>` puts back the one you had. The last entry, Browse
more themes…, lists the plugin directory's theme packs
(`:plugin_browse theme`), such as Daybreak, a light theme, and Ember, a
warm dark one; install one and it's in the list. `:color_theme id` picks
one by its id.

A theme's colours go over ferra's own, so a pack needn't set every scope,
and your own `[theme]` goes over the theme. To make one, see
[Writing a plugin](https://github.com/JonWatkins/ferra-plugins#writing-a-plugin)
in the plugin directory: a theme pack is a `ferra-plugin.toml` with
`[themes.<id>]` and a file of `"scope" = style` lines.

### The config file

Create `~/.config/ferra/config.toml` (or under `$XDG_CONFIG_HOME`).
It's merged over [the defaults](../src/config/default.toml), which document
every option. Example:

```toml
[editor]
tab-width = 2
shift-width = 0             # columns per indent level; 0 for tab-width
expand-tab = true           # indent with spaces; false for tabs
detect-indent = true        # but indent each file the way it already is
auto-indent = true          # indent new lines (by the language's rules where it has them)
wrap = false                # scroll long lines sideways rather than wrapping them
wrap-marker = ""             # no ↪ before wrapped lines' later rows
text-width = 72             # the width gq and gw reflow to
auto-wrap = "comments"      # break lines typed past text-width: "off", "comments", "all"
line-numbers = "absolute"   # "absolute" | "relative" | "none"
scroll-off = 8
statusline = "windows"      # a status line under each window, not one bar
key-timeout = 500           # ms to wait for the rest of a sequence (j of jk)

[editor.cursor-shape]
insert = "underline"

[theme]
"ui.statusline.normal" = { fg = "black", bg = "#ff79c6", modifiers = ["bold"] }

[keys.insert]
"jk" = "normal_mode"

[keys.normal]
"<C-q>" = "quit"
"x" = ""                    # unbind a default
```

Any `[editor]` option can also be changed while running with `:set`, by
its name in the config (nested ones with a dot), Vim-style:

| Command | Does |
|---------|------|
| `:set tab-width=2`, `:set line-numbers=absolute` | Sets an option |
| `:set expand-tab`, `:set noexpand-tab`, `:set expand-tab!` | Turns a switch on, off, or over |
| `:set scroll-off+=2` | Adds to (or `-=` takes from, `^=` multiplies) a number |
| `:set path+=src/**`, `:set sua-=.py` | Appends an item to (or `-=` removes one from, `^=` puts one first in) a comma list: `path`, `suffixes-add` |
| `:set fp=fmt\ -w\ 60`, `:set fp="fmt -w 60"` | A value with spaces: a backslash before each, or in double quotes |
| `:set tab-width?` | Shows an option |
| `:set tab-width&` | Puts back its default |
| `:set` | Lists the options you've changed |

Several can go on one line (`:set ts=2 et`), and Tab completes names.
Vim's names work for the common ones: `ts`, `sw`, `et`, `ai`, `so`, `cul`,
`hls`, `ws`, `tw`, `pa`, `sua`, `nu`/`rnu` (for `line-numbers`) and `ic`/`scs` (for
`search.case`). Changes last until ferra quits; put them in the config to
keep them.

As in Vim, some options can also be set for one window or one buffer:
`:setlocal nowrap` in a split leaves other windows wrapping, and
`:setlocal ts=2` applies to this buffer wherever it's shown. Windows have
their own `wrap`, `wrap-indent`, `wrap-marker`, `line-numbers`,
`fold-column`, `cursorline` and `scroll-off` (a split
starts with those of the window it came from); buffers their own
`tab-width`, `shift-width`, `expand-tab`, `auto-indent`, `text-width`, `auto-wrap`,
`format-on-save`, `format-program`, `path` and `suffixes-add`. `:set` changes an option
everywhere (and drops this window's or buffer's own value), `:setglobal`
only where there's no value of its own, and `:setlocal` alone lists this
window's and buffer's own values. Lists are written as in the config, without spaces
(`:set statusline-layout.right=["position"]`).

With `jk` bound in insert mode, typing `j` waits up to `key-timeout`
milliseconds for the `k`; after that the `j` is typed as text. A key bound
both on its own and as the start of a longer binding (`g` and `gg`) runs the
short binding when the timeout passes. Alt keys you haven't bound act as
Esc followed by the key, since terminals send them the same way, so a fast
`<Esc>j` is never mistaken for Alt+j.

In terminals with the kitty keyboard protocol (kitty, WezTerm, foot,
Ghostty, Alacritty, recent iTerm2), ferra asks for it, so keys arrive
unambiguously: a fast `<Esc>j` doesn't run a bound `<A-j>` either, and
`<C-i>` and `<C-m>` can be bound apart from `<Tab>` and `<CR>` (unbound,
they act as those, and `<C-[>` is always `<Esc>`). `kitty-keyboard = false`
turns it off.

### Hooks

Run commands when something happens:

```toml
[hooks]
before-save = ["trim_trailing_whitespace"]
```

Events: `opened`, `before-save`, `after-save`, `mode-changed`,
`buffer-changed`. A `before-save` command that fails cancels the save.
The save hooks run on your saves only: files the coding agent saves
don't run them (or Lua plugins' save hooks), since they act on the
buffer in front of you, and would change the agent's text behind its back.

## Lua plugins

Put Lua files in `~/.config/ferra/plugins/` (loaded in name order,
after `~/.config/ferra/init.lua`). Plugins register commands,
hooks and key bindings through the global `editor` table:

```lua
-- ~/.config/ferra/plugins/todo.lua
editor.command("todo", "Insert a TODO comment above the cursor", function(ctx)
  local row = ctx:cursor()
  local indent = ctx:line(row):match("^%s*")
  ctx:insert_line(row, indent .. "// TODO: ")
end)
editor.map("normal", "<Space>t", "todo")

editor.on("before-save", function(ctx, event)
  for row = 1, ctx:line_count() do
    ctx:set_line(row, (ctx:line(row):gsub("%s+$", "")))
  end
end)
```

`editor.command(name, [description,] fn)`, `editor.on(event, fn)`,
`editor.map(mode, keys, command)` and `editor.status(name, fn)` are
available while loading. A status function returns text for the status
line; put it in the layout as `"plugin:name"`:

```lua
editor.status("words", function(ctx)
  local n = 0
  for _ in ctx:text():gmatch("%S+") do n = n + 1 end
  return n .. " words"
end)
```

```toml
[editor.statusline-layout]
right = ["plugin:words", "position"]
``` Callbacks get
a `ctx`:

| `ctx` method | |
|--------------|---|
| `line(row)`, `line_count()`, `text()` | Read the buffer (rows and columns start at 1) |
| `set_line(row, text)`, `insert_line(row, text)`, `delete_line(row)`, `insert(text)` | Edit it (undoable, repeatable with `.`) |
| `cursor()`, `set_cursor(row, col)` | The cursor |
| `path()`, `mode()` | The file and the current mode |
| `message(text)` | Show a message |
| `run(name, ...)` | Run any command, with arguments |
| `option(name)`, `set_option(name, value [, "local"])` | Read an option (`"tab-width"`, `"search.case"`), or set it everywhere or for this window or buffer, checked as config is |
| `popup{...}`, `popup_update{...}`, `popup_close()`, `popup_selected()`, `popup_name()` | Show a popup (below) and work with it |
| `decorate{...}`, `clear_decorations([group])` | Virtual text and highlighted ranges in the buffer (below) |
| `view_selected()`, `view_name()`, `view_refresh([name])` | The sidebar view shown, and making one again (below) |
| `pick{...}`, `input{...}` | Ask the user: a picker of the plugin's items, or a line of text (below) |

Plus `ctx.count` and `ctx.args`. Hooks also get an `event` table (`kind`,
and `path` or `from`/`to` where relevant). Raising a Lua `error` cancels the
command (or the save, in a `before-save` hook) and shows the message, with
the file and line it came from; use `error("message", 0)` for messages meant
for users. A
plugin that fails to load is reported without stopping the others. Plugin
commands appear in the command palette and can override built-in ones.

### Popups

`ctx:popup{...}` shows a bordered window over the editor: text, or a list
to choose from, with its own keys that run the plugin's commands or
functions.

```lua
editor.command("fruit", "Pick a fruit", function(ctx)
  ctx:popup({
    name = "fruit",                  -- so commands can tell popups apart
    title = "Fruit",
    lines = {
      "apple",                       -- a line is a string,
      { { "cherry", "keyword" }, { " (red)" } },  -- or spans: text, theme scope
    },
    footer = "⏎ insert  q close",    -- in the bottom border
    select = true,                   -- a list: j/k move a selected line
    keys = {                         -- its own keys: a command's name,
      ["<CR>"] = "fruit_insert",
      ["d"] = function(ctx) ctx:popup_update({ title = "No fruit" }) end,  -- or a function
    },
    on_close = "fruit_closed",       -- optional: run when q/<Esc> closes it
    -- position = "center" | "cursor" | "top-right"; width, height;
    -- selected = 1; focus = false shows it until the next key, like a hover
  })
end)

editor.command("fruit_insert", function(ctx)
  local chosen = ({ "apple", "cherry" })[ctx:popup_selected()]
  ctx:popup_close()
  ctx:insert(chosen)
end)
```

While it has focus, its own keys come first, then `[keys.popup]`: `j`/`k`
(and arrows, `<C-n>`/`<C-p>`) move the selection or scroll, `<C-d>`/`<C-u>`
by half a page, `gg`/`G` to the ends, `q`/`<Esc>` close it, `:` for
commands. `ctx:popup_update{ lines = ..., title = ..., footer = ...,
selected = n }` changes it in place. A key's function gets a `ctx` like a
command's, with the keys typed as `ctx.args[1]`, and lasts as long as its
popup. A mistake in the table (an unknown command in `keys`, a bad key) is
the plugin's error, shown as a message.

### Asking the user

`ctx:pick{...}` opens the picker with the plugin's items, filtered as you
type; `ctx:input{...}` opens a box at the top of the window for a line of
text, its starting text selected so typing replaces it. Either runs a
plugin command with the answer as `ctx.args[1]`:

```lua
editor.command("colour", function(ctx)
  ctx:pick({
    title = "Colour",
    items = { "red", { label = "Green", detail = "#00ff00", value = "green" } },
    on_choose = "set_colour",          -- gets the item's value (or label)
  })
end)

editor.command("rename_thing", function(ctx)
  ctx:input({
    title = "New name",
    value = "old",                     -- to start with
    placeholder = "a name",            -- shown while it's empty
    on_submit = "rename_to",           -- gets the text
    on_cancel = "rename_cancelled",    -- optional, on <Esc>
  })
end)
```

In the box, `<CR>` submits, `<Esc>` cancels, and the usual keys edit
(`<Left>` `<Right>`, `<Home>` `<End>`, `<BS>` `<Del>`, `<C-w>`, `<C-u>`);
they're `[keys.input]`.
[`examples/plugins/snippets.lua`](../examples/plugins/snippets.lua) picks a
snippet to insert (`<Space>i`) and asks what to wrap a word in
(`<Space>w`).

### Decorations

`ctx:decorate{...}` marks up the current buffer without changing its text:
virtual text in a line or after it (as inlay hints and blame are drawn),
or a highlighted range. Decorations follow your edits, and belong to a
`group` the plugin names, so it can clear and redo them together.

```lua
-- A red background on columns 9 to 11 of line 1 (1-based, the last
-- column included, as string.find gives them).
ctx:decorate({ group = "mine", line = 1, col = 9, to_col = 11, style = "ui.decoration.error" })
-- Grey text after line 2 (or, without end_of_line, before column `col`).
ctx:decorate({ group = "mine", line = 2, text = "← too long", end_of_line = true, style = "ui.decoration.text" })
ctx:clear_decorations("mine")
```

`to_line` makes a range span lines. Any theme scope works as a `style`;
`ui.decoration.error`, `.warning`, `.info` (backgrounds) and
`ui.decoration.text` are there for plugins.
[`examples/plugins/tidy.lua`](../examples/plugins/tidy.lua) marks trailing
whitespace and says how far lines run past `text-width`, as you type.

### Sidebar views

`editor.view(name, {...})` adds a view to the sidebar, beside the file
tree: a row of tabs appears at its top, and `<Tab>`/`<S-Tab>` in the
sidebar switch views (`:sidebar_view name` opens one directly).

```lua
editor.view("todos", {
  title = "TODOs",
  -- Makes its lines (strings or spans, as in popups).
  lines = function(ctx)
    return { "first", { { "second", "keyword" } } }
  end,
  keys = { ["<CR>"] = "todos_view_go" },   -- its own keys, run commands
  refresh = { "buffer-changed" },          -- events that make it again
})
```

`j`/`k`, `gg`/`G` move the selection; its commands read it with
`ctx:view_selected()` (and `ctx:view_name()`). The `lines` function runs
when the view is shown, on `R`, when you switch buffers, after the events
in `refresh`, and when a command calls `ctx:view_refresh()`; never on
every redraw. An error in it shows in the view and as a message.

[`examples/plugins/todos.lua`](../examples/plugins/todos.lua) lists the file's
TODO, FIXME and XXX comments in a popup (`<Space>T`), `<CR>` to go to one,
and as a sidebar view that follows your edits.

[`examples/plugins/toolkit.lua`](../examples/plugins/toolkit.lua) is a
complete example (`:todo`, `:duplicate_line`, `:sort_paragraph`,
`:word_count`, `:insert_date`, `:toggle_wrap`, a `plugin:words` status
element and an after-save hook). Try it with:

```sh
mkdir -p ~/.config/ferra/plugins
ln -s "$PWD/examples/plugins/toolkit.lua" ~/.config/ferra/plugins/
```

### Installing plugins

Plugins published as git repositories install from inside ferra:

| Command | |
|---------|---|
| `:plugin_browse` | Pick from the [plugin directory](https://github.com/JonWatkins/ferra-plugins) and install the choice |
| `:plugin_install name` | Install a plugin from the plugin directory by name (`:plugin_install zig`) |
| `:plugin_install owner/repo` | Install a plugin from GitHub (`owner/repo@tag` for a tag or branch, `owner/repo//folder` for one kept in a folder; any git URL or local path works too) |
| `:plugin_install` | Install what `plugins.toml` lists but isn't installed, at the locked commits (a new machine) |
| `:plugin_update [name...]` | Fetch the plugins (or the ones named), show the new commits, and update after asking |
| `:plugin_reload` | Load every plugin again from scratch, after changing one (or `init.lua`) |
| `:plugin_list` | What's installed: version, where from, commit |
| `:plugin_remove name` | Remove one |

`:plugin_install` shows where the code comes from and asks first (`y` to
install, `n` to cancel): **a plugin runs with your permissions** and can
read and change your files and run programs, so only install code you
trust. The clone runs in the background, then the plugin loads straight
away.

Plugins are cloned into `~/.local/share/ferra/plugins/<name>/`
(`$XDG_DATA_HOME/ferra/plugins`). What you've installed is kept in
`plugins.toml` in the config folder, and the exact commit of each in
`plugins.lock`, so the two belong in your dotfiles:

```toml
# ~/.config/ferra/plugins.toml
[plugins.todos]
source = "someone/ferra-todos"
tag = "v0.2.0"

[plugins.zig]
source = "JonWatkins/ferra-plugins"
path = "plugins/zig"
```

The official plugins are kept together in the plugin directory's
repository, one folder each; installing one clones just its folder, and
`:plugin_update` only counts the commits that change it.

At startup ferra loads the installed plugins first, then `init.lua` and
`plugins/*.lua`, so your own Lua can set them up.

`:plugin_update` fast-forwards each plugin's branch. Read the commits it
shows before saying `y`: new code runs with your permissions too. If the
new version isn't one this ferra can load (its manifest is broken, or it
needs a newer ferra), the plugin stays as it was. A plugin installed at a
tag stays there; to move, remove it and install another tag.

`:plugin_reload` starts a fresh Lua state: what plugins registered
(commands, keys, hooks, status items, sidebar views) is dropped, the
commands and keys go back to the built-ins and your config, and every
plugin loads again, so it's how to try a change to a plugin or
`init.lua` without restarting. Decorations plugins left in buffers stay
until they clear them.

When you open a file ferra has no language for, and the plugin directory
has a language pack for it, ferra offers to install it: `y` installs, `n`
asks again another time, `d` never offers that pack again. It keeps a
copy of the directory, fetched in the background when it's more than a
day old, so the offer costs nothing when nothing matches. Turn offers off
with `plugin-suggestions = false` in `[editor]`.

`:plugin_browse` fetches the directory's `index.toml` and lists its
plugins in the picker (installed ones are marked); `<CR>` installs the
choice, asking first as `:plugin_install` does. The `plugin-index` option
says which directory (`JonWatkins/ferra-plugins` by default; any git
URL or path, for your own list). If it can't be reached, the copy from
last time is shown.

### Writing a plugin package

A package is a git repository with a `ferra-plugin.toml` at its root:

```toml
# ferra-plugin.toml
name = "todos"                 # lowercase letters, digits and -
version = "0.1.0"
description = "List the file's TODOs in the sidebar"
ferra = ">=0.1"                # the ferra versions it works with (optional)
main = "init.lua"              # the Lua file loaded first (init.lua if left out)
```

The main file uses the same `editor` API as any plugin. Split the rest
into modules under `lua/`: `require("todos.util")` loads
`lua/todos/util.lua` (or `lua/todos/util/init.lua`). Name modules after
the plugin, since every plugin's `lua/` folder is searched. Version
ranges are comparisons joined by commas (`">=0.1, <0.3"`); `^0.2` or a
bare `0.2` means versions compatible with it, as in Cargo. To get listed
in the directory, see its
[README](https://github.com/JonWatkins/ferra-plugins#getting-listed).

### Language packs

A plugin can add languages ferra doesn't know, with `[languages.<name>]`
tables in its `ferra-plugin.toml`, written as in `config.toml`: which
files are in the language, how it comments, its options and its language
server. A pack can be only that, with no Lua:

```toml
# ferra-plugin.toml
name = "zig"
version = "0.1.0"
description = "Zig: file types, comments and zls"

[languages.zig]
extensions = ["zig", "zon"]
comment = "//"
options = { tab-width = 4 }
language-server = { command = "zls" }
```

Open files in the language pick it up as soon as it's installed. A pack
can't change a language ferra already has (built in or in your config):
change those in your own `[languages]`. For a file type ferra has no icon
for, a language can give its files' icon in the file tree (`icons =
"nerd"`): `icon = "…"` (a Nerd Font character) and `icon-color =
"#ffaff3"`.

For highlighting, a pack names the language's tree-sitter grammar: its
repository and the commit to build, as Helix does. ferra fetches that
commit and compiles it with your C compiler when the pack is installed or
updated:

```toml
# ferra-plugin.toml
[grammars.zig]
git = "https://github.com/tree-sitter-grammars/tree-sitter-zig"
rev = "6479aa13f32f701c383083d8b28360ebd682fb7d"   # a full commit hash
path = "."                    # the folder with src/parser.c in that repository (the default)
symbol = "tree_sitter_zig"    # the grammar's function (the default)
queries = "queries/zig"       # the pack's own queries (the default)
```

Without `git`, `path` is a folder of the pack itself, holding the
grammar's generated source.

Each query (`highlights.scm`, `injections.scm`, `locals.scm`,
`indents.scm`) is the pack's own if it has one, else the one the
grammar's repository ships. Those are usually written for Neovim, and
ferra reads them as they are: older capture names (`@conditional`,
`@method`, `@parameter`, Helix's `@markup.heading`...) map to ferra's,
`#lua-match?` filters are turned into regexes, and Neovim's
`@indent.begin` / `@indent.end` / `@indent.branch` become ferra's
indentation rules. So a pack can be just a few lines, adding queries only
where the grammar's need help.

Building needs a C compiler (`cc`, or `$CC`). Without one the pack still
installs and the language works without highlighting, and ferra offers to
install a compiler: `y` runs the command for your system in the terminal
panel (`xcode-select --install` on macOS, which opens Apple's installer;
`sudo apt install build-essential`, `dnf`, `pacman`, `apk` or `zypper` on
Linux), where you can see it and answer what it asks. When it's done,
`:plugin_reload` builds the grammars. `n` asks again next time, `d`
never. Builds go in the plugin's folder, in `.ferra-build/`. A grammar
can't replace one ferra has built in.

`indents.scm` gives the language ferra's indentation, from the syntax
tree: `@indent` marks a node whose lines after its first go one level in
(a block, a list), `@outdent` a token that, starting a line, puts it back
(`}`, `end`). While a block is being typed and isn't finished yet, the
parser can't see it as a block: `@open` marks the tokens that open one
then (`then`, `do`, `function`). A token that's both closes one block and
opens the next (`else`), and typing a quoted word of the rules as the
first word on a line re-indents it:

```scheme
[(block) (if_statement) (else_statement) (table_constructor)] @indent
["end" "else" "}"] @outdent
["function" "then" "do" "else"] @open
```

Without one, a new line follows the line above (one level in after a
line ending in an open bracket).

## When something goes wrong

ferra keeps a log at `$XDG_STATE_HOME/ferra/ferra.log` (else
`~/.local/state/ferra/ferra.log`); `:log` opens it at the latest entry.
It records each start, the errors shown on the message line, and every
crash: what went wrong and where, the commands run and clicks just
before it, a backtrace, and the windows and buffers open at the time.
Nothing typed is written: keys are noted only in debug builds (never
those typed into the terminal panel). A log over
1 MB is moved to `ferra.log.old` at the next start.

A bug that panics while drawing, handling a key or a background job's
results doesn't end the editor: the message line says what happened and
ferra carries on, so unsaved work isn't lost. If drawing keeps failing,
ferra gives up, first writing buffers with unsaved changes to
`recovery/` beside the log. A language server's or background job's
thread crashing is reported the same way. When reporting a bug, the
log's entry is the thing to include.

See [docs/ARCHITECTURE.md](ARCHITECTURE.md) for how ferra is built.
