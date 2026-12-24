//! A sync that the daemon starts: this same program as `tasqx sync`, in a
//! process of its own (D366). A connector that is slow or stuck is in there, and
//! holds up nothing of the daemon. It ends with the daemon.

use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::mpsc::{sync_channel, Receiver};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tasqx_core::{ApiError, Engine};

use super::automatic::Connection;
use super::work_dir::sweep;

/// How long a sync that is told to end may take before it is killed.
const ENDS_WITHIN: Duration = Duration::from_secs(3);

const POLL: Duration = Duration::from_millis(50);

/// The exit code of one that gave way, where there is one (`EX_TEMPFAIL`).
pub(super) const GAVE_WAY: i32 = 75;

/// How its process ended, `None` when it was stopped with the daemon, or why it
/// was made to end.
pub(super) type Exit = Result<Option<ExitStatus>, String>;

/// How to start a sync of the store of this daemon.
#[derive(Debug, Clone)]
pub(super) struct Starter {
    /// This program. It is found once: what is at its path after an update is
    /// another one, or nothing.
    pub(super) program: PathBuf,
    pub(super) socket: String,
    pub(super) store: PathBuf,
}

/// A sync that ran.
pub(super) struct Ran {
    pub(super) exit: Exit,
    /// What it answered with `--json`: `null` when it could not.
    said: Value,
    /// The connection as it left it, `None` when it did not say.
    pub(super) ran_on: Option<Connection>,
}

/// Where a sync that a daemon started puts [`Ran::ran_on`]: in its result, or in
/// the `data` of its error. The daemon takes it out.
const RAN_ON: &str = "ran_on";

/// What a sync answers the daemon that started it.
pub(super) fn beside(
    ended: Result<Value, ApiError>,
    ran_on: &Connection,
) -> Result<Value, ApiError> {
    match ended {
        Ok(mut did) => {
            did[RAN_ON] = ran_on.0.clone();
            Ok(did)
        }
        Err(e) => {
            let data = e.data.clone().filter(Value::is_object);
            let mut data = data.unwrap_or_else(|| json!({}));
            data[RAN_ON] = ran_on.0.clone();
            Err(ApiError::new(e.code, e.message, Some(data)))
        }
    }
}

fn taken_out(said: &mut Value) -> Option<Connection> {
    let of_error = said
        .pointer_mut("/error/data")
        .and_then(Value::as_object_mut);
    let Some(data) = of_error else {
        return said.as_object_mut()?.remove(RAN_ON).map(Connection);
    };
    let ran_on = data.remove(RAN_ON);
    if data.is_empty() {
        said["error"].as_object_mut()?.remove("data");
    }
    ran_on.map(Connection)
}

impl Ran {
    /// What it did, or the `error` that it ended in. `None` when it was stopped
    /// with the daemon or gave way, which is no end of a sync.
    pub(super) fn outcome(&self) -> Option<Result<Value, Value>> {
        let failed = |why: &str| {
            let message = format!("sync: the sync {why}");
            Some(Err(json!({ "code": "internal", "message": message })))
        };
        let status = match &self.exit {
            Ok(status) => (*status)?,
            Err(why) => return failed(why),
        };
        let error = &self.said["error"];
        match status.code() {
            Some(GAVE_WAY) => None,
            Some(0) if self.said.is_object() => Some(Ok(self.said.clone())),
            _ if error.is_object() => Some(Err(error.clone())),
            _ => failed("ended before it could say why"),
        }
    }
}

impl Starter {
    /// `None` for a store in memory, which has nothing to sync.
    pub(super) fn of(engine: &Engine, socket: &str) -> Option<Starter> {
        Some(Starter {
            program: std::env::current_exe().ok()?,
            socket: socket.to_string(),
            store: engine.store_path()?.into(),
        })
    }

    /// Run `tasqx sync <how>` and see it end: by itself, when `is_over`, or when
    /// it takes longer than `longest`.
    pub(super) fn run(&self, how: &str, longest: Duration, is_over: &dyn Fn() -> bool) -> Ran {
        let mut child = match self.start(how) {
            Ok(child) => child,
            Err(e) => {
                let why = format!("cannot start {}: {e}", self.program.display());
                return Ran {
                    exit: Err(why),
                    said: Value::Null,
                    ran_on: None,
                };
            }
        };
        let said = child.stdout.take().map(read_beside);
        let exit = see_it_end(child, longest, is_over);
        let said = said.and_then(|said| said.recv_timeout(ENDS_WITHIN).ok());
        let said = said.and_then(|said| serde_json::from_slice(&said).ok());
        let mut said: Value = said.unwrap_or_default();
        Ran {
            exit,
            ran_on: taken_out(&mut said),
            said,
        }
    }

    /// `tasqx sync <how>` through this daemon. It gets no secret: it reads them
    /// where `tasqx sync` does, and none is in its arguments.
    fn start(&self, how: &str) -> std::io::Result<Child> {
        let mut command = Command::new(&self.program);
        command
            .args(["--json", "--socket", &self.socket, "sync", how])
            // Should the daemon be gone by then, it is still this store.
            .env("TASQX_DB", &self.store)
            .env("PATH", self.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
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
    pub(super) fn path(&self) -> OsString {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let own = self.program.parent().map(Path::to_path_buf);
        let all = std::env::join_paths(std::env::split_paths(&path).chain(own));
        all.unwrap_or(path)
    }
}

/// All that a sync prints, read while it runs: one that nobody reads stops when
/// the pipe is full. A connector that outlives it can keep the pipe open, so
/// nobody waits for the end of it without a limit.
fn read_beside(mut out: ChildStdout) -> Receiver<Vec<u8>> {
    let (tell, said) = sync_channel(1);
    std::thread::spawn(move || {
        let mut all = Vec::new();
        let _ = out.read_to_end(&mut all);
        let _ = tell.send(all);
    });
    said
}

/// How `child` ended, or why it was made to.
fn see_it_end(mut child: Child, longest: Duration, is_over: &dyn Fn() -> bool) -> Exit {
    let began = Instant::now();
    let process = child.id();
    let ended = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(Some(status)),
            Ok(None) if is_over() => break Ok(stop(&mut child)),
            Ok(None) if began.elapsed() >= longest => {
                stop(&mut child);
                let minutes = longest.as_secs() / 60;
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
