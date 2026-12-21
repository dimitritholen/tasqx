//! The rig: a board in front of a daemon with a store of its own, and the raw
//! HTTP the tests speak to it.

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use tasqx_core::board::{Board, BoardOptions};
use tasqx_core::{daemon, Engine};

pub(super) const TOKEN: &str = "t0ken-0123456789abcdef";

pub(super) const PAGE: &str = "<!doctype html><title>board-test-page</title>";

/// A directory of this rig's own: its store and, off Windows, its socket.
///
/// `tempfile` names it at random and creates it new, so a rig can never open
/// a store an earlier run left behind (task 103). The old names were
/// `tasqx-board-test-<pid>-<n>` in the shared temp dir, never removed, and a
/// reused PID handed a test the earlier process's tasks.
pub(super) struct Scratch {
    pub(super) dir: tempfile::TempDir,
    db: String,
    pub(super) socket: String,
}

pub(super) fn scratch() -> Scratch {
    let dir = tempfile::Builder::new()
        .prefix("tasqx-board-test-")
        .tempdir()
        .expect("scratch dir");
    let db = dir.path().join("tasks.db").to_string_lossy().into_owned();
    let socket = if cfg!(windows) {
        // The dir's random name, as a bare pipe name: as unique as the dir.
        dir.path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    } else {
        dir.path().join("d.sock").to_string_lossy().into_owned()
    };
    Scratch { dir, db, socket }
}

/// An empty store migrated once for this binary, written into every rig.
///
/// Migrating a new file is a few dozen commits, each one a WAL sync, and
/// that disk work is all of a daemon's start-up. On a loaded Windows runner
/// (task 80) four rigs migrating at once took 18s and more to come up, where
/// opening a copy of a migrated store is one file write and a few reads. The
/// board tests are about the board: migrations have their own tests in
/// `storage.rs`.
fn migrated_store() -> &'static [u8] {
    static TEMPLATE: OnceLock<Vec<u8>> = OnceLock::new();
    TEMPLATE.get_or_init(|| {
        let s = scratch();
        // Dropped at once: closing the only connection checkpoints the WAL
        // into the file, so the bytes read below are the whole store.
        drop(Engine::open(&s.db).expect("migrate the template store"));
        std::fs::read(&s.db).expect("read the template store")
    })
}

/// How long a daemon gets to answer its first request. A healthy start takes
/// milliseconds; the budget only separates slow from broken, as in
/// `daemon/support.rs`, and a daemon that fails to start is reported the moment
/// its thread ends, not when this runs out.
pub(super) const SLOW_NOT_BROKEN: Duration = Duration::from_secs(20);

/// A daemon serving on a thread: its shutdown flag, and the channel its
/// thread reports on when `serve` ends.
pub(super) struct Daemon {
    shutdown: Arc<AtomicBool>,
    ended: mpsc::Receiver<Step>,
}

enum Step {
    Opened(Duration),
    Ended(String),
}

/// Serve `db` at `sock` on a thread, and return it once the daemon has
/// ANSWERED a request.
///
/// The thread reports how it ended over a channel, so a store that will not
/// open or a socket that will not bind fails the caller at once with that
/// error. If the budget runs out instead, the panic says whether the store
/// had opened, which is the one fact the old "never became connectable"
/// message could not give.
pub(super) fn start_daemon(db: &str, sock: &str) -> Daemon {
    let t0 = Instant::now();
    let shutdown = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel();
    let (db, sk, sd) = (db.to_string(), sock.to_string(), shutdown.clone());
    thread::spawn(move || {
        let ended = match Engine::open(&db) {
            Err(e) => e.message.to_string(),
            Ok(engine) => {
                let _ = tx.send(Step::Opened(t0.elapsed()));
                let options = daemon::DaemonOptions::default();
                match daemon::serve_with_options(engine, &sk, sd, options) {
                    Ok(()) => "serve returned".to_string(),
                    Err(e) => format!("serve failed: {e}"),
                }
            }
        };
        let _ = tx.send(Step::Ended(ended));
    });
    let mut opened = None;
    let deadline = Instant::now() + SLOW_NOT_BROKEN;
    while Instant::now() < deadline {
        while let Ok(step) = rx.try_recv() {
            match step {
                Step::Opened(after) => opened = Some(after),
                Step::Ended(why) => panic!("daemon at {sock} ended before it answered: {why}"),
            }
        }
        if let Some(mut c) = daemon::try_connect(sock) {
            match c.request("core.capabilities", &json!({})) {
                Ok(_) => {
                    return Daemon {
                        shutdown,
                        ended: rx,
                    }
                }
                Err(e) => panic!("daemon at {sock} accepted but did not answer: {e}"),
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    match opened {
        Some(after) => panic!(
            "daemon at {sock} opened its store after {after:?} but did not answer \
             within {SLOW_NOT_BROKEN:?}"
        ),
        None => panic!("daemon at {sock} had not opened its store within {SLOW_NOT_BROKEN:?}"),
    }
}

pub(super) struct Rig {
    pub(super) port: u16,
    pub(super) socket: String,
    shutdown: Arc<AtomicBool>,
    /// The daemon behind the board, when the rig started one.
    daemon: Option<Daemon>,
    /// Dropped after the daemon has stopped, so its store can go with it.
    _scratch: Option<Scratch>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        if let Some(daemon) = &self.daemon {
            daemon.shutdown.store(true, Ordering::SeqCst);
            // Bounded: a daemon slow to leave costs this rig its cleanup, not
            // the test its result.
            let deadline = Instant::now() + SLOW_NOT_BROKEN;
            while let Some(left) = deadline.checked_duration_since(Instant::now()) {
                match daemon.ended.recv_timeout(left) {
                    Ok(Step::Opened(_)) => continue,
                    Ok(Step::Ended(_)) | Err(_) => break,
                }
            }
        }
    }
}

/// A board in front of a live daemon, writes enabled (`--scope write`).
pub(super) fn rig() -> Rig {
    live_rig(true)
}

/// A `--scope read` board in front of a live daemon.
pub(super) fn read_rig() -> Rig {
    live_rig(false)
}

/// A board in front of a daemon serving its own copy of [`migrated_store`].
fn live_rig(writes: bool) -> Rig {
    let s = scratch();
    std::fs::write(&s.db, migrated_store()).expect("write the migrated store");
    let daemon = start_daemon(&s.db, &s.socket);
    let mut rig = board_on(s.socket.clone(), writes);
    rig.daemon = Some(daemon);
    rig._scratch = Some(s);
    rig
}

/// A board in front of whatever `socket` names (possibly nothing).
pub(super) fn board_on(socket: String, writes: bool) -> Rig {
    let shutdown = Arc::new(AtomicBool::new(false));
    let board = Board::bind(
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        0,
        BoardOptions {
            socket: socket.clone(),
            token: TOKEN.into(),
            nonce: "nonce123".into(),
            page: PAGE.into(),
        },
        shutdown.clone(),
    )
    .expect("bind loopback")
    .with_writes(writes);
    let port = board.port();
    thread::spawn(move || board.serve());
    Rig {
        port,
        socket,
        shutdown,
        daemon: None,
        _scratch: None,
    }
}

pub(super) struct Reply {
    pub(super) status: u16,
    head: String,
    pub(super) body: String,
}

impl Reply {
    pub(super) fn header(&self, name: &str) -> Option<&str> {
        self.head.lines().find_map(|l| {
            let (n, v) = l.split_once(':')?;
            n.eq_ignore_ascii_case(name).then(|| v.trim())
        })
    }
}

/// One request, one reply (`Connection: close`).
pub(super) fn send(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Reply {
    let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\n");
    if !headers.iter().any(|(n, _)| n.eq_ignore_ascii_case("host")) {
        req.push_str(&format!("Host: 127.0.0.1:{port}\r\n"));
    }
    for (n, v) in headers {
        req.push_str(&format!("{n}: {v}\r\n"));
    }
    req.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
    s.write_all(req.as_bytes()).unwrap();
    let mut raw = String::new();
    s.read_to_string(&mut raw).unwrap();
    let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    Reply {
        status,
        head: head.to_string(),
        body: body.to_string(),
    }
}

pub(super) fn cookie(port: u16) -> String {
    format!("tasqx_board_{port}={TOKEN}")
}

pub(super) fn api(port: u16, envelope: &Value) -> Reply {
    send(
        port,
        "POST",
        "/api",
        &[
            ("Cookie", &cookie(port)),
            ("Content-Type", "application/json"),
        ],
        &envelope.to_string(),
    )
}

/// A write as the page sends it: the cookie and the board's own Origin.
pub(super) fn write(port: u16, method: &str, params: Value) -> Reply {
    write_from(
        port,
        Some(&format!("http://127.0.0.1:{port}")),
        method,
        params,
    )
}

pub(super) fn write_from(port: u16, origin: Option<&str>, method: &str, params: Value) -> Reply {
    let c = cookie(port);
    let mut headers = vec![("Cookie", c.as_str()), ("Content-Type", "application/json")];
    if let Some(o) = origin {
        headers.push(("Origin", o));
    }
    let env = json!({ "tasqx": "1", "id": "1", "method": method, "params": params });
    send(port, "POST", "/api", &headers, &env.to_string())
}

pub(super) fn envelope(rep: &Reply) -> Value {
    serde_json::from_str(&rep.body).unwrap_or_else(|_| panic!("not JSON: {}", rep.body))
}

/// Every event in the store, oldest first, as the daemon reports them.
pub(super) fn events(socket: &str) -> Vec<Value> {
    let mut c = daemon::try_connect(socket).expect("daemon");
    let env = c.request("event.list", &json!({ "limit": 1000 })).unwrap();
    let mut all = env["result"]["events"].as_array().unwrap().clone();
    all.reverse(); // event.list answers newest first
    all
}

pub(super) fn add(socket: &str, title: &str) -> (i64, i64) {
    let mut c = daemon::try_connect(socket).expect("daemon");
    let t = c.request("task.add", &json!({ "title": title })).unwrap();
    let sid = t["result"]["short_id"].as_i64().unwrap();
    (sid, task(socket, sid)["_rev"].as_i64().unwrap())
}

pub(super) fn task(socket: &str, sid: i64) -> Value {
    let mut c = daemon::try_connect(socket).expect("daemon");
    c.request("task.get", &json!({ "ref": sid })).unwrap()["result"].clone()
}
