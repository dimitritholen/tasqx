//! How many clients may be connected at once: a permit per client.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

use crate::log::Logger;

/// Maximum number of admitted local clients. Each admitted client owns one
/// reader thread, one writer thread, and one bounded outbound queue.
pub const MAX_CONCURRENT_CLIENTS: usize = 64;

pub(crate) struct Admission {
    active: AtomicUsize,
    limit: usize,
    rejected: AtomicU64,
}

impl Admission {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            active: AtomicUsize::new(0),
            limit,
            rejected: AtomicU64::new(0),
        }
    }

    pub(crate) fn try_acquire(self: &Arc<Self>) -> Option<ClientPermit> {
        self.active
            .try_update(Ordering::AcqRel, Ordering::Acquire, |active| {
                (active < self.limit).then_some(active + 1)
            })
            .ok()
            .map(|_| ClientPermit {
                admission: self.clone(),
            })
    }

    /// Log a refused connection, throttled; `what` names the listener's limit.
    pub(crate) fn note_rejection(&self, what: &str, logger: &dyn Logger) {
        let count = self.rejected.fetch_add(1, Ordering::Relaxed) + 1;
        if count == 1 || count.is_power_of_two() {
            logger.log(
                "daemon",
                &format!(
                    "refused {count} connection(s): {what} limit {} reached",
                    self.limit
                ),
            );
        }
    }

    /// How many clients hold a permit right now.
    ///
    /// It was `#[cfg(test)]` until the idle-shutdown check (D5) had to ask it in
    /// production: "is anybody connected" is exactly the permit count, and a
    /// second tally kept beside it would be one more thing to get out of step
    /// with [`ClientPermit`]'s `Drop`. The permit is the LAST thing dropped in
    /// `handle_conn` — after the hub unregister and after the writer thread is
    /// joined — so a zero here also means no connection is still flushing.
    pub(super) fn active(&self) -> usize {
        self.active.load(Ordering::Acquire)
    }
}

pub(crate) struct ClientPermit {
    admission: Arc<Admission>,
}

impl Drop for ClientPermit {
    fn drop(&mut self) {
        self.admission.active.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests;
