//! A real `tasqx mcp serve` as a child process, on a store of its own, that
//! cannot outlive its deadline, an interrupt or this run.

use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::exchange::Wire;
use crate::serve::{read_capped_line, StdinLine};

/// The longest line read from the server: forty times today's tool list.
const MAX_LINE: usize = 1024 * 1024;
/// How much of the end of the server's log is read.
const LOG_TAIL: u64 = 4096;
/// Lines read ahead of the exchange before the reader waits.
const READ_AHEAD: usize = 16;

/// A directory only this run uses, removed when it goes out of scope.
pub(super) struct Scratch(PathBuf);

impl Scratch {
    /// Under `base`, made absolute first: the server starts in another
    /// directory. The server reads its store and config paths as Unicode and
    /// falls back to the user's own when they are not, so such a path is
    /// refused here.
    pub(super) fn new(base: &Path) -> Result<Scratch, String> {
        let base = std::path::absolute(base)
            .map_err(|e| format!("cannot resolve the temporary directory: {e}"))?;
        if base.to_str().is_none() {
            return Err(format!(
                "the temporary directory {} is not valid Unicode; set TMPDIR or TEMP to another",
                base.display()
            ));
        }
        let dir = base.join(format!("tasqx-selftest-{}", tasqx_core::clock::uuid_v7()));
        // `create`, not `create_dir_all`: a directory that already exists is
        // not ours to use, let alone to remove.
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder
            .create(&dir)
            .map_err(|e| format!("no temporary directory: {e}"))?;
        Ok(Scratch(dir))
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Windows can hold a file for a moment after its process has gone.
        for _ in 0..40 {
            if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        eprintln!(
            "warning: could not remove the temporary directory {}",
            self.0.display()
        );
    }
}

/// The command that serves `dir` and nothing else: every variable of the
/// caller is gone, so no store, config, socket, pinned clock or agent home of
/// the user's can reach it, and with no `PATH` it finds no other program.
pub(super) fn server_command(exe: &Path, dir: &Path) -> Command {
    let mut c = Command::new(exe);
    c.args(["--no-daemon", "mcp", "serve", "--scope", "write"])
        .env_clear()
        .env("TASQX_DB", dir.join("tasks.db"))
        .env("TASQX_CONFIG_DIR", dir);
    for name in ["HOME", "USERPROFILE", "TMPDIR", "TEMP", "TMP"] {
        c.env(name, dir);
    }
    // Windows programs do not start reliably without it.
    if let Some(root) = std::env::var_os("SystemRoot") {
        c.env("SystemRoot", root);
    }
    c
}

type Line = Result<Vec<u8>, String>;

/// The running server. It is killed when this is dropped, whatever state it is
/// in: its store is thrown away with it.
pub(super) struct Served {
    child: Arc<Mutex<Child>>,
    stdin: ChildStdin,
    lines: Receiver<Line>,
    /// Why the watchdog ended the server, once it has.
    stopped: Arc<OnceLock<&'static str>>,
    /// Dropped with the rest, which ends the watchdog.
    _alive: Sender<()>,
    log: PathBuf,
}

impl Served {
    pub(super) fn start(
        mut command: Command,
        dir: &Path,
        limit: Duration,
        interrupted: &'static AtomicBool,
    ) -> Result<Served, String> {
        let log = dir.join("stderr.log");
        let stderr = std::fs::File::create(&log).map_err(|e| format!("no log file: {e}"))?;
        let mut child = command
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr)
            .spawn()
            .map_err(|e| format!("could not start the server: {e}"))?;
        let stdin = child.stdin.take().expect("stdin is piped");
        let stdout = child.stdout.take().expect("stdout is piped");
        let (alive, gone) = channel();
        let (tx, lines) = sync_channel(READ_AHEAD);
        // Guarded from here on: what fails below still ends the child.
        let served = Served {
            child: Arc::new(Mutex::new(child)),
            stdin,
            lines,
            stopped: Arc::default(),
            _alive: alive,
            log,
        };
        let (child, stopped) = (served.child.clone(), served.stopped.clone());
        let deadline = Instant::now() + limit;
        spawn(move || watch(&child, &stopped, &gone, deadline, interrupted))?;
        spawn(move || pump(stdout, &tx))?;
        Ok(served)
    }

    /// Why nothing more can be said to or read from the server.
    fn ended(&self) -> String {
        match self.stopped.get() {
            Some(why) => (*why).to_string(),
            None => format!("the server stopped: {}", last_words(&self.log)),
        }
    }
}

fn spawn(body: impl FnOnce() + Send + 'static) -> Result<(), String> {
    thread::Builder::new()
        .spawn(body)
        .map(drop)
        .map_err(|e| format!("could not start a thread: {e}"))
}

/// End the server at the deadline or on an interrupt. That closes both pipes,
/// so a read and a write that wait on it both return.
fn watch(
    child: &Mutex<Child>,
    stopped: &OnceLock<&'static str>,
    gone: &Receiver<()>,
    deadline: Instant,
    interrupted: &AtomicBool,
) {
    while gone.recv_timeout(Duration::from_millis(20)) == Err(RecvTimeoutError::Timeout) {
        let why = if interrupted.load(Ordering::SeqCst) {
            "interrupted"
        } else if Instant::now() >= deadline {
            "the server did not finish in time"
        } else {
            continue;
        };
        let _ = stopped.set(why);
        let _ = child.lock().unwrap_or_else(PoisonError::into_inner).kill();
        return;
    }
}

/// Hand on each line of the server's stdout until it closes or nobody reads.
fn pump(stdout: ChildStdout, tx: &SyncSender<Line>) {
    let mut reader = BufReader::new(stdout);
    loop {
        let mut line = Vec::new();
        let got = match read_capped_line(&mut reader, &mut line, MAX_LINE) {
            Ok(StdinLine::Line) => Ok(line),
            Ok(StdinLine::TooLong) => Err(format!("a line over {MAX_LINE} bytes on stdout")),
            Ok(StdinLine::Eof) | Err(_) => return,
        };
        if tx.send(got).is_err() {
            return;
        }
    }
}

fn last_words(log: &Path) -> String {
    let tail = || -> std::io::Result<Vec<u8>> {
        let mut file = std::fs::File::open(log)?;
        let from = file.metadata()?.len().saturating_sub(LOG_TAIL);
        file.seek(SeekFrom::Start(from))?;
        let mut bytes = Vec::new();
        file.take(LOG_TAIL).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    let bytes = tail().unwrap_or_default();
    let said = String::from_utf8_lossy(&bytes);
    let last = said.lines().rev().find(|l| !l.trim().is_empty());
    last.unwrap_or("nothing on stderr").to_string()
}

impl Wire for Served {
    fn send(&mut self, message: &Value) -> Result<(), String> {
        writeln!(self.stdin, "{message}")
            .and_then(|()| self.stdin.flush())
            .map_err(|_| self.ended())
    }

    fn recv(&mut self) -> Result<Value, String> {
        let got = self.lines.recv();
        if self.stopped.get().is_some() {
            return Err(self.ended());
        }
        let line = got.map_err(|_| self.ended())??;
        serde_json::from_slice(&line).map_err(|e| format!("a line that is not JSON on stdout: {e}"))
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        let mut child = self.child.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[cfg(test)]
mod tests;
