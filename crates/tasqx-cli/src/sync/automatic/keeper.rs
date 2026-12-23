//! The daemon's thread that keeps the store in sync: it looks, and starts a
//! `tasqx sync --automatic` when [`Plan`] says so. It never takes the daemon's
//! engine: it reads the log through a connection of its own.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use serde_json::json;
use tasqx_core::{ApiError, Engine, ErrorCode};

use super::ending::GAVE_WAY;
use super::plan::{Ended, Plan, Seen, Times};
use super::{is_on, report};
use crate::sync::run_loop::sweep;
use crate::sync::state::{read_state, state_path};

/// How long a sync that is told to end may take before it is killed.
const ENDS_WITHIN: Duration = Duration::from_secs(3);

const POLL: Duration = Duration::from_millis(50);

/// The store that is kept in sync, and how to start a sync of it.
struct Keeper {
    /// This program. It is found once: what is at its path after an update is
    /// another one, or nothing.
    program: PathBuf,
    socket: String,
    store: PathBuf,
    times: Times,
    shutdown: Arc<AtomicBool>,
    log: Option<Engine>,
}

/// Keep the store of `engine` in sync until `shutdown`, for as long as the
/// setting is on. `None` for a store in memory, which has nothing to sync.
/// Joined once the daemon has stopped, it leaves no sync behind.
pub(crate) fn keep(
    engine: &Engine,
    socket: &str,
    times: Times,
    shutdown: &Arc<AtomicBool>,
) -> Option<JoinHandle<()>> {
    let keeper = Keeper {
        program: std::env::current_exe().ok()?,
        socket: socket.to_string(),
        store: engine.store_path()?.into(),
        times,
        shutdown: Arc::clone(shutdown),
        log: None,
    };
    Some(std::thread::spawn(move || keeper.run()))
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
                        let ended = self.sync();
                        plan.ended(Instant::now(), ended, self.written());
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
        let written = self.written();
        let state = match read_state(&state_path(&self.store)) {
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

    fn written(&self) -> Option<SystemTime> {
        let file = std::fs::metadata(state_path(&self.store)).ok()?;
        file.modified().ok()
    }

    fn last_event(&mut self) -> Option<String> {
        if self.log.is_none() {
            self.log = Engine::open(self.store.to_str()?).ok();
        }
        let last = json!({ "order": "append", "limit": 1 });
        let last = self.log.as_ref()?.event_list(&last).ok()?;
        let id = last.pointer("/events/0/id").and_then(|id| id.as_str());
        Some(id.unwrap_or_default().to_string())
    }

    /// Run one, and see it end.
    fn sync(&self) -> Ended {
        let before = report::read(&self.store)["failed"].clone();
        let ended = match self.start() {
            Ok(child) => self.see_it_end(child),
            Err(e) => Err(format!("cannot start {}: {e}", self.program.display())),
        };
        let unsaid = |why: String| {
            let why = ApiError::internal(format!("sync: the automatic sync {why}"));
            report::failed(&self.store, &why);
            Ended::Badly
        };
        let ended = ended.map_or_else(unsaid, how);
        let is_said = || report::read(&self.store)["failed"] != before;
        if matches!(ended, Ended::Badly | Ended::ForAPerson) && !is_said() {
            return unsaid("ended before it could say why".to_string());
        }
        ended
    }

    /// `tasqx sync --automatic` through this daemon. It gets no secret: it reads
    /// them where `tasqx sync` does, and none is in its arguments.
    fn start(&self) -> std::io::Result<Child> {
        let mut command = Command::new(&self.program);
        command
            .args(["--json", "--socket", &self.socket, "sync", "--automatic"])
            // Should the daemon be gone by then, it is still this store.
            .env("TASQX_DB", &self.store)
            .envs(self.path().map(|path| ("PATH", path)))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // A group of its own, to end it with its connector (`ending`), and
        // without the Ctrl-C that is for the daemon.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        // No window for it, nor for its connector, when the daemon has none.
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
        }
        command.spawn()
    }

    /// The `PATH` of this process and behind it the folder of this program: a
    /// daemon that starts when somebody signs in has no more than the `PATH` of
    /// the system, and the connectors are installed beside `tasqx`.
    fn path(&self) -> Option<OsString> {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let own = self.program.parent()?.to_path_buf();
        std::env::join_paths(std::env::split_paths(&path).chain([own])).ok()
    }

    /// How `child` ended, or why it was made to.
    fn see_it_end(&self, mut child: Child) -> Result<Option<ExitStatus>, String> {
        let began = Instant::now();
        let process = child.id();
        let ended = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Ok(Some(status)),
                Ok(None) if self.is_over() => break Ok(stop(&mut child)),
                Ok(None) if began.elapsed() >= self.times.longest => {
                    stop(&mut child);
                    let minutes = self.times.longest.as_secs() / 60;
                    break Err(format!("took over {minutes} minutes and was stopped"));
                }
                Ok(None) => std::thread::sleep(POLL),
                Err(e) => {
                    stop(&mut child);
                    break Err(format!("was lost: {e}"));
                }
            }
        };
        sweep(process);
        ended
    }
}

/// End `child` and its connector. It ends itself when its stdin does.
fn stop(child: &mut Child) -> Option<ExitStatus> {
    drop(child.stdin.take());
    let began = Instant::now();
    while began.elapsed() < ENDS_WITHIN {
        if let Ok(Some(_)) = child.try_wait() {
            return None;
        }
        std::thread::sleep(POLL);
    }
    #[cfg(unix)]
    if let Ok(process) = libc::pid_t::try_from(child.id()) {
        // SAFETY: `kill` takes two numbers. The group is the child's own, and
        // it has not been waited for, so its number is not another's.
        unsafe { libc::kill(-process, libc::SIGKILL) };
    }
    let _ = child.kill();
    let _ = child.wait();
    None
}

/// `None` for one that was stopped with the daemon.
fn how(status: Option<ExitStatus>) -> Ended {
    let Some(code) = status.and_then(|status| status.code()) else {
        return Ended::GaveWay;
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
