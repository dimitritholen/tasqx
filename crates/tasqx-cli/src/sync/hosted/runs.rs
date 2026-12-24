//! Which syncs of this daemon run and how the last one ended. It is in memory
//! only: what has to outlive the daemon is in the files beside the store.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use serde_json::{json, Value};

use crate::sync::automatic::Connection;
use crate::sync::state::lock_path;
use crate::sync::turns;

type Tell = Box<dyn Fn(Value) + Send + Sync>;

/// Who a sync of the daemon is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::sync) enum Who {
    /// A client that asked for it with `sync.start`.
    Request,
    /// Nobody (D366).
    Automatic,
}

impl Who {
    fn name(self) -> &'static str {
        match self {
            Who::Request => "request",
            Who::Automatic => "automatic",
        }
    }
}

pub(in crate::sync) struct Runs {
    store: PathBuf,
    now: Mutex<Now>,
    tell: OnceLock<Tell>,
}

#[derive(Default)]
struct Now {
    /// Each that runs: at most one of either.
    running: Vec<Run>,
    last: Option<Last>,
    /// What the clients were told last.
    told: Value,
}

struct Run {
    who: Who,
    since: String,
    /// The connection when it began.
    connection: Connection,
}

impl Run {
    fn told(&self) -> Value {
        json!({ "by": self.who.name(), "since": self.since })
    }
}

/// Whether a sync began, and the one that runs: that one, or the one that was
/// there already.
pub(in crate::sync) struct Begun {
    pub(super) started: bool,
    pub(super) running: Value,
}

/// How a sync ended, and what the connection was then: after another sync, a
/// setup or a disconnect it is not the last word any more.
struct Last {
    said: Value,
    connection: Connection,
}

impl Now {
    /// One that somebody asked for comes first: the automatic one gives way.
    fn running(&self) -> Option<Value> {
        let of = |who| self.running.iter().find(|run| run.who == who);
        let run = of(Who::Request).or_else(|| of(Who::Automatic))?;
        Some(run.told())
    }
}

impl Runs {
    pub(in crate::sync) fn of(store: &Path) -> Runs {
        Runs {
            store: store.to_path_buf(),
            now: Mutex::default(),
            tell: OnceLock::new(),
        }
    }

    pub(in crate::sync) fn tells(&self, tell: Tell) {
        let _ = self.tell.set(tell);
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Note that a sync for `who` begins, unless one runs already.
    pub(in crate::sync) fn begins(&self, who: Who) -> Begun {
        let mut now = self.now();
        if let Some(run) = now.running.iter().find(|run| run.who == who) {
            return Begun {
                started: false,
                running: run.told(),
            };
        }
        let run = Run {
            who,
            since: crate::clock::now().to_string(),
            connection: Connection::of(&self.store),
        };
        let running = run.told();
        now.running.push(run);
        self.say(&mut now);
        Begun {
            started: true,
            running,
        }
    }

    /// Note that it ended, and how: `None` when it gave way. `ran_on`: the
    /// connection as that sync left it. A person can have made another one since,
    /// of which this outcome says nothing. One that did not say it was killed,
    /// and then it is the one that it began with.
    pub(in crate::sync) fn ended(
        &self,
        who: Who,
        outcome: Option<Result<Value, Value>>,
        ran_on: Option<Connection>,
    ) {
        let mut now = self.now();
        let at = now.running.iter().position(|run| run.who == who);
        let Some(run) = at.map(|at| now.running.remove(at)) else {
            return;
        };
        if let Some(outcome) = outcome {
            let mut said = json!({
                "at": crate::clock::now().to_string(),
                "by": who.name(),
                "ok": outcome.is_ok(),
            });
            match outcome {
                Ok(result) => said["result"] = result,
                Err(error) => said["error"] = error,
            }
            let connection = ran_on.unwrap_or(run.connection);
            now.last = Some(Last { said, connection });
        }
        self.say(&mut now);
    }

    /// Tell the clients, in the order in which it happened: `now` is held.
    fn say(&self, now: &mut Now) {
        let data = json!({ "running": now.running(), "last": self.last_of(now) });
        if data == now.told {
            return;
        }
        if let Some(tell) = self.tell.get() {
            tell(data.clone());
        }
        now.told = data;
    }

    fn last_of(&self, now: &Now) -> Value {
        let last = now.last.as_ref();
        let last = last.filter(|last| last.connection == Connection::of(&self.store));
        last.map_or(Value::Null, |last| last.said.clone())
    }

    /// The sync of this store that runs, `null` when none does. One that this
    /// daemon did not start is known by its lock alone.
    pub(super) fn running(&self) -> Value {
        let own = self.now().running();
        let elsewhere = || {
            let runs = turns::is_running(&lock_path(&self.store));
            runs.then(|| json!({ "by": "elsewhere", "since": null }))
        };
        own.or_else(elsewhere).unwrap_or_default()
    }

    pub(super) fn last(&self) -> Value {
        self.last_of(&self.now())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::state::state_path;
    use crate::sync::tests::scratch;

    fn is_set_up(store: &Path, setup: &str) {
        let remotes = store.with_file_name("tasks.db.sync.remotes");
        std::fs::create_dir_all(&remotes).unwrap();
        std::fs::write(remotes.join("dir.setup"), setup).unwrap();
        let state = json!({ "own_connector": "dir", "setup": setup });
        std::fs::write(state_path(store), state.to_string()).unwrap();
    }

    fn failed() -> Option<Result<Value, Value>> {
        Some(Err(json!({ "code": "internal", "message": "no folder" })))
    }

    /// The lock is free before the daemon hears of the end, so a person can set
    /// up in between.
    #[test]
    fn an_outcome_counts_only_for_the_setup_that_it_ran_against() {
        let store = scratch("runs-setup").join("tasks.db");
        let runs = Runs::of(&store);
        is_set_up(&store, "one");
        runs.begins(Who::Request);
        let ran_on = Some(Connection::of(&store));
        runs.ended(Who::Request, failed(), ran_on.clone());
        assert_eq!(runs.last()["ok"], false);

        runs.begins(Who::Request);
        is_set_up(&store, "two");
        runs.ended(Who::Request, failed(), ran_on);
        assert_eq!(runs.last(), Value::Null, "of the setup before");

        // One that was killed says nothing.
        runs.begins(Who::Request);
        runs.ended(Who::Request, failed(), None);
        assert_eq!(runs.last()["ok"], false);
        runs.begins(Who::Request);
        is_set_up(&store, "three");
        runs.ended(Who::Request, failed(), None);
        assert_eq!(runs.last(), Value::Null);

        // A setup before the sync got to it: it ran against the new one.
        runs.begins(Who::Request);
        is_set_up(&store, "four");
        runs.ended(Who::Request, failed(), Some(Connection::of(&store)));
        assert_eq!(runs.last()["ok"], false);
    }

    /// Whoever asks hears of the run that was there then, also when it has ended
    /// by the time of the answer.
    #[test]
    fn a_start_names_the_run_that_it_found() {
        let runs = Runs::of(&scratch("runs-begun").join("tasks.db"));
        let first = runs.begins(Who::Request);
        let second = runs.begins(Who::Request);
        runs.ended(Who::Request, failed(), None);
        assert!(first.started && !second.started);
        assert_eq!(first.running["by"], "request");
        assert_eq!(first.running, second.running);
        assert_eq!(runs.running(), Value::Null);
    }
}
