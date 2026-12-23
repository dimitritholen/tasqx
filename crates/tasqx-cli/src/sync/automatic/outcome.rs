//! How a sync that the daemon started ended, and whether anybody touched the
//! connection of its store since (task #315). The daemon hears of the end a
//! moment later, and by then a person can have set it up again.

use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::time::SystemTime;

use serde_json::Value;
use tasqx_core::{ApiError, ErrorCode};

use super::ending::GAVE_WAY;
use super::plan::Ended;
use super::report;
use crate::sync::lock::SyncLock;
use crate::sync::setup_id::setup_id;
use crate::sync::state::{read_state, state_path};

/// How its process ended, `None` when it was stopped with the daemon, or why it
/// was made to end.
pub(super) type Exit = Result<Option<ExitStatus>, String>;

/// The store before a sync.
pub(super) struct Before {
    store: PathBuf,
    connection: Connection,
    failed: Value,
}

impl Before {
    pub(super) fn of(store: &Path) -> Before {
        Before {
            store: store.to_path_buf(),
            connection: Connection::of(store),
            failed: report::read(store)["failed"].clone(),
        }
    }

    /// How the sync ended, and when it last wrote the connection: `None` when
    /// it failed and somebody came since, whom the next look then notices. A
    /// failure that it did not say is said here.
    pub(super) fn ended(&self, exit: Exit) -> (Ended, Option<SystemTime>) {
        let (how, why) = match exit {
            Ok(status) => (how(status), None),
            Err(why) => (Ended::Badly, Some(why)),
        };
        if !matches!(how, Ended::Badly | Ended::ForAPerson) {
            return (how, written(&self.store));
        }
        let is_said = || report::read(&self.store)["failed"] != self.failed;
        let unsaid = || (!is_said()).then(|| "ended before it could say why".to_string());
        let how = match why.or_else(unsaid) {
            Some(why) => {
                self.say(&why);
                Ended::Badly
            }
            None => how,
        };
        // First the time: the connection is never older than that.
        let written = written(&self.store);
        (how, written.filter(|_| self.is_as_it_was()))
    }

    /// Say it of this connection only: a setup and a disconnect hold the same
    /// lock. Whoever has it for longer than the usual wait is a person, and
    /// their sync says how it is.
    fn say(&self, why: &str) {
        let Ok(_lock) = SyncLock::store(&self.store, "nothing was written") else {
            return;
        };
        if self.is_as_it_was() {
            let why = format!("sync: the automatic sync {why}");
            report::failed(&self.store, &ApiError::internal(why));
        }
    }

    fn is_as_it_was(&self) -> bool {
        Connection::of(&self.store) == self.connection
    }
}

/// What a setup, a disconnect and a sync that ended well change, and a sync that
/// failed does not: the connector, its last setup and the last sync. `None` when
/// there is no connection, and an error when it cannot be read.
#[derive(PartialEq)]
struct Connection(Result<Option<[Option<String>; 3]>, String>);

impl Connection {
    fn of(store: &Path) -> Connection {
        let read = || {
            let Some(state) = read_state(&state_path(store))? else {
                return Ok(None);
            };
            let setup = setup_id(store, &state.connector)?;
            Ok(Some([Some(state.connector), setup, state.synced_at]))
        };
        Connection(read().map_err(|e: ApiError| e.message))
    }
}

/// When the connection of `store` was last written.
pub(super) fn written(store: &Path) -> Option<SystemTime> {
    let file = std::fs::metadata(state_path(store)).ok()?;
    file.modified().ok()
}

fn how(status: Option<ExitStatus>) -> Ended {
    let Some(status) = status else {
        return Ended::GaveWay;
    };
    // None for one that a signal ended, as when memory runs out.
    let Some(code) = status.code() else {
        return Ended::Badly;
    };
    let is = |error: ErrorCode| code == error.exit_code();
    match code {
        0 => Ended::Well,
        GAVE_WAY => Ended::GaveWay,
        _ if is(ErrorCode::Conflict) => Ended::GaveWay,
        _ if is(ErrorCode::BadRequest) || is(ErrorCode::NotFound) => Ended::ForAPerson,
        _ => Ended::Badly,
    }
}

#[cfg(test)]
mod tests;
