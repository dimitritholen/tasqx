//! `tasqx mcp selftest` (DESIGN.md D331): a smoke test of this server against
//! what is known of each AI client.
//!
//! For each client it starts `tasqx mcp serve --scope write` from this same
//! binary ([`served`]), works one task over stdio ([`exchange`]), and reads the
//! listing by that client's rules ([`clients`], [`rules`]). It is not a JSON
//! Schema validator: the values of keywords are not checked.
//!
//! No AI client is started and no network is used. This command reads no
//! config either, so it answers the same way on every machine.

mod clients;
mod exchange;
mod report;
mod rules;
mod screen;
mod served;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{json, Value};
use tasqx_core::ApiError;

use crate::theme::{self, Caps, Ctx};
pub(crate) use clients::IDS;
use clients::{Client, CLIENTS};
use served::{server_command, Scratch, Served};

/// How long one client's whole run may take.
const DEADLINE: Duration = Duration::from_secs(30);

/// Set by Ctrl+C. Each server's watchdog sees it and ends the server, so the
/// run unwinds and every temporary directory is removed on the way out.
static INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// Leaves with 1 when any client fails; `unknown` is not a failure, it is the
/// honest answer where no source says.
pub(crate) fn run(theme_flag: Option<&str>, only: &[String]) -> crate::CmdOutcome {
    let exe = std::env::current_exe()
        .map_err(|e| ApiError::internal(format!("cannot find the running tasqx: {e}")))?;
    if let Err(e) = ctrlc::set_handler(|| INTERRUPTED.store(true, Ordering::SeqCst)) {
        eprintln!("warning: Ctrl+C will leave a temporary directory behind: {e}");
    }
    let reports = check_all(&exe, only);
    if INTERRUPTED.load(Ordering::SeqCst) {
        eprintln!("interrupted");
        std::process::exit(130);
    }
    let any = |result: &str| reports.iter().any(|r| r["result"] == result);
    let result = if any("fail") {
        crate::exit_after_output(1);
        "fail"
    } else if any("unknown") {
        "unknown"
    } else {
        "pass"
    };
    let human = screen::render(&ctx(theme_flag), &reports);
    Ok((json!({ "result": result, "clients": reports }), human))
}

/// The theme from the flag and the environment, never from the config.
fn ctx(theme_flag: Option<&str>) -> Ctx {
    let env = std::env::var("TASQX_THEME").ok();
    let name = theme::resolve_name(theme_flag, env.as_deref(), None);
    let loaded = theme::load_reporting(&name, None);
    for msg in loaded.file.messages() {
        eprintln!("warning: {msg}");
    }
    Ctx::new(loaded.theme, Caps::detect()).with_cols(theme::detect_cols())
}

/// Side by side: each client has a server, a store and a directory of its own.
fn check_all(exe: &Path, only: &[String]) -> Vec<Value> {
    let picked = CLIENTS
        .into_iter()
        .filter(|c| only.is_empty() || only.iter().any(|o| o == c.id));
    std::thread::scope(|s| {
        let runs: Vec<_> = picked
            .map(|client| s.spawn(move || check_served(client, exe)))
            .collect();
        runs.into_iter()
            .map(|r| r.join().expect("a client's run does not panic"))
            .collect()
    })
}

fn check_served(client: &Client, exe: &Path) -> Value {
    let dir = match Scratch::new(&std::env::temp_dir()) {
        Ok(dir) => dir,
        Err(e) => return report::never_connected(client, &e),
    };
    let command = server_command(exe, dir.path());
    // The server is dropped, and so ended, before `dir` is removed.
    match Served::start(command, dir.path(), DEADLINE, &INTERRUPTED) {
        Ok(mut wire) => exchange::check(client, &mut wire, exchange::file_uri(dir.path())),
        Err(e) => report::never_connected(client, &e),
    }
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

#[cfg(test)]
mod tests;
