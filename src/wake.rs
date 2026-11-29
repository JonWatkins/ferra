//! Waking the event loop from another thread, so it can sleep until
//! there's something to do rather than look every few milliseconds.
//!
//! A job reporting to the loop sends through a [`Sender`] from
//! [`channel`]: an `mpsc` sender that wakes the loop after each send, so a
//! job can't report and forget to wake it. The loop (`app`) says how
//! it's woken with [`install`], once, before it first waits; until then,
//! and in tests, waking does nothing.
//!
//! Wakes are coalesced: after one, more do nothing until the loop calls
//! [`woken`], which it does before taking in what's arrived. So a shell
//! printing a lot sends one wake per time round the loop, not one per
//! read, and nothing sent after the loop looked is missed (its wake comes
//! after `woken`).
//!
//! This module knows nothing of the terminal: what the loop waits on
//! (input and wakes through one channel, see `app/inbox.rs`) is the app's.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SendError};
use std::sync::{Mutex, PoisonError};

/// The loop's wake.
static LOOP: Wake = Wake::new();

/// Says how to wake the loop (in place of any said before).
pub fn install(wake: impl Fn() + Send + 'static) {
    LOOP.install(wake);
}

/// Wakes the loop, unless a wake is already on its way.
pub fn wake() {
    LOOP.wake();
}

/// The loop took a wake: the next [`wake`] wakes it again. Called before
/// it takes in what's arrived.
pub fn woken() {
    LOOP.woken();
}

/// How to wake a loop, and whether a wake is on its way to it.
struct Wake {
    how: Mutex<Option<Box<dyn Fn() + Send>>>,
    pending: AtomicBool,
}

impl Wake {
    const fn new() -> Self {
        Self {
            how: Mutex::new(None),
            pending: AtomicBool::new(false),
        }
    }

    fn install(&self, wake: impl Fn() + Send + 'static) {
        *self.how.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(wake));
        self.pending.store(false, Ordering::SeqCst);
    }

    fn wake(&self) {
        if self.pending.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Some(wake) = self
            .how
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            wake();
        }
    }

    fn woken(&self) {
        self.pending.store(false, Ordering::SeqCst);
    }
}

/// An `mpsc` sender that wakes the loop after each send.
pub struct Sender<T>(mpsc::Sender<T>);

impl<T> Sender<T> {
    pub fn send(&self, value: T) -> Result<(), SendError<T>> {
        let sent = self.0.send(value);
        if sent.is_ok() {
            wake();
        }
        sent
    }
}

impl<T> Clone for Sender<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

/// A channel whose sender wakes the loop.
pub fn channel<T>() -> (Sender<T>, mpsc::Receiver<T>) {
    let (sender, receiver) = mpsc::channel();
    (Sender(sender), receiver)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    fn counting() -> (Wake, Arc<AtomicUsize>) {
        let wakes = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&wakes);
        let wake = Wake::new();
        wake.install(move || {
            counted.fetch_add(1, Ordering::SeqCst);
        });
        (wake, wakes)
    }

    #[test]
    fn wakes_once_until_the_loop_looks() {
        let (wake, wakes) = counting();
        wake.wake();
        wake.wake();
        assert_eq!(wakes.load(Ordering::SeqCst), 1, "coalesced");
        wake.woken();
        wake.wake();
        assert_eq!(
            wakes.load(Ordering::SeqCst),
            2,
            "woken again after it looked"
        );
    }

    #[test]
    fn nothing_installed_does_nothing() {
        let wake = Wake::new();
        wake.wake();
        wake.woken();
    }

    #[test]
    fn a_sender_still_sends_and_fails_as_mpsc_does() {
        // The process's wake: other tests may be waking it too, so only
        // what's sent is checked here.
        let (sender, receiver) = channel();
        let from_thread = sender.clone();
        std::thread::spawn(move || from_thread.send(1).unwrap())
            .join()
            .unwrap();
        sender.send(2).unwrap();
        assert_eq!(receiver.try_iter().collect::<Vec<_>>(), [1, 2]);
        drop(receiver);
        assert!(sender.send(3).is_err());
    }
}
