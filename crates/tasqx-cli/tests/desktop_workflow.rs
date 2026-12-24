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
//! Parsing is line-based like the other workflow guards (`readme/release_targets.rs`): no YAML
//! model, and every scan pins a floor so an empty one cannot pass.

use tasqx_scratch as _;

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

/// The `changes` job may answer `false` only for a listing it knows is this
/// event's revision and complete. The API answers for the pull request as it
/// is now, so a rerun, or a push during the run, would otherwise be decided on
/// a different revision's files.
#[test]
fn the_changes_job_skips_only_on_a_complete_listing_of_this_revision() {
    let text = workflow();
    let job = block(&text, "  changes:");
    let script: Vec<&str> = job.iter().map(|l| l.trim()).collect();

    for guard in [
        r#"[ "$before" = "$event" ] || build "the pull request is at $before, not $event""#,
        r#"[ "$after" = "$event" ] || build "the pull request moved to $after while listing""#,
        r#"[ "$listed" = "$CHANGED_FILES" ] \"#,
        r#"[[ "$CHANGED_FILES" =~ ^[0-9]+$ ]] || build "the event carries no file count""#,
    ] {
        assert!(
            script.contains(&guard),
            "the `changes` job lost the guard `{guard}`; without it a pull request \
             can be skipped on a listing that is not this event's revision"
        );
    }
    for env in [
        "HEAD_SHA: ${{ github.event.pull_request.head.sha }}",
        "BASE_SHA: ${{ github.event.pull_request.base.sha }}",
        "CHANGED_FILES: ${{ github.event.pull_request.changed_files }}",
    ] {
        assert!(
            script.contains(&env),
            "the `changes` job no longer reads `{env}` from the event"
        );
    }

    // One place answers false, and it is the script's last line.
    let skips: Vec<usize> = script
        .iter()
        .enumerate()
        .filter(|(_, l)| l.contains("desktop=false"))
        .map(|(i, _)| i)
        .collect();
    let last = script.iter().rposition(|l| !l.is_empty()).unwrap_or(0);
    assert_eq!(
        skips,
        [last],
        "`desktop=false` must be written once, as the `changes` script's last \
         line, after every check that can answer true"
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

    // The required checks are these three names, and no others.
    let oses: Vec<&str> = job
        .iter()
        .map(|l| l.trim())
        .filter_map(|l| l.strip_prefix("os: ["))
        .collect();
    assert_eq!(
        oses,
        ["ubuntu-latest, windows-latest, macos-latest]"],
        "the build matrix must be exactly ubuntu-latest, windows-latest and \
         macos-latest: each leg is a required check on main, and a dropped leg \
         leaves its check waiting forever"
    );

    // Job-level keys sit at four spaces. The one `if:` keeps the job running
    // when `changes` fails, so a failed decision builds rather than skipping;
    // anything stricter is decided before the matrix expands and posts none of
    // the three required names.
    let conditions: Vec<&str> = job
        .iter()
        .filter(|l| indent(l) == 4)
        .filter_map(|l| l.trim().strip_prefix("if:"))
        .map(str::trim)
        .collect();
    assert_eq!(
        conditions,
        ["${{ !cancelled() }}"],
        "the build job's own condition must be `!cancelled()`: without it a \
         failed `changes` job skips the matrix, which posts \
         `desktop (${{{{ matrix.os }}}})` and none of the three required names"
    );

    // Only an explicit `false` from `changes` skips; an empty answer (a failed
    // or missing `changes`) builds.
    assert!(
        job.iter()
            .any(|l| l.trim() == "DESKTOP: ${{ needs.changes.outputs.desktop != 'false' }}"),
        "the build job's DESKTOP gate must read `!= 'false'`, so that a failed \
         `changes` job, whose output is empty, builds in full"
    );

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

/// Task 38: the host crate's tests drive the Rust transport (the named pipe
/// on Windows) against a real daemon, so every leg runs them, after the
/// tasqx-cli build they spawn and from the host crate's own workspace.
#[test]
fn the_build_job_runs_the_host_crate_tests_after_the_cli_build() {
    let text = workflow();
    let job = block(&text, "  build:");
    let at = |needle: &str| {
        job.iter()
            .position(|l| l.trim() == needle)
            .unwrap_or_else(|| panic!("the build job has no `{needle}` line"))
    };
    let cli = at("run: cargo build -p tasqx-cli -p tasqx-remote-dir");
    let test = at("run: cargo test --no-fail-fast");
    assert!(
        cli < test,
        "the host tests spawn the tasqx-cli debug build, so it comes first"
    );
    let step = &job[..test];
    let start = step
        .iter()
        .rposition(|l| l.trim_start().starts_with("- "))
        .expect("the test line sits in a step");
    let step = &job[start..=test];
    assert!(
        step.iter()
            .any(|l| l.trim() == "working-directory: apps/tasqx-desktop/src-tauri"),
        "the host tests run from src-tauri, its own Cargo workspace: {step:?}"
    );
    assert!(
        step.iter().any(|l| l.trim() == "if: env.DESKTOP == 'true'"),
        "the host test step is gated like every other build step: {step:?}"
    );
}

/// D304: the Playwright suite needs the tasqx-cli debug build its scratch
/// daemons run, so it comes after that build, on every leg. The tauri-driver
/// smoke needs the release binary `tauri build` leaves, and has no driver on
/// macOS, so it runs after the bundle on Ubuntu and Windows and never on macOS.
#[test]
fn the_build_job_runs_the_e2e_suite_and_the_tauri_smoke_in_order() {
    let text = workflow();
    let job = block(&text, "  build:");
    let at = |needle: &str| {
        job.iter()
            .position(|l| l.trim() == needle)
            .unwrap_or_else(|| panic!("the build job has no `{needle}` line"))
    };
    let cli = at("run: cargo build -p tasqx-cli -p tasqx-remote-dir");
    let e2e = at("run: npm run e2e");
    let bundle = at("run: bash scripts/desktop-bundle.sh");
    let linux = at(
        "run: xvfb-run --auto-servernum --server-args='-screen 0 1280x1024x24 -nolisten tcp' dbus-run-session -- npm run e2e:tauri",
    );
    let windows = at("- name: tauri-driver smoke (Windows)");
    assert!(
        cli < e2e,
        "the e2e daemons run the tasqx-cli debug build, so it comes first"
    );
    assert!(
        bundle < linux && bundle < windows,
        "the tauri-driver smoke launches the release binary the bundle step builds"
    );
    let step_of = |line: usize| {
        let start = job[..=line]
            .iter()
            .rposition(|l| l.trim_start().starts_with("- "))
            .expect("the line sits in a step");
        job[start..=line].join("\n")
    };
    assert!(
        step_of(linux).contains("matrix.os == 'ubuntu-latest'"),
        "the Linux smoke runs on ubuntu only: {}",
        step_of(linux)
    );
    // An elevated host on WebView2 150+ drops the --remote-debugging-port
    // msedgedriver passes through WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS, and
    // the runners run elevated; only the HKLM policy still reaches the runtime.
    // The script merges it into the key and restores the key afterwards, so
    // the release check launches the app as shipped (tests/webview2_policy.rs).
    let windows_step = job[windows..]
        .iter()
        .take_while(|l| !l.trim_start().starts_with("- name: Release checks"))
        .copied()
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        windows_step.contains("matrix.os == 'windows-latest'"),
        "the Windows smoke runs on windows only: {windows_step}"
    );
    for needle in [
        "HKLM:\\SOFTWARE\\Policies\\Microsoft\\Edge\\WebView2\\AdditionalBrowserArguments",
        "'tasqx-desktop.exe'",
        "--remote-debugging-port=0",
        "npm run e2e:tauri",
        "scripts/with-webview2-debug-port.ps1",
    ] {
        assert!(
            windows_step.contains(needle),
            "the Windows smoke step has `{needle}`: {windows_step}"
        );
    }
    // The headless WebKitGTK setup scripts/desktop-release-check.sh launches
    // the app under: without it the runner's WebKitGTK may never render, or
    // never load the page behind its bubblewrap sandbox.
    for var in [
        "WEBKIT_DISABLE_DMABUF_RENDERER: '1'",
        "WEBKIT_DISABLE_COMPOSITING_MODE: '1'",
        "LIBGL_ALWAYS_SOFTWARE: '1'",
        "WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS: '1'",
    ] {
        assert!(
            step_of(linux).contains(var),
            "the Linux smoke sets {var}: {}",
            step_of(linux)
        );
    }
    assert!(
        !job.iter()
            .any(|l| l.contains("e2e:tauri") && l.contains("macos")),
        "tauri-driver has no macOS driver; the smoke must not run there"
    );
}
