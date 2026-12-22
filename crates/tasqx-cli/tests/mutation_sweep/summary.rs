//! `scripts/mutants-summary.py`, on two shards of three mutants each.

use super::root;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::Command;

/// A shard that ran to its end: two caught and one missed.
fn finished(minutes: u32) -> Value {
    json!({
        "outcomes": [{"scenario": "Baseline", "summary": "Success"}],
        "total_mutants": 3, "missed": 1, "caught": 2, "timeout": 0, "unviable": 0,
        "start_time": "2026-12-21T11:00:00.942650603Z",
        "end_time": format!("2026-12-21T11:{minutes}:00.1Z"),
    })
}

fn write_shard(dir: &Path, shard: usize, outcomes: &Value) {
    let dir = dir.join(format!("mutants-report-{shard}"));
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("mutants.json"), "[{}, {}, {}]").unwrap();
    fs::write(dir.join("outcomes.json"), outcomes.to_string()).unwrap();
    fs::write(dir.join("missed.txt"), format!("src/a{shard}.rs: gap\n")).unwrap();
    fs::write(dir.join("timeout.txt"), "").unwrap();
}

/// Whether the script called it a result, and what it printed.
fn summary(shards: &[Value]) -> (bool, String) {
    let dir = tempfile::tempdir().unwrap();
    for (shard, outcomes) in shards.iter().enumerate() {
        write_shard(dir.path(), shard, outcomes);
    }
    let out = Command::new("python3")
        .arg(root().join("scripts/mutants-summary.py"))
        .arg(dir.path())
        .arg("2")
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    let errors = String::from_utf8_lossy(&out.stderr);
    assert!(errors.is_empty(), "{errors}");
    (out.status.success(), text)
}

/// No line that reads as the outcome of a sweep, and the shard by name.
fn assert_no_result((ok, text): (bool, String), shard: &str) {
    assert!(!ok, "{text}");
    assert!(text.contains("NOT A RESULT: 1 of 2 shards"), "{text}");
    assert!(text.contains(shard), "{text}");
    assert!(!text.contains("mutants tested"), "{text}");
}

#[test]
fn finished_shards_add_up_to_one_line() {
    let (ok, text) = summary(&[finished(20), finished(31)]);
    assert!(ok, "{text}");
    assert_eq!(
        text.lines().last(),
        Some(
            "6 mutants tested in 31m on 2 shards: \
             2 missed, 4 caught, 0 unviable, 0 timeouts"
        )
    );
    assert!(text.contains("MISSED src/a0.rs: gap\nMISSED src/a1.rs: gap\n"));
}

#[test]
fn a_shard_that_was_cut_off_is_not_a_result() {
    let mut cut = finished(20);
    cut["end_time"] = Value::Null;
    cut["total_mutants"] = json!(2);
    assert_no_result(
        summary(&[finished(20), cut]),
        "shard 1 stopped after 2 of 3 mutants",
    );
}

#[test]
fn a_shard_without_a_report_is_not_a_result() {
    assert_no_result(summary(&[finished(20)]), "shard 1 left no report");
}

/// A suite that fails before any mutant ends the shard early and in order.
#[test]
fn a_shard_whose_unmutated_tests_failed_is_not_a_result() {
    let mut red = finished(20);
    red["outcomes"][0]["summary"] = json!("Failure");
    red["total_mutants"] = json!(0);
    assert_no_result(
        summary(&[finished(20), red]),
        "shard 1 failed its tests without a mutant",
    );
}
