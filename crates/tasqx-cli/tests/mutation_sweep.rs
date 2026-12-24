//! Guards for the weekly mutation sweep in `ci.yml` (task #282). One job never
//! finished inside its limit, and a run that stayed green hid that for months.
//! So the sweep runs in shards, and `scripts/mutants-summary.py` adds them up
//! or says there is no result.

use tasqx_scratch as _;

use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The lines of one job in `ci.yml`, comments left out.
fn job(name: &str) -> Vec<String> {
    let text = fs::read_to_string(root().join(".github/workflows/ci.yml")).unwrap();
    let opener = format!("  {name}:");
    let lines: Vec<String> = text
        .lines()
        .skip_while(|l| *l != opener)
        .skip(1)
        .take_while(|l| l.is_empty() || l.starts_with("   ") || l.starts_with("  #"))
        .filter(|l| !l.trim().starts_with('#'))
        .map(str::to_string)
        .collect();
    assert!(!lines.is_empty(), "ci.yml has no job `{name}`");
    lines
}

/// The value of the one line in `job` that sets `key`.
fn value(job: &[String], key: &str) -> String {
    let key = format!("{key}: ");
    let hits: Vec<&str> = job
        .iter()
        .filter_map(|l| l.trim().strip_prefix(key.as_str()))
        .collect();
    assert_eq!(hits.len(), 1, "`{key}` in {job:#?}");
    hits[0].to_string()
}

/// A shard left out of the matrix is a part of the code nobody sweeps, and a
/// count that does not match it makes the summary wait for the wrong number.
#[test]
fn every_shard_of_the_sweep_runs_and_is_waited_for() {
    let sweep = job("mutants");
    let list = value(&sweep, "shard");
    let shards: Vec<usize> = list
        .trim_matches(['[', ']'])
        .split(',')
        .map(|n| n.trim().parse().expect("a shard number"))
        .collect();
    assert_eq!(shards, (0..shards.len()).collect::<Vec<_>>());
    assert!(
        sweep
            .join("\n")
            .contains("--shard ${{ matrix.shard }}/${{ strategy.job-total }}"),
        "the shards divide by the size of the matrix itself"
    );
    assert_eq!(value(&sweep, "fail-fast"), "false");
    assert_eq!(
        value(&job("mutants-summary"), "SHARDS"),
        shards.len().to_string()
    );
}

/// The summary has to run when a shard was cut off: that is what it reports.
#[test]
fn the_summary_runs_after_a_shard_that_failed() {
    let summary = job("mutants-summary");
    assert_eq!(value(&summary, "needs"), "mutants");
    let when = value(&summary, "if");
    for part in ["always()", "'schedule'", "'workflow_dispatch'"] {
        assert!(when.contains(part), "{part} is not in `if: {when}`");
    }
}

/// The adding up itself, on reports of the shape cargo-mutants writes.
#[cfg(unix)]
#[path = "mutation_sweep/summary.rs"]
mod summary;
