//! What `work` puts back once the agent has exited: the timer and the claim.

use super::support::{stderr, Store};
use crate::common;
use std::process::{Command, Output};

#[test]
fn a_spawn_that_fails_still_stops_the_timer_and_releases_the_claim() {
    let s = Store::new("spawnfail");
    s.seed();
    // On PATH, but not executable: found, then refused by the OS.
    std::fs::write(s.bin.join("claude"), "not a program").unwrap();
    let out = s.run(&["work", "1", "--agent", "claude"]);
    assert!(!out.status.success(), "{out:?}");
    let t = s.task("1");
    assert_eq!(t["status"], "pending", "{t}");
    assert!(t["claimed_by"].is_null(), "{t}");
}

/// A `tasqx daemon` process serving `db` on `sock`, killed on drop.
struct Daemon(std::process::Child);

impl Daemon {
    fn start(s: &Store, sock: &str) -> Daemon {
        let child = common::raw_bin(&s.dir, &s.db)
            .env_remove("TASQX_NOW")
            .args(["--socket", sock, "daemon"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn tasqx daemon");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while tasqx_core::daemon::try_connect(sock).is_none() {
            assert!(std::time::Instant::now() < deadline, "daemon never came up");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        Daemon(child)
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// `tasqx --socket <sock> work 1 --agent claude` through a daemon that is
/// killed while the agent runs, and restarted on the same store when
/// `restart` is set, before the agent exits.
fn work_through_a_lost_daemon(tag: &str, restart: bool) -> (Store, Output, String) {
    let s = Store::new(tag);
    s.seed();
    let sock = s.dir.join("d.sock").display().to_string();
    let marker = s.dir.join("go");
    s.fake_agent_then(
        "claude",
        0,
        &format!(
            "n=0; while [ ! -f {m} ] && [ $n -lt 300 ]; do sleep 0.1; n=$((n+1)); done",
            m = marker.display()
        ),
    );
    let first = Daemon::start(&s, &sock);
    // No TASQX_DB here: the store is the daemon's, and only it can say which.
    let work = Command::new(common::tasqx_exe())
        .env("TASQX_CONFIG_DIR", &s.dir)
        .env_remove("TASQX_DB")
        .env_remove("TASQX_SOCK")
        .env_remove("TASQX_NOW")
        .env("PATH", format!("{}:/usr/bin:/bin", s.bin.display()))
        .args(["--socket", &sock, "work", "1", "--agent", "claude"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn tasqx work");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while s.read("claude.argv").is_empty() {
        assert!(std::time::Instant::now() < deadline, "the agent never ran");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    drop(first);
    let second = restart.then(|| Daemon::start(&s, &sock));
    std::fs::write(&marker, "").unwrap();
    let out = work.wait_with_output().unwrap();
    drop(second);
    (s, out, sock)
}

/// Routed through a daemon: the agent is told the same socket, and when the
/// connection `work` opened is gone by the time the agent exits (the daemon
/// drops idle clients after 15 minutes; here it is restarted mid-session),
/// cleanup reconnects: the timer is stopped and the claim released.
#[test]
fn through_a_daemon_the_agent_gets_the_socket_and_cleanup_survives_a_lost_connection() {
    let (s, out, sock) = work_through_a_lost_daemon("daemon", true);
    assert!(out.status.success(), "{out:?}");
    let t = s.task("1");
    assert_eq!(t["status"], "pending", "timer left running: {t}");
    assert!(t["claimed_by"].is_null(), "claim left held: {t}");
    assert!(!stderr(&out).contains("tasqx stop"), "{}", stderr(&out));
    assert_eq!(s.env_of("claude", "TASQX_SOCK"), sock);
    // `tasqx mcp serve` opens TASQX_DB and never the socket, so the agent is
    // told the daemon's store file too.
    let told = std::fs::canonicalize(s.env_of("claude", "TASQX_DB")).ok();
    assert_eq!(told, std::fs::canonicalize(&s.db).ok(), "TASQX_DB");
}

/// A cleanup that cannot reach the store says so, naming the commands that
/// finish the job, instead of leaving the timer running in silence.
#[test]
fn a_cleanup_that_cannot_reach_the_store_names_stop_and_release() {
    let (s, out, _) = work_through_a_lost_daemon("daemon-gone", false);
    let err = stderr(&out);
    // By UUID: by the time it is typed, #1 can be another task (D320).
    let task = s.task("1");
    let id = task["id"].as_str().expect("id");
    let holder = task["claimed_by"]
        .as_str()
        .expect("the claim is still held");
    let stop = format!("tasqx stop {id} --holder {holder}");
    let release = format!("tasqx release {id} --holder {holder}");
    assert!(err.contains(&stop), "{err}");
    assert!(err.contains(&release), "{err}");
    // And they do finish the job, as printed.
    s.ok(&["stop", id, "--holder", holder]);
    s.ok(&["release", id, "--holder", holder]);
    let task = s.task("1");
    assert_eq!(task["status"], "pending", "{task}");
    assert!(task["claimed_by"].is_null(), "{task}");
}

/// An agent that closes the task itself leaves nothing to stop or release:
/// the refusals cleanup then meets are no warning.
#[test]
fn an_agent_that_finishes_the_task_itself_leaves_cleanup_silent() {
    let s = Store::new("selfdone");
    s.seed();
    let tasqx = common::tasqx_exe();
    s.fake_agent_then(
        "claude",
        0,
        &format!("{tasqx} --no-daemon done \"$TASQX_WORK_TASK\" --force-claim >/dev/null"),
    );
    let out = s.run(&["work", "1", "--agent", "claude"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(s.task("1")["status"], "done");
    assert!(!stderr(&out).contains("warning"), "{}", stderr(&out));
}
