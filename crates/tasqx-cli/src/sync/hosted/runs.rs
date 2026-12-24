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
    /// Each that runs, and since when: at most one of either.
    running: Vec<(Who, String)>,
    last: Option<Last>,
    /// What the clients were told last.
    told: Value,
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
        let of = |who| self.running.iter().find(|(runs, _)| *runs == who);
        let (who, since) = of(Who::Request).or_else(|| of(Who::Automatic))?;
        Some(json!({ "by": who.name(), "since": since }))
    }
}

impl Runs {
    pub(super) fn of(store: &Path) -> Runs {
        Runs {
            store: store.to_path_buf(),
            now: Mutex::default(),
            tell: OnceLock::new(),
        }
    }

    pub(super) fn tells(&self, tell: Tell) {
        let _ = self.tell.set(tell);
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Note that a sync for `who` begins: `false` when one runs already.
    pub(in crate::sync) fn begins(&self, who: Who) -> bool {
        let mut now = self.now();
        if now.running.iter().any(|(runs, _)| *runs == who) {
            return false;
        }
        now.running.push((who, crate::clock::now().to_string()));
        self.say(&mut now);
        true
    }

    /// Note that it ended, and how: `None` when it gave way.
    pub(in crate::sync) fn ended(&self, who: Who, outcome: Option<Result<Value, Value>>) {
        let mut now = self.now();
        now.running.retain(|(runs, _)| *runs != who);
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
            let connection = Connection::of(&self.store);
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
