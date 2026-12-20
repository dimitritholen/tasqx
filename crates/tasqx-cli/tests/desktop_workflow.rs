//! Guards for `.github/workflows/desktop.yml` now that its three
//! `desktop (<os>)` jobs are required checks on `main` (DESIGN.md D280).
//!
//! A required check waits on a check run by name, and two ways of skipping the
//! desktop build create no check run under that name. A workflow-level
//! `paths:` filter on `pull_request` stops the workflow from starting, so
//! nothing posts. A job-level `if:` on a matrix job is decided before the
//! matrix expands, so GitHub posts one skipped check under the literal
//! `desktop (${{ matrix.os }})` and none of the three names. Either way a pull
//! request waits forever. So the workflow starts on every pull request, a
//! `changes` job decides whether a desktop path changed, and the build job
//! skips its *steps*, never itself.
//!
//! Parsing is line-based like the other workflow guards (`readme.rs`): no YAML
//! model, and every scan pins a floor so an empty one cannot pass.

use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn workflow() -> String {
    fs::read_to_string(root().join(".github/workflows/desktop.yml"))
        .expect(".github/workflows/desktop.yml is readable")
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The lines of the block opened by the line equal to `header` (compared with
/// its leading whitespace), up to the next line at that indent or less.
/// Blank lines and comments stay in.
fn block<'a>(text: &'a str, header: &str) -> Vec<&'a str> {
    let mut lines = text.lines();
    lines
        .by_ref()
        .find(|l| *l == header)
        .unwrap_or_else(|| panic!("desktop.yml has no line {header:?}; fix this guard"));
    let depth = indent(header);
    lines
        .take_while(|l| l.trim().is_empty() || l.trim().starts_with('#') || indent(l) > depth)
        .collect()
}

/// The `- '...'` items under the `paths:` line of a block.
fn listed_paths(lines: &[&str]) -> Vec<String> {
    lines
        .iter()
        .skip_while(|l| l.trim() != "paths:")
        .skip(1)
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map_while(|l| l.strip_prefix("- "))
        .map(|p| p.trim_matches('\'').to_string())
        .collect()
}

#[test]
fn the_pull_request_trigger_has_no_path_filter() {
    let text = workflow();
    let trigger = block(&text, "  pull_request:");
    let filtered: Vec<&&str> = trigger
        .iter()
        .filter(|l| {
            let l = l.trim();
            l.starts_with("paths:") || l.starts_with("paths-ignore:")
        })
        .collect();
    assert!(
        filtered.is_empty(),
        "desktop.yml filters `pull_request` by path ({filtered:?}). Its jobs are \
         required checks (D280): a pull request the filter skips never gets them \
         and waits forever. Decide in the `changes` job instead."
    );
}

#[test]
fn the_changes_job_matches_the_push_path_filter() {
    let text = workflow();
    let push = listed_paths(&block(&text, "  push:"));
    assert!(
        push.len() >= 5,
        "parsed {push:?} out of `on.push.paths` — the format changed and this \
         guard is checking almost nothing"
    );

    let header = text
        .lines()
        .find(|l| l.trim() == "DESKTOP_PATHS: |")
        .expect("the changes job lists its paths in a `DESKTOP_PATHS: |` block");
    let changes: Vec<String> = block(&text, header)
        .iter()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_string)
        .collect();

    assert_eq!(
        changes, push,
        "the `changes` job decides a pull request with a different path list \
         from the one a push to main runs on"
    );
}

#[test]
fn the_build_job_skips_its_steps_and_never_itself() {
    let text = workflow();
    let job = block(&text, "  build:");

    assert!(
        job.iter()
            .any(|l| l.trim() == "name: desktop (${{ matrix.os }})"),
        "the build job's name is what the required checks match; it must stay \
         `desktop (${{{{ matrix.os }}}})`"
    );
    assert!(
        job.iter().any(|l| l.trim() == "needs: changes"),
        "the build job no longer waits on the `changes` job"
    );

    // Job-level keys sit at four spaces. Its `if:` may only keep the job
    // running when `changes` fails; anything reading the decision would skip
    // the matrix before it expands.
    for line in job.iter().filter(|l| indent(l) == 4) {
        if let Some(cond) = line.trim().strip_prefix("if:") {
            assert!(
                !cond.contains("needs.changes"),
                "the build job is skipped at the job level ({cond:?}); a skipped \
                 matrix posts `desktop (${{{{ matrix.os }}}})` and none of the \
                 three required names"
            );
        }
    }

    // Every step is gated, so a docs-only pull request runs none of them.
    let mut steps: Vec<Vec<&str>> = Vec::new();
    for line in job.iter().skip_while(|l| l.trim() != "steps:").skip(1) {
        if indent(line) == 6 && line.trim_start().starts_with("- ") {
            steps.push(vec![line]);
        } else if let Some(step) = steps.last_mut() {
            step.push(line);
        }
    }
    assert!(
        steps.len() >= 15,
        "parsed {} steps out of the build job — the format changed and this \
         guard is checking almost nothing",
        steps.len()
    );
    for step in &steps {
        let gated = step.iter().any(|l| {
            let l = l.trim().trim_start_matches("- ");
            l.starts_with("if:") && l.contains("env.DESKTOP == 'true'")
        });
        assert!(
            gated,
            "this build step runs even when no desktop path changed, so a \
             docs-only pull request pays for it: {:?}",
            step[0].trim()
        );
    }
}
