//! A scratch world with a daemon in it, for the tests about which store a
//! command reads. Each has its own socket, so no real daemon is touched.

#![allow(dead_code)]

use crate::common;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// A per-test scratch world: a db for the daemon, a second db for `$TASQX_DB`
/// (different on purpose — proving an answer came over the socket requires the
/// env var to name a file the daemon has never seen), a unique socket and a
/// fresh config dir.
pub struct World {
    pub daemon_db: PathBuf,
    pub env_db: PathBuf,
    pub sock: String,
    pub config_dir: PathBuf,
}

pub fn world(tag: &str) -> World {
    let dir = common::scratch(&format!("dvis-{tag}"));
    let daemon_db = dir.join("daemon.db");
    let env_db = dir.join("env.db");
    let sock = if cfg!(windows) {
        format!("tasqx-dvis-{tag}-{}", std::process::id())
    } else {
        dir.join("d.sock").to_string_lossy().into_owned()
    };
    let config_dir = dir.join("config");
    std::fs::create_dir_all(&config_dir).expect("create config dir");
    World {
        daemon_db,
        env_db,
        sock,
        config_dir,
    }
}

/// Serve the daemon db on the world's socket from a background thread; the
/// same in-thread pattern `tokens_recompute.rs` uses, with the same generous
/// readiness budget (an instrumented coverage build is slow, not broken).
pub fn start_daemon(w: &World) -> Arc<AtomicBool> {
    let shutdown = Arc::new(AtomicBool::new(false));
    let sd = shutdown.clone();
    let db = w.daemon_db.to_string_lossy().into_owned();
    let sk = w.sock.clone();
    thread::spawn(move || {
        let engine = tasqx_core::Engine::open(&db).expect("open daemon store");
        tasqx_core::daemon::serve(engine, &sk, sd).expect("serve");
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if let Some(c) = tasqx_core::daemon::try_connect(&w.sock) {
            drop(c);
            return shutdown;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("daemon never became connectable at {}", w.sock);
}

/// The daemon's own store, read through it with no `$TASQX_DB` in the way.
pub fn via_daemon(w: &World) -> Command {
    let mut c = Command::new(common::tasqx_exe());
    c.env("TASQX_CONFIG_DIR", &w.config_dir)
        .env("TASQX_SOCK", &w.sock)
        .env_remove("TASQX_DB");
    c
}
