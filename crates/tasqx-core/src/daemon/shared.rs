//! The state every thread of a daemon shares, and how one reports a failure the
//! daemon cannot go on with.

use std::sync::atomic::AtomicBool;
use std::sync::{mpsc, Arc, Mutex};

use super::hub::Hub;
use crate::engine::Engine;
use crate::error::ApiError;
use crate::log::Logger;

/// Shared server state cloned into every worker and the poller.
#[derive(Clone)]
pub(super) struct Shared {
    pub(super) engine: Arc<Mutex<Engine>>,
    pub(super) hub: Hub,
    pub(super) logger: Arc<dyn Logger>,
    pub(super) shutdown: Arc<AtomicBool>,
    /// Highest `events.rowid` already broadcast. Guards against double-sends
    /// when the immediate (post-commit) and poll paths race.
    pub(super) watermark: Arc<Mutex<i64>>,
    /// The soonest instant `ReminderScheduler` currently holds, republished by
    /// `reminder_loop` after every tick; `None` = nothing scheduled.
    ///
    /// A mirror rather than a shared heap because the heap belongs to one
    /// thread and must stay that way — the accept loop needs one scalar to
    /// answer "is work coming?" for the idle-shutdown check (D5), and taking
    /// the scheduler's lock from a second thread to learn it would put the
    /// notification path behind the accept loop for nothing. Stale by at most
    /// one `REMINDER_TICK_MS`, which is 200 ms against a timeout measured in
    /// minutes.
    pub(super) next_reminder: Arc<Mutex<Option<jiff::Timestamp>>>,
    /// Fatal component failures are supervised by the serve loop. Tests that
    /// exercise scheduler logic without a server leave this unset.
    pub(super) fatal: Option<mpsc::Sender<BackgroundFailure>>,
}

#[derive(Debug)]
pub(super) struct BackgroundFailure {
    pub(super) component: &'static str,
    pub(super) message: String,
}

pub(super) fn report_fatal(sh: &Shared, component: &'static str, error: &ApiError) {
    if let Some(tx) = &sh.fatal {
        let _ = tx.send(BackgroundFailure {
            component,
            message: error.message.clone(),
        });
    }
}
