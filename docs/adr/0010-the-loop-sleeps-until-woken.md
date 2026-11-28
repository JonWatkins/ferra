# The event loop sleeps until it's woken

The event loop waits on one channel (`app/inbox.rs`) for the next of: input, read from the terminal on a thread of its own; a wake, sent by a background thread's channel when it sends anything (`crate::wake`); or the soonest deadline (a half-typed key's timeout, the hover, checking open files, or a source waiting on time, such as the cursor resting before blame or a language server is asked). With nothing to do it sleeps, however many language servers, agents or shells are running.

Before this, the loop blocked in crossterm's `event::poll`, which another thread can't interrupt, so while anything ran in the background it looked every 30 ms: with a language server open, that was all the time.

We chose an input thread over keeping crossterm on the loop's thread and polling more slowly (results would still wait for a tick), and over waiting on the terminal's file descriptor and a pipe ourselves (crossterm keeps parsed events of its own, and Windows has no such descriptor). Wakes go through a process-wide hook the app installs, rather than a handle passed to every job, so `lsp`, `agent`, `git` and `editor` only swap `mpsc::channel` for `wake::channel` and still never refer to the app ([ADR 0002](0002-app-and-ui-on-top-core-underneath.md)).

## Consequences

- Nothing but the input thread reads the terminal once it's started: crossterm holds its reader while the thread waits, so a second reader would wait forever. Asking the terminal for the kitty keyboard protocol is done before it starts. Draining input at quit (and in the crash hook) waits for the input thread to go quiet rather than reading.
- A job whose results the loop takes in must send them through a `wake::channel`, or they wait for the next key.
- A source waiting on time says when (`Source::due`). One that stays overdue is looked at every 30 ms rather than straight away, so a mistake costs a little, never a spinning loop. Files waiting for an agent's edit's diagnostics to settle are looked at every 100 ms, as that depends on when the servers report.
