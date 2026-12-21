//! A real daemon on a scratch store, and what the connection tests watch it with.

use super::super::*;

/// A real `tasqx daemon` (the root workspace's debug build) on a scratch
/// store and its own socket, so nothing here reaches a real store or the
/// default socket. Killed and cleaned up on drop.
pub(super) struct ScratchDaemon {
    pub(super) child: std::process::Child,
    dir: std::path::PathBuf,
    pub(super) socket: String,
}

impl ScratchDaemon {
    pub(super) fn start(tag: &str) -> Self {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let bin = root
            .join("target/debug")
            .join(format!("tasqx{}", std::env::consts::EXE_SUFFIX));
        assert!(
            bin.exists(),
            "no tasqx binary at {} — run `cargo build -p tasqx-cli` at the repo root",
            bin.display()
        );
        // Short: a macOS temp dir plus this name plus /d.sock has to stay
        // under the 104-byte Unix socket path limit.
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos();
        let name = format!("tqd-{tag}-{}-{stamp}", std::process::id());
        let dir = std::env::temp_dir().join(&name);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("tasks.db");
        // Windows takes a bare pipe name; Unix a socket path.
        let socket = if cfg!(windows) {
            name
        } else {
            dir.join("d.sock").to_string_lossy().into_owned()
        };
        let child = std::process::Command::new(&bin)
            .args(["--no-daemon", "--socket", &socket, "daemon", "--db"])
            .arg(&db)
            .env("TASQX_DB", &db)
            .env("TASQX_SOCK", &socket)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn the scratch daemon");
        let daemon = ScratchDaemon { child, dir, socket };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while open_stream(&daemon.socket).is_err() {
            assert!(
                std::time::Instant::now() < deadline,
                "the scratch daemon never listened on {}",
                daemon.socket
            );
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        daemon
    }
}

impl Drop for ScratchDaemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// What a connection hands the webview, caught on channels.
#[derive(Clone)]
pub(super) struct Caught {
    lines: mpsc::Sender<String>,
    closed: mpsc::Sender<String>,
}

impl Sink for Caught {
    fn line(&self, line: String) {
        let _ = self.lines.send(line);
    }
    fn closed(&self, reason: String) {
        let _ = self.closed.send(reason);
    }
}

pub(super) fn caught() -> (Caught, mpsc::Receiver<String>, mpsc::Receiver<String>) {
    let (lines, lines_rx) = mpsc::channel();
    let (closed, closed_rx) = mpsc::channel();
    (Caught { lines, closed }, lines_rx, closed_rx)
}

/// The wait for something that has to happen: generous, so a loaded CI
/// runner does not flake, and a deadlock still fails rather than hangs.
pub(super) const REPLY: std::time::Duration = std::time::Duration::from_secs(10);
/// The window in which something that must not happen is looked for.
pub(super) const QUIET: std::time::Duration = std::time::Duration::from_millis(300);

pub(super) fn capabilities(id: &str) -> String {
    format!(r#"{{"tasqx":"1","id":"{id}","method":"core.capabilities","params":{{}}}}"#)
}

/// Return once the live connection's reader is parked in a read the
/// kernel holds pending (`ERROR_IO_PENDING`), which is the state the old
/// synchronous handle deadlocked in. A Unix socket's read and write never
/// wait on each other, and it offers no such signal, so there a short
/// pause stands in.
pub(super) fn wait_until_the_reader_is_parked(daemon: &Daemon) {
    #[cfg(windows)]
    {
        let deadline = std::time::Instant::now() + REPLY;
        loop {
            let parked = daemon
                .live
                .lock()
                .unwrap()
                .as_ref()
                .map_or(0, |conn| conn.stream.parked_reads());
            if parked > 0 {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the reader never parked in a pending read"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    #[cfg(unix)]
    {
        let _ = daemon;
        std::thread::sleep(QUIET);
    }
}

/// An open the test holds: it reports when it has started, then waits for
/// the test's go before it opens `socket`.
pub(super) fn held_open(
    socket: String,
) -> (
    impl FnOnce() -> std::io::Result<Stream> + Send + 'static,
    mpsc::Receiver<()>,
    mpsc::Sender<()>,
) {
    let (started_tx, started) = mpsc::channel();
    let (go, go_rx) = mpsc::channel::<()>();
    let open = move || {
        let _ = started_tx.send(());
        let _ = go_rx.recv();
        open_stream(&socket)
    };
    (open, started, go)
}
