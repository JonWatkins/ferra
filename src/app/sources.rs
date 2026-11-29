//! What the event loop takes in besides input: background jobs, the
//! terminal panel's shell, git's jobs, files changed by other programs,
//! language servers and agents, each
//! a [`Source`] in one table ([`SOURCES`]).
//!
//! The loop sleeps until input comes, a source's thread sends something
//! (its channel wakes the loop, see `crate::wake`), or a source is due:
//! one waiting on time (the cursor resting before blame or a server's
//! asked, a spinner's next frame, a timeout) says when ([`Source::due`]).
//! Each time it wakes, it calls [`App::update`]: every source takes in
//! what arrived and sends what's waiting, in the table's order, again
//! while any of them changed something (up to [`ROUNDS`] times). So what
//! one source hands another is taken in the same time round: an agent's
//! tool asks a language server (agents), the request goes out and the
//! answer comes back (language servers), and the agent gets it (agents
//! again).
//!
//! A source due in the past is looked at again after [`OVERDUE_WAIT`],
//! not straight away: one that stays overdue (waiting on time and on
//! something else) costs a look now and then, never a spinning loop.
//!
//! Files changed by other programs are a source too: the system's
//! notifications wake the loop, and the check is due a moment later (see
//! `watch_files.rs`).
//!
//! One entry isn't input at all: the file tree following the active buffer
//! is in the table so it catches every switch, however made, before the
//! draw.
//!
//! Events the sources raise (the agent's tools open and save files) are
//! handed out after them, as a key's are, unless that would land
//! mid-command: then the next key does.
//!
//! A panic in one source is caught on its own: the message line names it,
//! and the others still run.

use std::time::{Duration, Instant};

use super::{App, crash};
use crate::editor::agent::AgentStatus;
use crate::ui;

/// The most times round the sources one update goes, while they keep
/// changing things.
pub const ROUNDS: usize = 8;

/// How long the loop waits for a source that's already due.
pub const OVERDUE_WAIT: Duration = Duration::from_millis(30);

/// Something the event loop takes in from, besides input: of the app, or
/// (in tests) of `T`.
pub struct Source<T = App> {
    /// What it is, for a panic's message ("updating the terminal").
    pub name: &'static str,
    /// When it's next to be looked at, if it's waiting on time (what its
    /// threads send wakes the loop by itself).
    pub due: fn(&T) -> Option<Instant>,
    /// Takes in what arrived and sends what's waiting. Returns whether
    /// anything changed that's shown.
    pub update: fn(&mut T) -> bool,
}

/// Updates each of `sources`, in order, again while any of them changed
/// something (up to [`ROUNDS`] times). A panic in one is caught and handed
/// to `caught` with its name; the others still run. Returns whether
/// anything changed (or panicked).
pub fn update_all<T>(
    on: &mut T,
    sources: &[Source<T>],
    mut caught: impl FnMut(&mut T, &str, &str),
) -> bool {
    let mut shown = false;
    for _ in 0..ROUNDS {
        let mut changed = false;
        for source in sources {
            match crash::catching(|| (source.update)(on)) {
                Ok(it_changed) => changed |= it_changed,
                Err(panic) => {
                    caught(on, source.name, &panic);
                    shown = true;
                }
            }
        }
        shown |= changed;
        if !changed {
            break;
        }
    }
    shown
}

/// When the first of `sources` is due, with one already due put off
/// [`OVERDUE_WAIT`] from `now`.
pub fn next_due<T>(on: &T, sources: &[Source<T>], now: Instant) -> Option<Instant> {
    sources
        .iter()
        .filter_map(|source| (source.due)(on))
        .min()
        .map(|due| if due <= now { now + OVERDUE_WAIT } else { due })
}

/// Every source, in the order they're updated.
pub static SOURCES: &[Source] = &[
    Source {
        name: "background jobs",
        due: |_| None,
        update: |app| app.handle_background(),
    },
    Source {
        name: "the terminal",
        due: |_| None,
        update: |app| app.editor.update_terminal(),
    },
    Source {
        name: "the git job",
        due: |_| None,
        update: |app| app.editor.update_git_job(),
    },
    Source {
        name: "the git view's diff",
        due: |_| None,
        update: |app| app.editor.update_git_diff(),
    },
    Source {
        name: "the line's blame",
        due: |app| app.editor.git_blame_due(),
        update: |app| app.editor.update_git_blame(),
    },
    Source {
        name: "the language servers",
        due: |app| app.lsp.borrow().due(),
        update: App::update_lsp,
    },
    Source {
        name: "files changed by other programs",
        due: App::watch_due,
        update: App::update_watch,
    },
    Source {
        name: "the file tree following the buffer",
        due: |_| None,
        update: |app| app.editor.follow_in_tree(),
    },
    Source {
        name: "the agent",
        due: App::agents_due,
        update: App::update_agents,
    },
];

impl App {
    /// When the first source is due (see the module's docs).
    pub(super) fn sources_due(&self) -> Option<Instant> {
        next_due(self, SOURCES, Instant::now())
    }

    /// Takes in what every source has, again while anything changes (see
    /// the module's docs). Public so tests can drive it. Returns whether
    /// anything changed that's shown.
    pub fn update(&mut self) -> bool {
        let changed = update_all(self, SOURCES, |app, name, panic| {
            app.caught_panic(&format!("updating {name}"), panic);
        });
        // What the sources raised (the agent's tools opening files) is
        // heard now, not at the next key, unless that would land
        // mid-command, as a reload waits: git reads an opened file's base,
        // hooks run. (The agent's saves raise nothing; see
        // `Editor::agent_save_changed`.)
        let raised = self.editor.has_events() && self.can_reload();
        if raised {
            self.dispatch_events();
        }
        changed || raised
    }

    /// Sends the agent what the editor wants sent, and takes in what it
    /// said; the sidebar's spinner turns while it works.
    fn update_agents(&mut self) -> bool {
        // A tool call reloads changed files first, but not the active
        // buffer under a selection or a pending operator.
        let held = !self.can_reload();
        self.editor.hold_active_reload(held);
        let changed = self.agents.update(&mut self.editor);
        let spinning = self.editor.agent_chat().shown()
            && matches!(
                self.editor.agent_chat().status(),
                AgentStatus::Busy | AgentStatus::Starting
            );
        let frame = spinning.then(ui::agent::spinner_frame);
        let turned = frame.is_some() && frame != self.agent_spinner;
        self.agent_spinner = frame;
        changed || turned
    }

    /// When the agent's next to be looked at: the spinner's next frame
    /// while it turns, and its own waits (an answer, diagnostics).
    fn agents_due(&self) -> Option<Instant> {
        let spinner = self
            .agent_spinner
            .is_some()
            .then(|| Instant::now() + ui::agent::SPINNER_FRAME);
        [spinner, self.agents.due()].into_iter().flatten().min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_source_has_its_own_name() {
        let mut names: Vec<_> = SOURCES.iter().map(|s| s.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), SOURCES.len());
    }

    /// Two made-up sources: an agent that asks a server, and the server.
    #[derive(Default)]
    struct World {
        asked: bool,
        sent: bool,
        answered: bool,
        heard: bool,
        updates: usize,
        caught: Vec<String>,
    }

    fn quiet(_: &World) -> Option<Instant> {
        None
    }

    /// The agent (first in the table): asks, then takes the answer in.
    fn agent(w: &mut World) -> bool {
        w.updates += 1;
        if !w.asked {
            w.asked = true;
            return true;
        }
        if w.answered && !w.heard {
            w.heard = true;
            return true;
        }
        false
    }

    /// The server (after it): sends what was asked, answers next time.
    fn server(w: &mut World) -> bool {
        if w.asked && !w.sent {
            w.sent = true;
            return true;
        }
        if w.sent && !w.answered {
            w.answered = true;
            return true;
        }
        false
    }

    fn never_caught(_: &mut World, name: &str, panic: &str) {
        panic!("{name}: {panic}");
    }

    #[test]
    fn what_sources_hand_each_other_is_taken_in_by_one_update() {
        let sources = [
            Source {
                name: "agent",
                due: quiet,
                update: agent,
            },
            Source {
                name: "server",
                due: quiet,
                update: server,
            },
        ];
        let mut world = World::default();
        assert!(update_all(&mut world, &sources, never_caught));
        assert!(world.heard, "the agent heard the answer");
        // And then it's quiet: nothing changed, nothing shown.
        assert!(!update_all(&mut world, &sources, never_caught));
    }

    #[test]
    fn the_first_due_is_next_and_one_overdue_waits_a_moment() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let sources = [
            Source {
                name: "quiet",
                due: quiet,
                update: agent,
            },
            Source {
                name: "soon",
                due: |w: &World| {
                    Some(Instant::now() + Duration::from_secs(if w.asked { 1 } else { 60 }))
                },
                update: agent,
            },
        ];
        let mut world = World::default();
        assert!(
            next_due(&world, &sources[..1], now).is_none(),
            "nothing waits on time"
        );
        world.asked = true;
        let due = next_due(&world, &sources, now).unwrap();
        assert!(due > at(500) && due < at(5000), "the soonest");

        let overdue = [Source {
            name: "overdue",
            due: |_: &World| Some(Instant::now() - Duration::from_secs(1)),
            update: agent,
        }];
        assert_eq!(next_due(&world, &overdue, now), Some(now + OVERDUE_WAIT));
    }

    #[test]
    fn a_source_that_keeps_changing_is_given_a_few_rounds() {
        let sources = [Source {
            name: "chatty",
            due: quiet,
            update: |w: &mut World| {
                w.updates += 1;
                true
            },
        }];
        let mut world = World::default();
        assert!(update_all(&mut world, &sources, never_caught));
        assert_eq!(world.updates, ROUNDS);
    }

    #[test]
    fn a_source_that_panics_is_named_and_the_rest_still_run() {
        let sources = [
            Source {
                name: "broken",
                due: quiet,
                update: |_: &mut World| panic!("oops"),
            },
            Source {
                name: "agent",
                due: quiet,
                update: agent,
            },
        ];
        let mut world = World::default();
        let shown = update_all(&mut world, &sources, |w, name, panic| {
            w.caught.push(format!("{name}: {panic}"));
        });
        assert!(shown);
        assert!(world.asked, "the agent still ran");
        assert_eq!(world.caught[0], "broken: oops");
    }
}
