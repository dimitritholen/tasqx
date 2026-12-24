//! `tasqx tokens add` end to end (D167): a count that arrives after the task
//! was completed no longer needs a hand-built `tasqx api` envelope.

mod common;

use common::scratch;
use std::path::Path;

fn run(dir: &Path, args: &[&str]) -> std::process::Output {
    let out = common::bin(dir, &dir.join("store.db"))
        .args(args)
        .output()
        .expect("run tasqx");
    assert!(
        out.status.success(),
        "{args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

#[test]
fn tokens_add_total_lands_after_completion_and_show_says_unsplit() {
    let dir = scratch("total");
    run(&dir, &["init", "demo"]);
    run(&dir, &["add", "measured late"]);
    run(&dir, &["done", "1"]);
    run(&dir, &["tokens", "add", "1", "--total", "37898"]);

    let out = run(&dir, &["--json", "show", "1"]);
    let t: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    let m = &t["tokens"][0];
    assert_eq!(m["total_tokens"], 37898, "{t}");
    assert_eq!(m["source"], "self-report");
    assert_eq!(m["confidence"], "medium");

    let shown = String::from_utf8_lossy(&run(&dir, &["show", "1"]).stdout).to_string();
    assert!(shown.contains("total (unsplit) 37898"), "{shown}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tokens_add_split_counts_and_refuses_neither() {
    let dir = scratch("split");
    run(&dir, &["init", "demo"]);
    run(&dir, &["add", "split"]);
    run(
        &dir,
        &[
            "tokens",
            "add",
            "1",
            "--in",
            "10",
            "--out",
            "5",
            "--cache-read",
            "7",
            "--tool",
            "codex",
            "--model",
            "gpt",
        ],
    );
    let out = run(&dir, &["--json", "show", "1"]);
    let t: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    let m = &t["tokens"][0];
    assert_eq!(m["input_tokens"], 10, "{t}");
    assert_eq!(m["output_tokens"], 5);
    assert_eq!(m["cache_read_tokens"], 7);
    assert_eq!(m["tool"], "codex");
    assert_eq!(m["model"], "gpt");

    // Neither a total nor a split is a usage error, not a zero measurement.
    let bad = common::bin(&dir, &dir.join("store.db"))
        .args(["tokens", "add", "1"])
        .output()
        .unwrap();
    assert!(!bad.status.success());
    let _ = std::fs::remove_dir_all(&dir);
}

/// D375: one command leaves the right count, and says what it replaced; the
/// history and `undo` have the old one.
#[test]
fn tokens_add_correct_replaces_the_count_and_undo_brings_it_back() {
    let dir = scratch("correct");
    let text = |args: &[&str]| String::from_utf8_lossy(&run(&dir, args).stdout).to_string();
    run(&dir, &["init", "demo"]);
    run(&dir, &["add", "counted wrong"]);
    run(&dir, &["tokens", "add", "1", "--in", "4200"]);

    let said = text(&["tokens", "add", "1", "--in", "100", "--correct"]);
    assert!(
        said.contains("in 100 ") && said.contains("in 4200 "),
        "{said}"
    );
    let shown = text(&["show", "1"]);
    assert!(
        shown.contains("in 100 ") && !shown.contains("4200"),
        "{shown}"
    );
    let log = text(&["history", "1"]);
    let row = log.lines().find(|l| l.contains("token.correct"));
    let row = row.unwrap_or_else(|| panic!("no row: {log}"));
    assert!(row.contains("4200") && row.contains("100"), "{row}");

    let undone = text(&["undo"]);
    assert!(undone.contains("in 4200 "), "{undone}");
    assert!(text(&["show", "1"]).contains("in 4200 "));
    let _ = std::fs::remove_dir_all(&dir);
}

/// `--holder` is how a shell corrects what an agent reported under its name.
#[test]
fn tokens_add_correct_needs_the_holder_that_reported() {
    let dir = scratch("correct-holder");
    run(&dir, &["init", "demo"]);
    run(&dir, &["add", "counted wrong"]);
    let wrong = ["tokens", "add", "1", "--in", "4200", "--holder", "agent-7"];
    run(&dir, &wrong);
    let fix = ["tokens", "add", "1", "--in", "100", "--correct"];
    let out = common::bin(&dir, &dir.join("store.db"))
        .args(fix)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(5));
    let said = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(said.contains("agent-7"), "{said}");
    run(&dir, &[&fix[..], &["--holder", "agent-7"]].concat());
    let log = String::from_utf8_lossy(&run(&dir, &["history", "1"]).stdout).to_string();
    assert!(log.contains("by agent-7"), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A removed count is a row of the history with its own figures.
#[test]
fn history_shows_what_a_removed_count_held() {
    let dir = scratch("removed");
    run(&dir, &["init", "demo"]);
    run(&dir, &["add", "counted wrong"]);
    let said = run(&dir, &["--json", "tokens", "add", "1", "--in", "4200"]).stdout;
    let said: serde_json::Value = serde_json::from_slice(&said).expect("json");
    let params = serde_json::json!({ "measurement_id": said["measurement"]["id"] });
    let request = dir.join("request.json");
    let body = serde_json::json!({ "tasqx": "1", "method": "token.remove", "params": params });
    std::fs::write(&request, body.to_string()).unwrap();
    let out = common::bin(&dir, &dir.join("store.db"))
        .arg("api")
        .stdin(std::fs::File::open(&request).unwrap())
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let log = String::from_utf8_lossy(&run(&dir, &["history", "1"]).stdout).to_string();
    let row = log.lines().find(|l| l.contains("token.remove"));
    assert!(row.is_some_and(|r| r.contains("in 4200 ")), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}
