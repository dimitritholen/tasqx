//! Guards for the weekly coverage job in `ci.yml` (task #302). One `.profraw`
//! of a process that was killed while it wrote cost the whole report. Now
//! `scripts/coverage-profiles.sh` leaves such a file out and says so.

use tasqx_scratch as _;

use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The `coverage` job, from its name to the next job's.
fn coverage_job() -> String {
    let yml = fs::read_to_string(root().join(".github/workflows/ci.yml")).expect("ci.yml");
    let yml = yml.replace("\r\n", "\n");
    let (_, rest) = yml.split_once("\n  coverage:\n").expect("a coverage job");
    let (job, _) = rest.split_once("\n  supply-chain:\n").expect("a next job");
    job.to_string()
}

/// The tests run by themselves, so their failure is the job's and cannot be
/// taken for one of a report.
#[test]
fn the_tests_run_before_and_apart_from_the_reports() {
    let job = coverage_job();
    let tests = job
        .find("run: cargo llvm-cov --no-report --workspace --all-targets --branch\n")
        .expect("the tests run without a report");
    let reports = job.find("cargo llvm-cov report").expect("reports");
    assert!(tests < reports);
    assert!(!job.contains("continue-on-error"));
}

/// The profiles are sorted out before the first report, in the same step: when
/// the script fails, nothing is rendered. `shell: bash` is what sets pipefail.
#[test]
fn unreadable_profiles_are_left_out_before_anything_is_rendered() {
    let job = coverage_job();
    let (_, step) = job.split_once("- name: Render reports\n").expect("a step");
    let (step, _) = step.split_once("\n      - ").expect("a next step");
    assert!(step.contains("shell: bash\n"), "{step}");
    let (_, script) = step.split_once("run: |\n").expect("a script");
    let first = script.lines().next().map(str::trim);
    assert_eq!(
        first,
        Some("scripts/coverage-profiles.sh target/llvm-cov-target")
    );
}

/// The sorting out itself. It runs on the Linux runner alone, and `bash` on
/// Windows may be another system's.
#[cfg(target_os = "linux")]
#[test]
fn the_script_tells_its_cases_apart() {
    let out = std::process::Command::new("bash")
        .arg(root().join("scripts/coverage-profiles.test.sh"))
        .output()
        .expect("bash runs");
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
