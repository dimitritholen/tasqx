//! The syncs of a daemon (D379): the automatic ones, and those that a client
//! asks for with `sync.start`. `sync.status` says how it all stands, and
//! `sync.automatic` turns the first on or off (D380).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use serde_json::{json, Value};
use tasqx_core::daemon::SyncHost;
use tasqx_core::{ApiError, Engine};

use super::automatic::{keep, standing as automatic, turn, Times};
use super::child::Starter;
use super::state::{journal_path, read_state, state_path};
use super::told::is_ours;
use super::{not_set_up, standing};
use crate::backend::Backend;

mod runs;

pub(super) use runs::{Runs, Who};

/// What a daemon has to sync its store.
pub(crate) struct Syncs {
    host: Arc<Host>,
    keeper: JoinHandle<()>,
}

impl Syncs {
    /// Sync the store of `engine` by itself for as long as the setting is on, and
    /// when somebody asks, until `shutdown`. `None` for a store in memory.
    pub(crate) fn begin(
        engine: &Engine,
        socket: &str,
        times: Times,
        shutdown: &Arc<AtomicBool>,
    ) -> Option<Syncs> {
        let starter = Starter::of(engine, socket)?;
        let runs = Arc::new(Runs::of(&starter.store));
        let host = Host {
            starter: starter.clone(),
            runs: Arc::clone(&runs),
            longest: times.longest,
            shutdown: Arc::clone(shutdown),
            asked: Mutex::new(None),
        };
        Some(Syncs {
            host: Arc::new(host),
            keeper: keep(starter, runs, times, shutdown),
        })
    }

    pub(crate) fn host(&self) -> Arc<dyn SyncHost> {
        Arc::<Host>::clone(&self.host)
    }

    /// Once the daemon has stopped: leave no sync behind.
    pub(crate) fn end(self) {
        let _ = self.keeper.join();
        let asked = self.host.asked.lock();
        let asked = asked.unwrap_or_else(PoisonError::into_inner).take();
        if let Some(asked) = asked {
            let _ = asked.join();
        }
    }
}

struct Host {
    starter: Starter,
    runs: Arc<Runs>,
    longest: Duration,
    shutdown: Arc<AtomicBool>,
    /// The thread that sees the last sync end that somebody asked for.
    asked: Mutex<Option<JoinHandle<()>>>,
}

impl SyncHost for Host {
    fn status(&self) -> Result<Value, ApiError> {
        let store = &self.starter.store;
        let mut status = standing::of(store, true, &self.starter.path(), || {
            // The engine of the daemon can be busy, and this only names tasks.
            let path = store.to_string_lossy();
            Engine::open_read_only(&path).map(Backend::Local)
        })?;
        if !status["connector"].as_str().is_some_and(is_ours) {
            status["version"] = Value::Null;
        }
        status["running"] = self.runs.running();
        status["last"] = self.runs.last();
        Ok(status)
    }

    fn start(&self) -> Result<Value, ApiError> {
        let store = &self.starter.store;
        // A setup that was stopped halfway is put back by the sync itself.
        if read_state(&state_path(store))?.is_none() && !journal_path(store).exists() {
            return Err(not_set_up());
        }
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        if self.shutdown.load(Ordering::SeqCst) {
            return Err(ApiError::conflict("sync: the daemon stops, so none starts"));
        }
        let begun = self.runs.begins(Who::Request);
        if begun.started {
            let (starter, runs) = (self.starter.clone(), Arc::clone(&self.runs));
            let (longest, shutdown) = (self.longest, Arc::clone(&self.shutdown));
            *asked = Some(std::thread::spawn(move || {
                let is_over = || shutdown.load(Ordering::Relaxed);
                let ran = starter.run("--asked", longest, &is_over);
                runs.ended(Who::Request, ran.outcome(), ran.ran_on);
            }));
        }
        Ok(json!({ "started": begun.started, "running": begun.running }))
    }

    fn set_automatic(&self, on: bool) -> Result<Value, ApiError> {
        turn(on)?;
        // Read back: what holds is for `sync.automatic` to say, not for who asked.
        Ok(automatic(&self.starter.store, true))
    }

    fn tells(&self, tell: Box<dyn Fn(Value) + Send + Sync>) {
        self.runs.tells(tell);
    }
}
