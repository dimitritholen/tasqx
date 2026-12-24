#![allow(dead_code)]

use tasqx_scratch as _;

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
    // In UTC whatever the shell has; a test of another zone sets its own.
    c.env("TASQX_CONFIG_DIR", cfg)
        .env("TASQX_DB", db)
        .env("TZ", "UTC0");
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

/// `source`, one Rust file, compiled to an executable: a stand-in for a
/// program a test needs a real `.exe` of. The rustc beside the cargo that runs
/// the test, else the one on `PATH`.
pub fn compiled_exe(tag: &str, source: &str) -> Vec<u8> {
    let at = scratch(tag);
    std::fs::write(at.join("stand_in.rs"), source).unwrap();
    let rustc = std::env::var_os("CARGO")
        .map(|c| Path::new(&c).with_file_name(format!("rustc{}", std::env::consts::EXE_SUFFIX)))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| "rustc".into());
    let exe = format!("stand_in{}", std::env::consts::EXE_SUFFIX);
    let out = Command::new(rustc)
        .args(["--edition", "2021", "-o", &exe, "stand_in.rs"])
        .current_dir(&at)
        .output()
        .expect("run rustc");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let built = std::fs::read(at.join(&exe)).unwrap();
    let _ = std::fs::remove_dir_all(&at);
    built
}

/// The `.cmd` shim `npm install -g` leaves for `name` on Windows, in npm's own
/// text, which runs `node` beside it or on `PATH` with every argument (`%*`).
/// One line is the stand-ins' own: it names the client in `TASQX_FAKE_CLI`, as
/// the `node` it runs cannot tell from its own name.
pub fn npm_shim(name: &str) -> String {
    format!(
        r#"@ECHO off
GOTO start
:find_dp0
SET dp0=%~dp0
EXIT /b
:start
SETLOCAL
CALL :find_dp0
SET "TASQX_FAKE_CLI={name}"

IF EXIST "%dp0%\node.exe" (
  SET "_prog=%dp0%\node.exe"
) ELSE (
  SET "_prog=node"
  SET PATHEXT=%PATHEXT:;.JS;=;%
)

"%_prog%"  %*
"#
    )
    .replace('\n', "\r\n")
}
