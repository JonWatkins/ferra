//! The sidebar's commands: opening it and moving about its file tree.
//!
//! The tree has focus in `Mode::Sidebar`, with its own `[keys.sidebar]` table
//! (counts work, as in normal mode); the `sidebar_*` commands
//! (`commands/builtin/sidebar.rs`) drive it. Opening a file goes back to normal
//! mode and through `Editor::open`, named relative to the current folder as the
//! file picker names them. The `Explorer` is made the first time it's needed
//! and kept when the sidebar closes, so its open folders are still open next
//! time.

use crate::commands::CommandRegistry;

pub fn register(r: &mut CommandRegistry) {
    r.register(
        "sidebar_focus",
        "Show the file tree in the sidebar and go to it, at the current file; from it, back to the editor (<Space>e)",
        |cx| {
            cx.editor.toggle_sidebar_focus();
            Ok(())
        },
    );
    r.register(
        "sidebar_escape",
        "In the sidebar: clear the file tree's filter, or else back to the editor (<Esc>)",
        |cx| {
            if cx.editor.tree_filter().is_some() && cx.editor.file_tree_shown() {
                cx.editor.tree_filter_close();
            } else {
                cx.editor.toggle_sidebar_focus();
            }
            Ok(())
        },
    );
    r.register(
        "tree_filter",
        "Filter the file tree by typing (in the Search view: back to its query) (/)",
        |cx| cx.editor.tree_filter_open(),
    );
    r.register(
        "sidebar_toggle",
        "Open or close the sidebar's file tree",
        |cx| {
            cx.editor.toggle_sidebar();
            Ok(())
        },
    );
    r.alias("explorer", "sidebar_toggle");
    r.alias("Explore", "sidebar_toggle");
    r.register("sidebar_down", "Down a row in the file tree", |cx| {
        cx.editor.sidebar_move(cx.count() as isize);
        Ok(())
    });
    r.register("sidebar_up", "Up a row in the file tree", |cx| {
        cx.editor.sidebar_move(-(cx.count() as isize));
        Ok(())
    });
    r.register("sidebar_first", "To the file tree's first row", |cx| {
        cx.editor.sidebar_first();
        Ok(())
    });
    r.register("sidebar_last", "To the file tree's last row", |cx| {
        cx.editor.sidebar_last();
        Ok(())
    });
    r.register(
        "sidebar_choose",
        "Open or close the selected folder, or open the file",
        |cx| cx.editor.sidebar_choose(),
    );
    r.register(
        "sidebar_expand",
        "Open the selected folder (or go into it), or open the file",
        |cx| cx.editor.sidebar_expand(),
    );
    r.register(
        "sidebar_collapse",
        "Close the selected folder, or go to the folder it's in",
        |cx| {
            cx.editor.sidebar_collapse();
            Ok(())
        },
    );
    r.register(
        "sidebar_collapse_all",
        "Close every folder in the file tree",
        |cx| {
            cx.editor.sidebar_collapse_all();
            Ok(())
        },
    );
    r.register(
        "sidebar_next_view",
        "The sidebar's next view (the files, then plugins')",
        |cx| {
            cx.editor.sidebar_cycle_view(1);
            Ok(())
        },
    );
    r.register("sidebar_prev_view", "The sidebar's previous view", |cx| {
        cx.editor.sidebar_cycle_view(-1);
        Ok(())
    });
    r.register(
        "project_search",
        "Search: find in every file of the project (the Search view)",
        |cx| cx.editor.open_project_search(),
    );
    r.register(
        "search_query",
        "In the Search view: back to its query field",
        |cx| {
            if !cx.editor.search_view_shown() {
                return Err("The Search view isn't shown".into());
            }
            cx.editor.search_focus_query();
            Ok(())
        },
    );
    r.register(
        "search_replace_selected",
        "In the Search view: replace the selected match (or all of the selected file's)",
        |cx| cx.editor.search_replace_selected(),
    );
    r.register(
        "search_replace_all",
        "In the Search view: replace every match, after asking",
        |cx| cx.editor.search_ask_replace_all(),
    );
    r.register(
        "search_replace_confirmed",
        "y when asked to replace in files: replace every match",
        |cx| cx.editor.search_replace_confirmed(),
    );
    r.register(
        "activity",
        "The activity bar: show a sidebar view (or hide the sidebar if it's shown); settings opens the config",
        |cx| {
            let name = cx.args.first().cloned().unwrap_or_default();
            cx.editor.activity(&name)
        },
    );
    r.register(
        "open_config",
        "Open the config file, config.toml (made if there isn't one)",
        |cx| cx.editor.open_config(),
    );
    r.register(
        "log",
        "Open ferra's log: crashes, with what led to them, and errors shown",
        |cx| cx.editor.open_log(),
    );
    r.register(
        "sidebar_view",
        "Open the sidebar at a view (:sidebar_view files, or a plugin's)",
        |cx| {
            let name = cx.args.first().map_or("files", String::as_str).to_string();
            cx.editor.open_sidebar_view(&name)
        },
    );
    r.register(
        "sidebar_refresh",
        "List the file tree's files again (or make a plugin's view again)",
        |cx| {
            cx.editor.sidebar_refresh();
            Ok(())
        },
    );
}
