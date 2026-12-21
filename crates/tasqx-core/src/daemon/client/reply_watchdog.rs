//! The Windows half of the reply deadline. Named pipes have no I/O timeouts
//! (interprocess answers `Unsupported`), so one process-wide thread waits for
//! the earliest armed deadline and cancels the connection's pending I/O with
//! `CancelIoEx`, which completes the blocked read or write with
//! `ERROR_OPERATION_ABORTED` (Rust's `io::ErrorKind::TimedOut`).
//!
//! One thread for the process, started by the first request, rather than one
//! per request, so arming costs a lock and a notify.
//!
//! The cancel is sticky. `CancelIoEx` reaches only I/O that is pending when it
//! runs, and a deadline can pass between two calls (while the envelope is
//! serialised, or between the send and the first read). So an expired ticket
//! stays armed and is cancelled again every [`RECANCEL_EVERY`] until it is
//! dropped, and `Bounded` refuses to start a call once the deadline has
//! passed. Arming, dropping a [`Ticket`] and cancelling all happen under the one
//! lock, so once a ticket is dropped the watchdog can no longer touch that
//! handle, and a cancel can never land on the next request's I/O.

use std::collections::HashMap;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::daemon::lock_recover;
use crate::daemon::watchdog::cancel_io;

/// How often an expired ticket's handle is cancelled again, for I/O that
/// started after the previous cancel.
pub(super) const RECANCEL_EVERY: Duration = Duration::from_millis(20);

#[derive(Default)]
struct Armed {
    next: u64,
    entries: HashMap<u64, (Instant, usize)>,
}

struct Watchdog {
    armed: Mutex<Armed>,
    wake: Condvar,
}

static WATCHDOG: OnceLock<Option<&'static Watchdog>> = OnceLock::new();

fn watchdog() -> Option<&'static Watchdog> {
    *WATCHDOG.get_or_init(|| {
        let dog: &'static Watchdog = Box::leak(Box::new(Watchdog {
            armed: Mutex::new(Armed::default()),
            wake: Condvar::new(),
        }));
        std::thread::Builder::new()
            .name("tasqx-reply-deadline".into())
            .spawn(move || run(dog))
            .ok()
            .map(|_| dog)
    })
}

fn run(dog: &'static Watchdog) {
    let mut armed = lock_recover(&dog.armed);
    loop {
        let now = Instant::now();
        let mut wake: Option<Instant> = None;
        for &(deadline, handle) in armed.entries.values() {
            let at = if deadline <= now {
                cancel_io(handle);
                now + RECANCEL_EVERY
            } else {
                deadline
            };
            wake = Some(wake.map_or(at, |w| w.min(at)));
        }
        armed = match wake {
            Some(at) => {
                dog.wake
                    .wait_timeout(armed, at.saturating_duration_since(now))
                    .unwrap_or_else(|p| p.into_inner())
                    .0
            }
            None => dog.wake.wait(armed).unwrap_or_else(|p| p.into_inner()),
        };
    }
}

/// Cancel `handle`'s pending I/O from `deadline` on, again and again, until
/// the ticket is dropped. `None` when the watchdog thread could not start;
/// the caller then refuses to send rather than wait unbounded.
pub(super) fn arm(handle: usize, deadline: Instant) -> Option<Ticket> {
    let dog = watchdog()?;
    let mut armed = lock_recover(&dog.armed);
    armed.next += 1;
    let id = armed.next;
    armed.entries.insert(id, (deadline, handle));
    drop(armed);
    dog.wake.notify_one();
    Some(Ticket(id))
}

/// Disarms on drop, so no return path out of a request leaves its handle
/// armed for a later operation on the same pipe.
#[must_use = "dropping the ticket disarms the deadline"]
pub(super) struct Ticket(u64);

impl Drop for Ticket {
    fn drop(&mut self) {
        if let Some(dog) = watchdog() {
            lock_recover(&dog.armed).entries.remove(&self.0);
        }
    }
}

#[cfg(test)]
mod tests;
