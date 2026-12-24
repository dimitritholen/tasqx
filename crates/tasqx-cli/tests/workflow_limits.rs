//! Guards for how long a workflow in `.github/workflows` can stand still
//! (task #278). GitHub stops a job after six hours unless the job says less,
//! and a package mirror that hands out a few kilobytes a second held one for
//! most of an hour.
//!
//! Parsing is line-based like the other workflow guards
//! (`desktop_workflow.rs`): no YAML model, and every scan pins a floor.

use tasqx_scratch as _;

use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every workflow as (file name, its lines without comments).
fn workflows() -> Vec<(String, Vec<String>)> {
    let dir = root().join(".github/workflows");
    let found: Vec<(String, Vec<String>)> = fs::read_dir(&dir)
        .expect(".github/workflows is readable")
        .map(|entry| entry.expect("a workflow entry").path())
        .map(|path| {
            let text = fs::read_to_string(&path).expect("a workflow is readable");
            let lines = text
                .lines()
                .filter(|l| !l.trim().starts_with('#'))
                .map(str::to_string)
                .collect();
            let name = path.file_name().expect("a file name").to_string_lossy();
            (name.into_owned(), lines)
        })
        .collect();
    assert!(found.len() >= 4, "found {} workflows", found.len());
    found
}

/// The blocks under `lines` that `opens` starts, each up to the next one.
fn blocks(lines: &[String], opens: impl Fn(&str) -> bool) -> Vec<&[String]> {
    let mut starts: Vec<usize> = (0..lines.len()).filter(|i| opens(&lines[*i])).collect();
    starts.push(lines.len());
    starts.windows(2).map(|w| &lines[w[0]..w[1]]).collect()
}

fn jobs(lines: &[String]) -> Vec<&[String]> {
    let from = lines.iter().position(|l| l == "jobs:").expect("jobs:");
    blocks(&lines[from + 1..], |l| {
        l.starts_with("  ") && !l.starts_with("   ") && l.ends_with(':')
    })
}

fn steps(job: &[String]) -> Vec<&[String]> {
    blocks(job, |l| l.starts_with("      - "))
}

/// The `timeout-minutes` at exactly this indent.
fn limit(block: &[String], indent: usize) -> Option<u32> {
    let key = format!("{}timeout-minutes: ", " ".repeat(indent));
    let value = block.iter().find_map(|l| l.strip_prefix(&key))?;
    Some(value.trim().parse().expect("timeout-minutes is a number"))
}

#[test]
fn every_job_has_a_time_limit() {
    let mut seen = 0;
    let mut without = Vec::new();
    for (file, lines) in workflows() {
        for job in jobs(&lines) {
            seen += 1;
            if limit(job, 4).is_none() {
                without.push(format!("{file}: {}", job[0].trim()));
            }
        }
    }
    assert!(seen >= 20, "found {seen} jobs; fix this guard");
    assert!(
        without.is_empty(),
        "without `timeout-minutes` GitHub lets a job hang for six hours: {without:#?}"
    );
}

/// Whether a step installs packages. `--with-deps` is apt too, started by
/// Playwright. The shellcheck step only does it on an image that lost it.
fn installs_packages(step: &str) -> bool {
    step.contains("run: ")
        && !step.contains("shellcheck")
        && (step.contains("apt-install.sh") || step.contains("--with-deps"))
}

/// How many steps of a job install packages, each held to a limit that ends
/// before the job's own, so the log names the step.
fn package_steps(file: &str, job: &[String]) -> usize {
    let mut seen = 0;
    for step in steps(job) {
        let text = step.join("\n");
        assert!(
            !text.contains("apt-get"),
            "{file} calls apt-get itself; use scripts/apt-install.sh:\n{text}"
        );
        if installs_packages(&text) {
            seen += 1;
            let own = limit(step, 8).unwrap_or_else(|| panic!("{file}: no limit:\n{text}"));
            let whole = limit(job, 4).expect("the job has a limit");
            assert!(own < whole, "{file}: the job stops first:\n{text}");
        }
    }
    seen
}

/// `scripts/apt-install.sh` is what stops a slow mirror, tries it again and
/// says what hung. A bare `apt-get` does none of the three.
#[test]
fn packages_are_installed_by_the_script_in_a_step_with_a_limit() {
    let mut seen = 0;
    for (file, lines) in workflows() {
        for job in jobs(&lines) {
            seen += package_steps(&file, job);
        }
    }
    assert!(seen >= 5, "found {seen} steps that install packages");
}

/// The script itself, with stand-ins for `sudo`, `timeout` and `apt-get`.
#[cfg(unix)]
#[path = "workflow_limits/apt_install.rs"]
mod apt_install;
