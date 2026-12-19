//! #236.5: `tasqx watch` used to exit 1 the moment its daemon connection died
//! (a restart, an upgrade, `daemon.idle_timeout` firing) and never tried
//! again — a pane meant to be left open for a day went silently dead and
//! nobody noticed until it stopped moving. This drives a real `tasqx watch`
//! subprocess against a real `tasqx daemon` subprocess, kills that daemon
//! process outright (so the OS actually closes the socket, the way a real
//! restart or `kill` does), starts a second daemon on the same socket path,
//! and asserts the `watch` subprocess is still running throughout and resumes
//! streaming events once the second daemon answers.
#![cfg(unix)]

mod common;

use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// Ready means a connect succeeds, not that the file exists: `bind(2)`
/// creates the socket file before `listen(2)` lets anyone in, and a `watch`
/// started in that window is refused with "no daemon reachable" (#1152).
fn wait_for_socket(path: &str, deadline: Instant) -> bool {
    while Instant::now() < deadline {
        if UnixStream::connect(path).is_ok() {
            return true;
        }
        thread::sleep(Duration::from_millis(10));
    }
    false
}

fn spawn_daemon(dir: &Path, sock: &str, db: &Path) -> Child {
    let child = common::raw_bin(dir, db)
        .arg("daemon")
        .arg("--socket")
        .arg(sock)
        .arg("--db")
        .arg(db)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn tasqx daemon");
    assert!(
        wait_for_socket(sock, Instant::now() + Duration::from_secs(10)),
        "daemon never accepted a connection at {sock}"
    );
    child
}

#[test]
fn watch_reconnects_after_its_daemon_dies_instead_of_exiting() {
    let dir = common::scratch("watchrc");
    let db = dir.join("tasks.db");
    let sock = dir.join("d.sock").to_string_lossy().into_owned();

    let mut daemon1 = spawn_daemon(&dir, &sock, &db);

    let mut watch = common::raw_bin(&dir, &db)
        .args(["watch", "@working"])
        .env("TASQX_SOCK", &sock)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn tasqx watch");

    let stdout = BufReader::new(watch.stdout.take().expect("piped stdout"));
    let stderr = BufReader::new(watch.stderr.take().expect("piped stderr"));
    let (out_tx, out_rx) = mpsc::channel::<String>();
    let (err_tx, err_rx) = mpsc::channel::<String>();
    thread::spawn(move || {
        for line in stdout.lines().map_while(Result::ok) {
            if out_tx.send(line).is_err() {
                break;
            }
        }
    });
    thread::spawn(move || {
        for line in stderr.lines().map_while(Result::ok) {
            if err_tx.send(line).is_err() {
                break;
            }
        }
    });

    // The initial paint proves the subprocess connected and subscribed.
    out_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("watch must paint the working set once connected");

    // Kill daemon 1 outright — a real process death, the way a restart, an
    // upgrade or `kill` ends one, so the OS actually closes `watch`'s socket
    // rather than leaving it half-open.
    let _ = daemon1.kill();
    let _ = daemon1.wait();

    // While nothing is listening, the fixed `watch` must still be running —
    // the pre-fix behaviour was `exit(1)` the instant the read failed.
    thread::sleep(Duration::from_millis(500));
    assert!(
        watch.try_wait().expect("poll child status").is_none(),
        "watch must not exit when its daemon connection dies; it should retry"
    );

    // The reconnect status line must appear on stderr while no daemon answers.
    let saw_reconnecting = {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut saw = false;
        while Instant::now() < deadline {
            match err_rx.recv_timeout(Duration::from_millis(200)) {
                Ok(line) => {
                    if line.contains("reconnecting") {
                        saw = true;
                        break;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        saw
    };
    assert!(
        saw_reconnecting,
        "expected a visible reconnecting status line on stderr while no daemon answers"
    );

    // Bring a second daemon up on the exact same socket path and prove watch
    // resumes: adding a task must produce a fresh event/repaint on stdout.
    let mut daemon2 = spawn_daemon(&dir, &sock, &db);
    {
        let adder = common::raw_bin(&dir, &db)
            .env("TASQX_SOCK", &sock)
            .args(["add", "reconnect proof"])
            .output()
            .expect("add through the reconnected daemon");
        assert!(
            adder.status.success(),
            "add must succeed against the second daemon: {}",
            String::from_utf8_lossy(&adder.stderr)
        );
    }

    let resumed = out_rx.recv_timeout(Duration::from_secs(15));
    assert!(
        resumed.is_ok(),
        "watch must resume streaming once a new daemon answers on the same socket"
    );

    let _ = watch.kill();
    let _ = watch.wait();
    let _ = daemon2.kill();
    let _ = daemon2.wait();
    let _ = std::fs::remove_file(&db);
    let _ = std::fs::remove_file(&sock);
}
