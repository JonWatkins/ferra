//! What the event loop waits on: the terminal's input and the background's
//! wakes, through one channel, so it sleeps until one of them comes (or
//! a deadline it gives) rather than looking every few milliseconds.
//!
//! crossterm can't be woken from another thread while it waits for input,
//! so the input is read on a thread of its own ([`Inbox::start`]), which
//! sends each event into the inbox; the wake (`crate::wake`) sends a
//! [`Arrival::Wake`] into the same channel. Nothing else reads the
//! terminal once the thread's started: crossterm holds its reader while
//! the thread waits, so a second reader would wait forever. Asking the
//! terminal whether it has the kitty keyboard protocol is done before.
//!
//! [`drain`], for quitting (and the crash hook), doesn't read: while the
//! thread runs it's reading everything anyway, so draining is waiting for
//! the input to stop coming.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crossterm::event::{self, Event};

/// What came to the loop.
pub(super) enum Arrival {
    /// Input from the terminal.
    Input(Event),
    /// A background job sent something (see `crate::wake`).
    Wake,
    /// Reading the terminal failed: the input thread's stopped.
    Failed(io::Error),
}

pub(super) struct Inbox {
    receiver: Receiver<Arrival>,
}

/// Whether the input thread is reading the terminal.
static READING: AtomicBool = AtomicBool::new(false);
/// When it last read something.
static LAST_READ: Mutex<Option<Instant>> = Mutex::new(None);

impl Inbox {
    /// Starts reading the terminal on a thread, and has the background's
    /// wakes come here too.
    pub fn start() -> io::Result<Self> {
        let (inbox, sender) = Self::new();
        let waker = sender.clone();
        crate::wake::install(move || {
            let _ = waker.send(Arrival::Wake);
        });
        std::thread::Builder::new()
            .name("input".into())
            .spawn(move || {
                // A panic here would leave the editor deaf (the wake keeps
                // the inbox open): it's said as a failure instead.
                let read = std::panic::AssertUnwindSafe(|| read_input(&sender));
                if std::panic::catch_unwind(read).is_err() {
                    READING.store(false, Ordering::SeqCst);
                    let _ = sender.send(Arrival::Failed(io::Error::other(
                        "reading the terminal's input crashed",
                    )));
                }
            })?;
        READING.store(true, Ordering::SeqCst);
        Ok(inbox)
    }

    /// An inbox, and what sends to it.
    fn new() -> (Self, Sender<Arrival>) {
        let (sender, receiver) = channel();
        (Self { receiver }, sender)
    }

    /// Waits for what comes next, for `wait` at most (`None`: as long as
    /// it takes). `None` if nothing came in time.
    pub fn next(&self, wait: Option<Duration>) -> Option<Arrival> {
        let arrival = match wait {
            Some(wait) => match self.receiver.recv_timeout(wait) {
                Ok(arrival) => arrival,
                Err(RecvTimeoutError::Timeout) => return None,
                Err(RecvTimeoutError::Disconnected) => gone(),
            },
            None => self.receiver.recv().unwrap_or_else(|_| gone()),
        };
        Some(taken(arrival))
    }

    /// What's already arrived, if anything, without waiting.
    pub fn try_next(&self) -> Option<Arrival> {
        match self.receiver.try_recv() {
            Ok(arrival) => Some(taken(arrival)),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(gone()),
        }
    }
}

/// A wake taken from the inbox lets the next one through.
fn taken(arrival: Arrival) -> Arrival {
    if matches!(arrival, Arrival::Wake) {
        crate::wake::woken();
    }
    arrival
}

/// The input thread and the wake both gone: can't happen while the wake's
/// installed (it holds a sender), but said as a failure rather than a hang.
fn gone() -> Arrival {
    Arrival::Failed(io::Error::other("the input thread stopped"))
}

/// The input thread: reads the terminal until it fails or the inbox goes.
fn read_input(sender: &Sender<Arrival>) {
    loop {
        let arrival = match event::read() {
            Ok(event) => Arrival::Input(event),
            Err(error) => Arrival::Failed(error),
        };
        *LAST_READ.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
        let failed = matches!(arrival, Arrival::Failed(_));
        if sender.send(arrival).is_err() || failed {
            READING.store(false, Ordering::SeqCst);
            return;
        }
    }
}

/// Drops the input the terminal has sent (mouse reports still on their
/// way after the mouse was turned off), until none comes for a moment, so
/// it isn't echoed into the shell after ferra quits. Must be in raw mode.
pub fn drain() {
    // Long enough for reports in flight; never long, whatever comes.
    const GIVE_UP: Duration = Duration::from_millis(250);
    const QUIET: Duration = Duration::from_millis(30);
    let give_up = Instant::now() + GIVE_UP;
    if READING.load(Ordering::SeqCst) {
        // The thread reads it (and nothing takes it from the inbox now).
        let quiet_since = || {
            LAST_READ
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .map_or(Duration::MAX, |at| at.elapsed())
        };
        let start = Instant::now();
        while Instant::now() < give_up && quiet_since().min(start.elapsed()) < QUIET {
            std::thread::sleep(Duration::from_millis(5));
        }
        return;
    }
    while Instant::now() < give_up && event::poll(QUIET).unwrap_or(false) {
        if event::read().is_err() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_for_what_comes_or_gives_up() {
        let (inbox, sender) = Inbox::new();
        assert!(inbox.next(Some(Duration::from_millis(5))).is_none());
        assert!(inbox.try_next().is_none());
        sender.send(Arrival::Wake).unwrap();
        sender
            .send(Arrival::Input(Event::FocusGained))
            .unwrap();
        assert!(matches!(inbox.next(None), Some(Arrival::Wake)));
        assert!(matches!(
            inbox.try_next(),
            Some(Arrival::Input(Event::FocusGained))
        ));
        assert!(inbox.try_next().is_none());
    }

    #[test]
    fn nothing_left_to_send_is_a_failure_not_a_hang() {
        let (inbox, sender) = Inbox::new();
        drop(sender);
        assert!(matches!(inbox.next(None), Some(Arrival::Failed(_))));
        assert!(matches!(inbox.try_next(), Some(Arrival::Failed(_))));
    }
}
