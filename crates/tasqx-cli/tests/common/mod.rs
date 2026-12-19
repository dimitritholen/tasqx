#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

pub fn strip_sgr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for c in chars.by_ref() {
                if c == 'm' {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[allow(clippy::option_env_unwrap)]
pub fn tasqx_exe() -> &'static str {
    option_env!("CARGO_BIN_EXE_tasqx").expect("CARGO_BIN_EXE_tasqx is set for integration tests")
}

pub fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tasqx-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

pub fn scratch_store(tag: &str) -> (PathBuf, PathBuf) {
    let dir = scratch(tag);
    let db = dir.join("tasks.db");
    (dir, db)
}

pub fn raw_bin(cfg: &Path, db: &Path) -> Command {
    let mut c = Command::new(tasqx_exe());
    c.env("TASQX_CONFIG_DIR", cfg).env("TASQX_DB", db);
    c
}

pub fn bin(cfg: &Path, db: &Path) -> Command {
    let mut c = raw_bin(cfg, db);
    c.env("TASQX_SOCK", cfg.join("no-daemon.sock"))
        .arg("--no-daemon");
    c
}

pub fn bin_isolated() -> Command {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tasqx-bin-{}-{n}", std::process::id()));
    bin(&dir, &dir.join("tasks.db"))
}

#[cfg(unix)]
pub struct StubDaemon {
    pub addr: PathBuf,
}

#[cfg(unix)]
impl StubDaemon {
    pub fn start(tag: &str) -> Self {
        let addr = std::env::temp_dir().join(format!("tasqx-{tag}-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&addr);
        let listener =
            std::os::unix::net::UnixListener::bind(&addr).expect("bind the stub daemon socket");
        std::thread::spawn(move || while listener.accept().is_ok() {});
        Self { addr }
    }
}

#[cfg(unix)]
impl Drop for StubDaemon {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.addr);
    }
}
