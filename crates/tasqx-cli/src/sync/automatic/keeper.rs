//! The daemon's thread that keeps the store in sync: it looks, and starts a
//! `tasqx sync --automatic` when [`Plan`] says so. It never takes the daemon's
//! engine: it reads the log through a connection of its own.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use serde_json::{json, Value};
use tasqx_core::{Engine, ErrorCode};

use super::is_on;
use super::outcome::{written, Before};
use super::plan::{Ended, Plan, Seen, Times};
use crate::sync::child::Starter;
use crate::sync::hosted::{Runs, Who};
use crate::sync::state::{read_state, state_path};

const POLL: Duration = Duration::from_millis(50);

struct Keeper {
    starter: Starter,
    runs: Arc<Runs>,
    times: Times,
    shutdown: Arc<AtomicBool>,
    log: Option<Engine>,
}

/// Keep the store of `starter` in sync until `shutdown`, for as long as the
/// setting is on. Joined once the daemon has stopped, it leaves no sync behind.
pub(in crate::sync) fn keep(
    starter: Starter,
    runs: Arc<Runs>,
    times: Times,
    shutdown: &Arc<AtomicBool>,
) -> JoinHandle<()> {
    let keeper = Keeper {
        starter,
        runs,
        times,
        shutdown: Arc::clone(shutdown),
        log: None,
    };
    std::thread::spawn(move || keeper.run())
}

impl Keeper {
    fn run(mut self) {
        let mut plan = None;
        loop {
            // First of all, so that the daemon answers by the first sync.
            self.wait(self.times.look);
            if self.is_over() {
                return;
            }
            match self.look() {
                // Off, or nothing to sync with: the next time is a new start.
                None => (plan, self.log) = (None, None),
                Some(seen) => {
                    let times = &self.times;
                    let new = || Plan::new(times.clone(), Instant::now());
                    let plan = plan.get_or_insert_with(new);
                    if plan.is_due(Instant::now(), &seen) {
                        let (how, left) = self.sync();
                        plan.ended(Instant::now(), how, left);
                    }
                }
            }
            if self.times.tells {
                eprintln!("tasqx daemon: automatic sync has looked");
            }
        }
    }

    fn is_over(&self) -> bool {
        self.shutdown.load(Ordering::Relaxed)
    }

    fn wait(&self, wait: Duration) {
        let began = Instant::now();
        while !self.is_over() && began.elapsed() < wait {
            std::thread::sleep(POLL.min(wait));
        }
    }

    /// The store as it is now. `None` when there is nothing to keep in sync, and
    /// when it cannot be read: the next look is soon.
    fn look(&mut self) -> Option<Seen> {
        if !is_on() {
            return None;
        }
        let written = written(&self.starter.store);
        let state = match read_state(&state_path(&self.starter.store)) {
            Ok(state) => state?,
            // For the sync to say: it reads the same file.
            Err(_) => {
                return Some(Seen {
                    last: String::new(),
                    mark: None,
                    written,
                })
            }
        };
        Some(Seen {
            last: self.last_event()?,
            mark: state.event,
            written,
        })
    }

    fn last_event(&mut self) -> Option<String> {
        if self.log.is_none() {
            self.log = Engine::open(self.starter.store.to_str()?).ok();
        }
        let last = json!({ "order": "append", "limit": 1 });
        let last = self.log.as_ref()?.event_list(&last).ok()?;
        let id = last.pointer("/events/0/id").and_then(|id| id.as_str());
        Some(id.unwrap_or_default().to_string())
    }

    /// Run one, and see it end: how, and what it left the connection at.
    fn sync(&self) -> (Ended, Option<SystemTime>) {
        let before = Before::of(&self.starter.store);
        self.runs.begins(Who::Automatic);
        let is_over = || self.is_over();
        let ran = self
            .starter
            .run("--automatic", self.times.longest, &is_over);
        let gave_way = |e: &Value| e["code"] == json!(ErrorCode::Conflict);
        let outcome = ran.outcome().filter(|o| !o.as_ref().is_err_and(gave_way));
        // First what the report says: who is told of the end asks for it at once.
        let ended = before.ended(ran.exit);
        self.runs.ended(Who::Automatic, outcome, ran.ran_on);
        ended
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::super::report;
    use super::*;
    use crate::sync::tests::scratch;

    /// Who is told that a sync ended asks at once how sync stands.
    #[test]
    fn a_failure_is_written_down_before_anybody_is_told_of_the_end() {
        let store = scratch("keeper-order").join("tasks.db");
        let runs = Arc::new(Runs::of(&store));
        let told = Arc::new(Mutex::new(Vec::new()));
        let (tells, of_it) = (Arc::clone(&told), store.clone());
        runs.tells(Box::new(move |now| {
            let failed = report::read(&of_it)["failed"].is_object();
            tells
                .lock()
                .unwrap()
                .push((now["running"].is_null(), failed));
        }));
        let keeper = Keeper {
            starter: Starter {
                program: store.with_file_name("not there"),
                socket: String::new(),
                store,
            },
            runs,
            times: Times::default(),
            shutdown: Arc::default(),
            log: None,
        };
        keeper.sync();
        assert_eq!(*told.lock().unwrap(), [(false, false), (true, true)]);
    }
}
