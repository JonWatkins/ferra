//! Insert-mode editing and line opening. Operator-based edits (`x`, `dd`,
//! `cw`, ...) live in `operators.rs`.

use crate::commands::{CommandRegistry, CommandResult, Context};
use crate::core::{IndentUnit, Position, Range};
use crate::editor::{CaseChange, Message, Mode};

pub fn register(r: &mut CommandRegistry) {
    r.register(
        "insert_newline",
        "Insert a line break (indenting the new line with auto-indent)",
        |cx| {
            cx.editor.insert_line_break();
            cx.editor.note_typed("\n");
            Ok(())
        },
    );
    r.register("insert_tab", "Insert one level of indentation, take the language server's completion when its menu is up, or go to a snippet's next tab stop", |cx| {
        if cx.editor.server_completion_showing() {
            cx.editor.accept_completion();
            return Ok(());
        }
        if cx.editor.snippet_jump(true) {
            return Ok(());
        }
        cx.editor.insert_indent_level();
        cx.editor.note_typed("\t");
        Ok(())
    });
    r.register(
        "insert_shift_tab",
        "Go back to a snippet's previous tab stop, or take one level of indentation off the line (<S-Tab> in insert mode)",
        |cx| {
            if !cx.editor.snippet_jump(false) {
                cx.editor.shift_line_keeping_cursor(false);
            }
            Ok(())
        },
    );
    r.register(
        "snippet_next",
        "Go to the snippet's next tab stop (Tab while filling one in)",
        |cx| {
            cx.editor.snippet_jump(true);
            Ok(())
        },
    );
    r.register(
        "snippet_prev",
        "Go back to the snippet's previous tab stop (Shift+Tab while filling one in)",
        |cx| {
            cx.editor.snippet_jump(false);
            Ok(())
        },
    );
    r.register(
        "insert_outdent",
        "Take one level of indentation off the line, keeping the cursor on its text (<S-Tab>, <C-d> in insert mode)",
        |cx| {
            cx.editor.shift_line_keeping_cursor(false);
            Ok(())
        },
    );
    r.register(
        "insert_indent",
        "Indent the line one level, keeping the cursor on its text (<C-t> in insert mode)",
        |cx| {
            cx.editor.shift_line_keeping_cursor(true);
            Ok(())
        },
    );
    r.register(
        "outdent_line",
        "Take one level of indentation off [count] lines, like << (<S-Tab>)",
        |cx| {
            let first = cx.editor.document.cursor().row;
            let last = (first + cx.count() - 1).min(cx.editor.document.buffer().line_count() - 1);
            cx.editor
                .shift_lines(crate::core::Range::Lines { first, last }, false);
            Ok(())
        },
    );
    r.register(
        "increment",
        "Add [count] to the number under or after the cursor (<C-a>)",
        |cx| cx.editor.increment(cx.count() as i128),
    );
    r.register(
        "decrement",
        "Take [count] from the number under or after the cursor (<C-x>)",
        |cx| cx.editor.increment(-(cx.count() as i128)),
    );
    r.register(
        "visual_increment",
        "Add [count] to the first number on each selected line (visual <C-a>)",
        |cx| cx.editor.increment_selection(cx.count() as i128, false),
    );
    r.register(
        "visual_decrement",
        "Take [count] from the first number on each selected line (visual <C-x>)",
        |cx| cx.editor.increment_selection(-(cx.count() as i128), false),
    );
    r.register(
        "visual_increment_sequence",
        "Add [count], twice [count]... to the numbers on the selected lines, making a sequence (visual g<C-a>)",
        |cx| cx.editor.increment_selection(cx.count() as i128, true),
    );
    r.register(
        "visual_decrement_sequence",
        "Take [count], twice [count]... from the numbers on the selected lines (visual g<C-x>)",
        |cx| cx.editor.increment_selection(-(cx.count() as i128), true),
    );
    r.register(
        "complete_next",
        "Complete the word before the cursor from words in the buffers, or go to the next match (<C-n>)",
        |cx| cx.editor.complete(true),
    );
    r.register(
        "complete_previous",
        "Complete the word before the cursor looking backward, or go to the previous match (<C-p>)",
        |cx| cx.editor.complete(false),
    );
    r.register(
        "complete_path",
        "Complete the file name before the cursor (<C-x><C-f>)",
        |cx| cx.editor.complete_path(),
    );
    r.register(
        "complete_line",
        "Complete the whole line from lines starting the same way (<C-x><C-l>)",
        |cx| cx.editor.complete_line(),
    );
    r.register(
        "complete_lsp",
        "Show the language server's completions for the word before the cursor (<C-Space>, <C-x><C-o>)",
        |cx| cx.editor.request_completion(),
    );
    r.register(
        "complete_accept",
        "Keep the completion chosen (<C-y>)",
        |cx| {
            cx.editor.accept_completion();
            Ok(())
        },
    );
    r.register(
        "complete_cancel",
        "Put back what was typed before completing (<C-e>)",
        |cx| {
            cx.editor.cancel_completion();
            Ok(())
        },
    );
    r.register(
        "indent_style",
        "Show how this buffer indents, or indent it with [tabs | spaces [N] | N | auto]",
        indent_style,
    );
    r.alias("indent", "indent_style");
    r.register(
        "delete_char_backward",
        "Delete character before cursor",
        |cx| {
            if cx.editor.delete_snippet_placeholder() {
                return Ok(());
            }
            for _ in 0..cx.count() {
                if cx.editor.replacing() {
                    cx.editor.backspace_replacing();
                } else if cx.editor.delete_empty_pair() {
                    cx.editor.note_typed_backspace();
                } else {
                    cx.editor.document.delete_backward();
                    cx.editor.note_typed_backspace();
                }
            }
            Ok(())
        },
    );
    r.register(
        "insert_register",
        "Insert the contents of register {char} while typing (<C-r>)",
        insert_register,
    )
    .takes_char();
    r.register(
        "delete_char_forward",
        "Delete character under cursor, joining lines at line end",
        |cx| {
            if cx.editor.delete_snippet_placeholder() {
                return Ok(());
            }
            for _ in 0..cx.count() {
                cx.editor.document.delete_forward();
            }
            Ok(())
        },
    );
    r.register(
        "trim_trailing_whitespace",
        "Remove trailing whitespace from every line",
        |cx| {
            let doc = &mut cx.editor.document;
            let cursor = doc.cursor();
            for row in 0..doc.buffer().line_count() {
                let line = doc.buffer().line(row);
                let len = line.chars().count();
                let kept = line.trim_end().chars().count();
                if kept < len {
                    doc.delete(Position::new(row, kept), Position::new(row, len));
                }
            }
            doc.set_cursor(cursor);
            Ok(())
        },
    );
    r.register(
        "join_lines",
        "Join [count] lines (at least two), or the selected lines (J)",
        |cx| join_lines(cx, true),
    );
    r.register(
        "join_lines_raw",
        "Join lines without adding spaces or removing indentation (gJ)",
        |cx| join_lines(cx, false),
    );
    r.register(
        "toggle_case_char",
        "Toggle the case of [count] characters and move past them (~)",
        |cx| {
            let n = cx.count();
            let doc = &cx.editor.document;
            let start = doc.cursor();
            let end = start.with_col((start.col + n).min(doc.buffer().line_len(start.row)));
            cx.editor
                .change_case(Range::Chars { start, end }, CaseChange::Toggle);
            cx.editor.document.set_cursor(end);
            Ok(())
        },
    );
    r.register(
        "replace_char",
        "Replace [count] characters under the cursor with {char} (r)",
        |cx| {
            let ch = cx.char_arg.ok_or("missing character")?;
            let n = cx.count();
            let doc = &mut cx.editor.document;
            let start = doc.cursor();
            // Like Vim, do nothing unless there are enough characters.
            if start.col + n > doc.buffer().line_len(start.row) {
                return Ok(());
            }
            doc.delete(start, start.with_col(start.col + n));
            doc.insert(start, &ch.to_string().repeat(n));
            doc.set_cursor(start.with_col(start.col + n - 1));
            Ok(())
        },
    )
    .takes_char();
    r.register(
        "open_line_below",
        "Open a new line below and enter insert mode",
        |cx| {
            cx.editor.document.open_line(true);
            let row = cx.editor.document.cursor().row;
            let indent = cx.editor.indent_for_opened_line(row, false);
            cx.editor.document.insert_str(&indent);
            cx.editor.set_mode(Mode::Insert);
            cx.editor.repeat_insert(cx.count, true);
            Ok(())
        },
    );
    r.register(
        "open_line_above",
        "Open a new line above and enter insert mode",
        |cx| {
            cx.editor.document.open_line(false);
            let row = cx.editor.document.cursor().row;
            let indent = cx.editor.indent_for_opened_line(row, true);
            cx.editor.document.insert_str(&indent);
            cx.editor.set_mode(Mode::Insert);
            cx.editor.repeat_insert(cx.count, true);
            Ok(())
        },
    );
}

/// `J` (`tidy`) / `gJ`: joins `[count]` lines, or the selected lines.
fn join_lines(cx: &mut Context, tidy: bool) -> CommandResult {
    let (row, joins) = match cx.editor.take_selection() {
        Some(range) => {
            let (first, last) = range.rows();
            (first, (last - first).max(1))
        }
        None => (cx.editor.document.cursor().row, cx.count().max(2) - 1),
    };
    for _ in 0..joins {
        let joined = if tidy {
            cx.editor.join_line(row)
        } else {
            cx.editor.join_line_raw(row)
        };
        if !joined {
            break;
        }
    }
    Ok(())
}

/// `<C-w>` and `<C-a>` as they arrive after `<C-r>`.
const CTRL_W: char = '\u{17}';
const CTRL_A: char = '\u{1}';

/// `<C-r>{register}`: in insert mode, inserts the register's text as it is
/// (no auto-indent; a line register brings its line break). On the `:` and
/// `/` lines, inserts its first line; there `<C-r><C-w>` and `<C-r><C-a>`
/// insert the word or WORD under the cursor.
/// `:indent`: shows the buffer's indent style and where it came from, or
/// sets it. `auto` looks at the text again and goes back to detecting.
fn indent_style(cx: &mut Context) -> CommandResult {
    const USAGE: &str = "Usage: :indent [tabs | spaces [N] | N | auto]";
    let spaces = |n: &str| -> Result<Option<IndentUnit>, String> {
        n.parse()
            .ok()
            .filter(|n| (1..=16).contains(n))
            .map(|n| Some(IndentUnit::Spaces(n)))
            .ok_or_else(|| format!("Not an indent width (1 to 16): {n}"))
    };
    let args: Vec<String> = cx.args.iter().map(|a| a.to_lowercase()).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let choice = match args[..] {
        [] => {
            let doc = &cx.editor.document;
            let source = if doc.chosen_indent().is_some() {
                "set with :indent"
            } else if doc.detected_indent().is_some() && cx.editor.options.detect_indent {
                "detected"
            } else {
                "from config"
            };
            let style = cx.editor.indent_style();
            cx.editor
                .set_message(Message::info(format!("Indenting with {style} ({source})")));
            return Ok(());
        }
        ["auto"] => {
            cx.editor.document.detect_indent();
            None
        }
        ["tabs" | "tab"] => Some(IndentUnit::TABS),
        ["spaces" | "space"] => Some(IndentUnit::Spaces(cx.editor.options.level_width())),
        ["spaces" | "space", n] => spaces(n)?,
        [n] if n.starts_with(|c: char| c.is_ascii_digit()) => spaces(n)?,
        _ => return Err(USAGE.into()),
    };
    cx.editor.document.choose_indent(choice);
    let style = cx.editor.indent_style();
    cx.editor
        .set_message(Message::info(format!("Indenting with {style}")));
    Ok(())
}

fn insert_register(cx: &mut Context) -> CommandResult {
    let name = cx.char_arg.ok_or("missing register name")?;
    if matches!(name, CTRL_W | CTRL_A) {
        if cx.editor.mode() != Mode::Command {
            return Ok(());
        }
        let word = cx
            .editor
            .word_under_cursor(name == CTRL_A)
            .ok_or("No word under the cursor")?;
        word.chars().for_each(|c| cx.editor.insert_text_char(c));
        return Ok(());
    }
    if name.is_control() {
        return Ok(());
    }
    let register = cx
        .editor
        .read_register(Some(name))?
        .ok_or_else(|| format!("Register {name} is empty"))?;
    match cx.editor.mode() {
        Mode::Insert => {
            let text = if register.linewise {
                format!("{}\n", register.text)
            } else {
                register.text
            };
            cx.editor.document.insert_str(&text);
            cx.editor.note_typed(&text);
        }
        Mode::Command => {
            let first_line = register.text.lines().next().unwrap_or_default().to_string();
            first_line
                .chars()
                .for_each(|c| cx.editor.insert_text_char(c));
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::commands::builtin::test_util::{editor, run};
    use crate::core::Position;
    use crate::editor::Mode;

    fn pos(row: usize, col: usize) -> Position {
        Position::new(row, col)
    }

    #[test]
    fn open_line_below_enters_insert_mode() {
        let mut e = editor("a\nb", pos(0, 0), Mode::Normal);
        run(&mut e, "open_line_below", None);
        assert_eq!(e.document.buffer().text(), "a\n\nb");
        assert_eq!(e.document.cursor(), pos(1, 0));
        assert_eq!(e.mode(), Mode::Insert);
    }

    #[test]
    fn open_line_above_enters_insert_mode() {
        let mut e = editor("a", pos(0, 0), Mode::Normal);
        run(&mut e, "open_line_above", None);
        assert_eq!(e.document.buffer().text(), "\na");
        assert_eq!(e.document.cursor(), pos(0, 0));
        assert_eq!(e.mode(), Mode::Insert);
    }

    #[test]
    fn auto_indent_on_enter_and_open_line() {
        let mut e = editor("    foo {", pos(0, 9), Mode::Insert);
        run(&mut e, "insert_newline", None);
        assert_eq!(e.document.buffer().text(), "    foo {\n        ");
        assert_eq!(e.document.cursor(), pos(1, 8));

        let mut e = editor("  a", pos(0, 0), Mode::Normal);
        run(&mut e, "open_line_below", None);
        run(&mut e, "normal_mode", None);
        run(&mut e, "open_line_above", None);
        assert_eq!(e.document.buffer().text(), "  a\n  \n  ");
    }

    #[test]
    fn join_lines_with_count_and_selection() {
        let mut e = editor("a\n  b\nc\nd", pos(0, 0), Mode::Normal);
        run(&mut e, "join_lines", Some(3));
        assert_eq!(e.document.buffer().text(), "a b c\nd");

        let mut e = editor("a\nb\nc", pos(0, 0), Mode::Normal);
        e.toggle_visual(crate::editor::SelectionKind::Line);
        e.document.set_cursor(pos(1, 0));
        run(&mut e, "join_lines", None);
        assert_eq!(e.document.buffer().text(), "a b\nc");
        assert_eq!(e.mode(), Mode::Normal);
    }

    #[test]
    fn tilde_toggles_and_moves() {
        let mut e = editor("abC", pos(0, 0), Mode::Normal);
        run(&mut e, "toggle_case_char", Some(2));
        assert_eq!(e.document.buffer().text(), "ABC");
        assert_eq!(e.document.cursor(), pos(0, 2));
        run(&mut e, "toggle_case_char", Some(5));
        assert_eq!(e.document.buffer().text(), "ABc");
    }

    #[test]
    fn insert_tab_uses_tab_width_option() {
        let mut e = editor("", pos(0, 0), Mode::Insert);
        e.options.tab_width = 2;
        run(&mut e, "insert_tab", None);
        assert_eq!(e.document.buffer().text(), "  ");
    }

    #[test]
    fn delete_char_backward_joins_lines() {
        let mut e = editor("a\nb", pos(1, 0), Mode::Insert);
        run(&mut e, "delete_char_backward", None);
        assert_eq!(e.document.buffer().text(), "ab");
    }

    #[test]
    fn delete_char_forward_respects_count() {
        let mut e = editor("abc", pos(0, 0), Mode::Insert);
        run(&mut e, "delete_char_forward", Some(2));
        assert_eq!(e.document.buffer().text(), "c");
    }

    fn replace(e: &mut crate::editor::Editor, count: Option<usize>, ch: char) {
        let invocation = crate::commands::Invocation {
            count,
            char_arg: Some(ch),
            ..Default::default()
        };
        crate::commands::builtin::test_util::run_with(e, "replace_char", invocation);
    }

    #[test]
    fn replace_char_with_count() {
        let mut e = editor("abcd", pos(0, 1), Mode::Normal);
        replace(&mut e, Some(2), 'x');
        assert_eq!(e.document.buffer().text(), "axxd");
        assert_eq!(e.document.cursor(), pos(0, 2));
    }

    #[test]
    fn replace_char_needs_enough_characters() {
        let mut e = editor("ab", pos(0, 1), Mode::Normal);
        replace(&mut e, Some(2), 'x');
        assert_eq!(e.document.buffer().text(), "ab");
        let mut e = editor("", pos(0, 0), Mode::Normal);
        replace(&mut e, None, 'x');
        assert_eq!(e.document.buffer().text(), "");
    }

    #[test]
    fn replace_char_is_one_undo_step() {
        let mut e = editor("abc", pos(0, 0), Mode::Normal);
        replace(&mut e, Some(3), 'z');
        e.document.undo();
        assert_eq!(e.document.buffer().text(), "abc");
    }

    #[test]
    fn trim_trailing_whitespace_is_one_undo_step() {
        let mut e = editor("a  \nb\t\n  \nc", pos(0, 3), Mode::Normal);
        run(&mut e, "trim_trailing_whitespace", None);
        assert_eq!(e.document.buffer().text(), "a\nb\n\nc");
        assert_eq!(
            e.document.cursor(),
            pos(0, 0),
            "cursor clamped onto the line"
        );
        e.document.undo();
        assert_eq!(e.document.buffer().text(), "a  \nb\t\n  \nc");
    }

    #[test]
    fn insert_newline_splits_line() {
        let mut e = editor("ab", pos(0, 1), Mode::Insert);
        run(&mut e, "insert_newline", None);
        assert_eq!(e.document.buffer().text(), "a\nb");
        assert_eq!(e.document.cursor(), pos(1, 0));
    }
}
