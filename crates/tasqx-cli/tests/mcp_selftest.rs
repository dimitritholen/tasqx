//! `tasqx mcp selftest` (D331) run as the real binary: it starts a real
//! `tasqx mcp serve`, and it must leave the user's store, config and temp
//! directory exactly as it found them.

mod common;

use common::scratch;
use serde_json::Value;
use std::path::Path;
use std::process::Output;

/// Run selftest with `dir/tmp` as the temp directory, a store path that must
/// stay unused, and a config that breaks the loop if anything reads it: under
/// `add_status = "triage"` the added task is never `next`.
fn selftest(dir: &Path, args: &[&str]) -> Output {
    let tmp = dir.join("tmp");
    let cfg = dir.join("cfg");
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::create_dir_all(&cfg).unwrap();
    std::fs::write(
        cfg.join("config.toml"),
        "[mcp]\nadd_status = \"triage\"\n[no_such_table]\nx = 1\n",
    )
    .unwrap();
    common::raw_bin(&cfg, &dir.join("store").join("tasks.db"))
        .env("TASQX_SOCK", dir.join("no-daemon.sock"))
        .env("TMPDIR", &tmp)
        .env("TEMP", &tmp)
        .env("TMP", &tmp)
        .env("COLUMNS", "80")
        .args(["--no-daemon", "mcp", "selftest"])
        .args(args)
        .output()
        .expect("run tasqx mcp selftest")
}

fn entries(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

fn finished_the_loop_and_was_sized(c: &Value) {
    assert_eq!(c["schema"]["rejected"], serde_json::json!([]), "{c:#}");
    assert_eq!(c["loop"]["result"], "pass", "{c:#}");
    let steps: Vec<&str> = c["loop"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["step"].as_str().unwrap())
        .collect();
    assert_eq!(
        steps,
        [
            "add",
            "next",
            "brief",
            "start",
            "annotate",
            "complete",
            "read back"
        ]
    );
    let bytes = c["roster"]["bytes"].as_u64().unwrap();
    assert!(bytes > 10_000, "{c:#}");
    assert_eq!(c["roster"]["tokens_estimated"], bytes.div_ceil(4));
    assert!(!c["sources"].as_array().unwrap().is_empty());
}

#[test]
fn every_client_is_reported_and_nothing_of_the_users_is_touched() {
    let dir = scratch("selftest-all");
    let out = selftest(&dir, &["--json"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let doc: Value = serde_json::from_slice(&out.stdout).expect("one JSON document");
    let clients = doc["clients"].as_array().unwrap();
    let of =
        |key: &str| -> Vec<&str> { clients.iter().map(|c| c[key].as_str().unwrap()).collect() };
    assert_eq!(of("id"), ["claude", "codex", "gemini", "cursor"]);
    // No source decides `minimum` for Gemini, and Cursor was never tested.
    assert_eq!(
        of("result"),
        ["pass", "pass", "unknown", "unknown"],
        "{doc:#}"
    );
    clients.iter().for_each(finished_the_loop_and_was_sized);

    assert_eq!(entries(&dir.join("tmp")), Vec::<String>::new());
    assert!(!dir.join("store").exists(), "the user's store was opened");
    assert_eq!(entries(&dir.join("cfg")), ["config.toml"]);
    assert!(err.is_empty(), "the user's config was read: {err}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn client_narrows_the_run_and_repeats() {
    let dir = scratch("selftest-one");
    let out = selftest(&dir, &["--json", "--client", "gemini", "--client", "codex"]);
    assert!(out.status.success());
    let doc: Value = serde_json::from_slice(&out.stdout).unwrap();
    let ids: Vec<&str> = doc["clients"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["codex", "gemini"]);

    let bad = selftest(&dir, &["--client", "zed"]);
    assert_eq!(bad.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The server starts in its own directory, so a path that is relative to this
/// one must not reach it as it is.
#[test]
fn a_relative_temp_directory_works_and_is_left_empty() {
    let dir = scratch("selftest-rel");
    std::fs::create_dir_all(dir.join("tmp")).unwrap();
    let mut c = common::raw_bin(&dir, &dir.join("store").join("tasks.db"));
    for name in ["TMPDIR", "TEMP", "TMP"] {
        c.env(name, "tmp");
    }
    let out = c
        .current_dir(&dir)
        .args(["--no-daemon", "mcp", "selftest", "--client", "codex"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert_eq!(entries(&dir.join("tmp")), Vec::<String>::new());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Ctrl+C at any moment ends the servers and removes their stores.
#[cfg(unix)]
#[test]
fn an_interrupt_leaves_no_store_behind() {
    let dir = scratch("selftest-int");
    let tmp = dir.join("tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let mut child = common::raw_bin(&dir, &dir.join("store").join("tasks.db"))
        .env("TMPDIR", &tmp)
        .args(["--no-daemon", "mcp", "selftest"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    while entries(&tmp).is_empty() && child.try_wait().unwrap().is_none() {
        std::thread::yield_now();
    }
    let sent = std::process::Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());
    assert_eq!(child.wait().unwrap().code(), Some(130));
    assert_eq!(entries(&tmp), Vec::<String>::new());
    let _ = std::fs::remove_dir_all(&dir);
}
