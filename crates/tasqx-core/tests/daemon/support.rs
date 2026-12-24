//! The rig: a daemon on a socket of its own, and the waits on what it answers,
//! pushes and returns.

use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::Duration;
use std::{io, thread};
use tasqx_core::daemon;
use tasqx_core::daemon::Frame;
use tasqx_core::{Engine, Notification, Notifier};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A unique (db path, socket address) pair, isolated per test.
pub(super) fn unique_target() -> (String, String) {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let stem = format!("tasqx-test-{pid}-{n}-{nanos}");
    let db = std::env::temp_dir().join(format!("{stem}.db"));
    let sock = if cfg!(windows) {
        // A bare, safe name → mapped to \\.\pipe\<name> by the transport.
        stem
    } else {
        std::env::temp_dir()
            // Short: macOS allows 103 bytes for the whole path.
            .join(format!("{pid}-{n}.sock"))
            .to_string_lossy()
            .into_owned()
    };
    (db.to_string_lossy().into_owned(), sock)
}

/// A notifier that records every delivery, so a test can assert on reminder
/// delivery with no OS notification transport anywhere in the picture (§9).
#[derive(Default)]
pub(super) struct Collecting {
    seen: Mutex<Vec<Notification>>,
    arrived: Condvar,
}

impl Notifier for Collecting {
    fn notify(&self, n: &Notification) {
        self.seen.lock().unwrap().push(n.clone());
        self.arrived.notify_all();
    }
}

impl Collecting {
    pub(super) fn titles(&self) -> Vec<String> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .map(|n| n.title.clone())
            .collect()
    }

    /// Block until a notification titled `title` has been delivered.
    ///
    /// A `reminded` push does not mean the notifier has run (#1139). The
    /// reminder tick writes the event, releases the engine lock and only then
    /// calls `notify`, and the daemon's poller is free to pump that row to
    /// subscribers in between. Under load a test woke by the push read the
    /// collector before `notify` had happened and saw `[]`. The budget only
    /// separates slow from broken, as in [`wait_for_op`].
    pub(super) fn wait_for(&self, title: &str) {
        let (_seen, waited) = self
            .arrived
            .wait_timeout_while(self.seen.lock().unwrap(), SLOW_NOT_BROKEN, |seen| {
                !seen.iter().any(|n| n.title == title)
            })
            .unwrap();
        assert!(
            !waited.timed_out(),
            "no {title:?} notification arrived within the deadline"
        );
    }
}

/// Start a daemon in a background thread; returns the shutdown flag once the
/// socket is connectable (bounded wait).
pub(super) fn start_daemon(db: &str, sock: &str) -> Arc<AtomicBool> {
    start_daemon_with_notifier(db, sock, daemon::DaemonOptions::default().notifier)
}

/// [`start_daemon`], with the reminder notifier injected.
pub(super) fn start_daemon_with_notifier(
    db: &str,
    sock: &str,
    notifier: Arc<dyn Notifier>,
) -> Arc<AtomicBool> {
    start_daemon_with_options(db, sock, notifier, false)
}

/// [`start_daemon`], with the notifier and the `[tokens] enabled` opt-in
/// injected (#17): the seam the attribution integration tests use to turn the
/// third background thread on or off.
pub(super) fn start_daemon_with_options(
    db: &str,
    sock: &str,
    notifier: Arc<dyn Notifier>,
    tokens_enabled: bool,
) -> Arc<AtomicBool> {
    let shutdown = Arc::new(AtomicBool::new(false));
    let sd = shutdown.clone();
    let db = db.to_string();
    let sk = sock.to_string();
    thread::spawn(move || {
        let engine = Engine::open(&db).expect("open engine");
        let options = daemon::DaemonOptions {
            notifier,
            tokens_enabled,
            ..Default::default()
        };
        daemon::serve_with_options(engine, &sk, sd, options).expect("serve");
    });
    wait_until_serving(sock);
    shutdown
}

/// How long a daemon gets to come up, to stop or to push an event. Healthy
/// runs need a fraction of a second, so the budget costs nothing when things
/// work — but it used to be a hard 2s, which the coverage job's instrumented build on a busy CI
/// runner overran on 2026-07-21 with the daemon code untouched. A generous
/// wall-clock budget makes "slow" and "broken" distinguishable; only "broken"
/// should be red.
pub(super) const SLOW_NOT_BROKEN: Duration = Duration::from_secs(20);

/// Block until the daemon at `sock` has ANSWERED a request, not merely until
/// its socket accepts a connection.
///
/// `serve_with_options` binds before it reads the event watermark and spawns
/// the poller and the reminder scheduler, and the kernel completes a connect
/// into the listen backlog as soon as the bind is done. A bare connect was
/// therefore proof of nothing: under load a test that damaged the store right
/// after it could beat `serve` to its first `max_event_rowid` and get
/// "event watermark initialization failed" instead of the component failure
/// it was asserting on (#1150). The same window sits inside `bind` itself,
/// between creating the socket and narrowing it to 0600, which is what
/// `unix_socket_is_owner_only_even_for_a_custom_path` read as 0755 under load
/// (#1151). A response comes from the accept loop, which runs only after all
/// of that setup.
///
/// The request is `subscribe` because the daemon does nothing after its answer.
/// After any other request the connection thread still reads the event log (the
/// event pump), so a test that damaged the store right after this wait could get
/// that failure instead of the background component's it was asserting on.
///
/// A daemon that closes the connection unanswered has already left `serve`:
/// its setup is over either way, and why it left (an idle timeout shorter
/// than a loaded machine's accept latency, or a failure) is `serve`'s return
/// value for the caller to judge, not this wait's.
fn wait_until_serving(sock: &str) {
    let deadline = std::time::Instant::now() + SLOW_NOT_BROKEN;
    while std::time::Instant::now() < deadline {
        if let Some(mut c) = daemon::try_connect(sock) {
            match c.request("subscribe", &json!({})) {
                Ok(_) => return,
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return,
                Err(e) => panic!("daemon at {sock} accepted but did not answer: {e}"),
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("daemon never became connectable at {sock} within {SLOW_NOT_BROKEN:?}");
}

/// [`start_daemon_with_options`], with `serve`'s result handed back over a
/// channel instead of `expect`ed inside a detached thread.
///
/// A supervised background fault does not panic: `report_fatal` sends on the
/// `fatal` channel and the accept loop turns that into an `Err` *return* from
/// `serve` naming the component. A daemon started with `.expect("serve")` throws
/// that return value away in a thread nobody joins, so such a test can only
/// notice that the daemon vanished — never which of the four supervised
/// components died, which is the whole contract. Every fatal-path test needs
/// this variant.
pub(super) fn start_daemon_observing_failure(
    db: &str,
    sock: &str,
    tokens_enabled: bool,
) -> (
    Arc<AtomicBool>,
    mpsc::Receiver<io::Result<()>>,
    thread::JoinHandle<()>,
) {
    start_daemon_observing_result(
        db,
        sock,
        daemon::DaemonOptions {
            tokens_enabled,
            ..Default::default()
        },
    )
}

/// The general form: serve with arbitrary options and hand `serve`'s return
/// value back over a channel.
///
/// Both callers need the return value for the same reason — a daemon that ends
/// on its own does so by RETURNING, whether the reason is a supervised
/// component failing (`Err`) or D5's idle timeout (`Ok`), and a detached thread
/// throws that away. Written once so the readiness wait, the flag and the join
/// handle do not exist twice with a chance to differ.
pub(super) fn start_daemon_observing_result(
    db: &str,
    sock: &str,
    options: daemon::DaemonOptions,
) -> (
    Arc<AtomicBool>,
    mpsc::Receiver<io::Result<()>>,
    thread::JoinHandle<()>,
) {
    let started = spawn_daemon(db, sock, options);
    wait_until_serving(sock);
    started
}

/// [`start_daemon_observing_result`] without the wait, for a test whose own
/// client has to be the first one there.
pub(super) fn spawn_daemon(
    db: &str,
    sock: &str,
    options: daemon::DaemonOptions,
) -> (
    Arc<AtomicBool>,
    mpsc::Receiver<io::Result<()>>,
    thread::JoinHandle<()>,
) {
    let shutdown = Arc::new(AtomicBool::new(false));
    let sd = shutdown.clone();
    let owned_db = db.to_string();
    let sk = sock.to_string();
    let (result_tx, result_rx) = mpsc::channel();
    let server = thread::spawn(move || {
        let engine = Engine::open(&owned_db).expect("open server engine");
        let result = daemon::serve_with_options(engine, &sk, sd, options);
        let _ = result_tx.send(result);
    });
    (shutdown, result_rx, server)
}

/// Wait for `serve` to return, assert it returned a *failure*, and yield the
/// message. Shared by the supervision tests so the shutdown/join bookkeeping is
/// written once.
pub(super) fn fatal_message(
    result_rx: &mpsc::Receiver<io::Result<()>>,
    shutdown: &Arc<AtomicBool>,
    server: thread::JoinHandle<()>,
) -> String {
    let observed = result_rx.recv_timeout(SLOW_NOT_BROKEN);
    // Flagged only AFTER the recv: setting it first would let a daemon that
    // ignored the fault still return `Ok`, and the test would read that as a
    // pass. On the timeout path it is the only way to reap the thread.
    shutdown.store(true, Ordering::Relaxed);
    if observed.is_err() {
        let _ = result_rx.recv_timeout(Duration::from_secs(2));
    }
    server.join().expect("server thread");
    observed
        .expect("daemon stayed alive after a supervised background component failed")
        .expect_err("daemon reported a clean shutdown after a supervised component failed")
        .to_string()
}

pub(super) fn ok(env: &Value) -> &Value {
    assert_eq!(
        env.get("ok"),
        Some(&Value::Bool(true)),
        "expected ok envelope, got {env}"
    );
    env.get("result").expect("result field")
}

/// Subscribe and return a receiver of every event push (drained off-thread).
pub(super) fn subscribe_events(sock: &str) -> mpsc::Receiver<Value> {
    let mut sub = daemon::try_connect(sock).expect("connect sub");
    sub.subscribe().expect("subscribe");
    let (tx, rx) = mpsc::channel::<Value>();
    thread::spawn(move || {
        while let Ok(Some(frame)) = sub.next_frame() {
            if let Frame::Event(v) = frame {
                if tx.send(v).is_err() {
                    break;
                }
            }
        }
    });
    rx
}

/// Wait for a `task.changed` push carrying `op`, ignoring the others.
///
/// The budget was 5 s, but a `reminded` or `tokens.attributed` push follows a
/// commit a background thread makes, and on a file store that commit waits on
/// the disk: a loaded Windows runner took 7 to 15 s over a store open (#143,
/// #156).
pub(super) fn wait_for_op(rx: &mpsc::Receiver<Value>, op: &str) -> Value {
    wait_for_op_within(rx, op, SLOW_NOT_BROKEN)
}

/// [`wait_for_op`] on a stated budget, for a wait that also has to cover a
/// reminder set in the future. A liveness budget that is too small does not
/// make a test stricter, it makes it a coin toss.
pub(super) fn wait_for_op_within(rx: &mpsc::Receiver<Value>, op: &str, within: Duration) -> Value {
    let deadline = std::time::Instant::now() + within;
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        assert!(
            !left.is_zero(),
            "no {op:?} push arrived within the deadline"
        );
        match rx.recv_timeout(left) {
            Ok(v) => {
                if v["data"]["op"] == json!(op) {
                    return v;
                }
            }
            Err(_) => panic!("no {op:?} push arrived within the deadline"),
        }
    }
}

/// Wait for `serve` to return, or say what it was still doing instead.
pub(super) fn serve_result(
    result_rx: &mpsc::Receiver<io::Result<()>>,
    within: Duration,
) -> Option<io::Result<()>> {
    result_rx.recv_timeout(within).ok()
}

/// A unique temp directory for a synthetic transcript, isolated per test.
pub(super) fn unique_dir(label: &str) -> std::path::PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("tasqx-attr-it-{label}-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
