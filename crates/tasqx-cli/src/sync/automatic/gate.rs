//! Whether an automatic sync may go on, asked before each thing that it cannot
//! stop halfway (D366).

use std::fs::File;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use tasqx_core::ApiError;

use crate::sync::turns::{say_busy, somebody_waits};

/// It closes when somebody waits for a lock of this sync, and when the setting
/// is off. Nothing is merged or sent after that.
pub(in crate::sync) struct Gate {
    is_off: Box<dyn Fn() -> bool + Send + Sync>,
    locks: OnceLock<Vec<PathBuf>>,
    /// Held during a merge and a push. True once the copy is sent, and all that
    /// is left is to write that down.
    sent: Mutex<bool>,
}

impl std::fmt::Debug for Gate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gate").finish_non_exhaustive()
    }
}

/// Until it is dropped, nothing ends this sync but the end of the daemon.
pub(in crate::sync) struct Hold<'a> {
    sent: MutexGuard<'a, bool>,
    _busy: Vec<File>,
}

impl Hold<'_> {
    pub(in crate::sync) fn has_sent(mut self) {
        *self.sent = true;
    }
}

impl Gate {
    pub(in crate::sync) fn new(is_off: impl Fn() -> bool + Send + Sync + 'static) -> Gate {
        Gate {
            is_off: Box::new(is_off),
            locks: OnceLock::new(),
            sent: Mutex::new(false),
        }
    }

    /// The one of a sync by hand, which never closes.
    pub(in crate::sync) fn open() -> Gate {
        Gate::new(|| false)
    }

    /// The locks that this sync holds from now on.
    pub(super) fn has(&self, locks: Vec<PathBuf>) {
        let _ = self.locks.set(locks);
    }

    fn locks(&self) -> &[PathBuf] {
        self.locks.get().map(Vec::as_slice).unwrap_or_default()
    }

    pub(super) fn is_closed(&self) -> bool {
        self.locks().iter().any(|lock| somebody_waits(lock)) || (self.is_off)()
    }

    /// Begin what cannot be stopped halfway, unless the gate is closed.
    pub(in crate::sync) fn hold(&self) -> Result<Hold<'_>, ApiError> {
        let sent = self.sent.lock().unwrap_or_else(PoisonError::into_inner);
        if self.is_closed() {
            return Err(ApiError::conflict(
                "sync: the automatic sync gave way: a sync by hand waits, or it was turned off",
            ));
        }
        Ok(Hold {
            sent,
            _busy: say_busy(self.locks()),
        })
    }

    /// The right to end this process, once nothing is held. `None` when the copy
    /// is sent: it is about to end by itself.
    pub(super) fn when_free(&self) -> Option<MutexGuard<'_, bool>> {
        let sent = self.sent.lock().unwrap_or_else(PoisonError::into_inner);
        (!*sent).then_some(sent)
    }

    /// The same, at once or not at all.
    pub(super) fn if_free(&self) -> Option<MutexGuard<'_, bool>> {
        self.sent.try_lock().ok().filter(|sent| !**sent)
    }
}
