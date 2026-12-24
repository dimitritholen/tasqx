//! Guards for the desktop installers a GitHub release carries (DESIGN.md
//! D334). `desktop_installers/scripts.rs` runs the script that names and
//! attaches them against a stand-in `gh`. What only GitHub evaluates, who may
//! write to a release and from where, is held here as text.
//!
//! Parsing is line-based like the other workflow guards
//! (`desktop_workflow.rs`): no YAML model, and every scan pins a floor.

use tasqx_scratch as _;

use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    fs::read_to_string(root().join(path))
        .unwrap_or_else(|e| panic!("{path}: {e}"))
        .replace("\r\n", "\n")
}

/// The lines of the job `name`, comments left out.
fn job(workflow: &str, name: &str) -> Vec<String> {
    let header = format!("  {name}:");
    let lines: Vec<String> = workflow
        .lines()
        .skip_while(|l| *l != header)
        .skip(1)
        .take_while(|l| l.trim().is_empty() || l.starts_with("   ") || l.trim().starts_with('#'))
        .filter(|l| !l.trim().starts_with('#'))
        .map(|l| l.trim().to_string())
        .collect();
    assert!(lines.len() > 5, "no job {name:?}; fix this guard");
    lines
}

/// The one thing that keeps a pull request, a branch push and another branch's
/// scripts away from the token that writes.
#[test]
fn only_the_attach_job_can_write_and_only_for_a_tag_push_or_from_the_default_branch() {
    let text = read(".github/workflows/desktop.yml");
    assert!(text.contains("\npermissions:\n  contents: read\n\n"));
    let writes: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#') && l.contains(": write"))
        .collect();
    assert_eq!(writes, ["contents: write"]);
    let attach = job(&text, "attach");
    assert!(attach.contains(&"contents: write".to_string()));
    let condition = "if: >- \
        (github.event_name == 'push' && github.ref_type == 'tag') || \
        (github.event_name == 'workflow_dispatch' && inputs.tag != '' && \
        github.ref == format('refs/heads/{0}', github.event.repository.default_branch)) \
        runs-on:";
    assert!(attach.join(" ").contains(condition), "{attach:?}");
    // Which skips it when a check failed, or the tag had no commit.
    assert!(attach.contains(&"needs: [changes, installers]".to_string()));
    // A manual run on `main` builds the tag it names; beside the token that
    // writes it runs its own scripts, so no checkout here takes a ref.
    let checkouts = |l: &&String| l.contains("uses: actions/checkout@");
    assert_eq!(attach.iter().filter(checkouts).count(), 1);
    for key in ["ref:", "repository:", "git "] {
        assert!(!attach.iter().any(|l| l.contains(key)), "{key} in attach");
    }
    for action in attach.iter().filter_map(|l| l.split_once("uses: ")) {
        let sha = action.1.split(['@', ' ']).nth(1).unwrap_or("");
        assert!(
            sha.len() == 40 && sha.chars().all(|c| c.is_ascii_hexdigit()),
            "{} runs beside a token that can write: pin it by commit",
            action.1
        );
    }
}

/// An expression inside a script is pasted into it before a shell reads it,
/// so a tag or branch name there would run as code. Expressions belong in
/// `key: value` lines, and never under `run`.
#[test]
fn no_expression_is_pasted_into_a_desktop_script() {
    let text = read(".github/workflows/desktop.yml");
    let mut seen = 0;
    for line in text.lines().map(str::trim) {
        if line.starts_with('#') || !line.contains("${{") {
            continue;
        }
        seen += 1;
        let key = line.trim_start_matches("- ").split(": ").next().unwrap();
        let is_key = key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        assert!(is_key && key != "run", "pasted into a script: {line}");
    }
    assert!(seen >= 15, "found {seen} expressions; fix this guard");
}

/// v0.17.0 is the one release the workflow can rebuild whose commit has no
/// such script. Any other run without it has to fail.
#[test]
fn only_v0_17_0_goes_without_the_setup_check() {
    let build = job(&read(".github/workflows/desktop.yml"), "build");
    let step = build.iter().position(|l| l == "- name: Setup.exe check");
    let step = &build[step.expect("no Setup.exe check")..];
    assert_eq!(
        step[1],
        "if: env.DESKTOP == 'true' && matrix.os == 'windows-latest' && \
         (inputs.tag != 'v0.17.0' || hashFiles('scripts/desktop-setup-check.sh') != '')"
    );
    assert!(step.contains(&"run: bash scripts/desktop-setup-check.sh".to_string()));
}

/// Where a reader takes a file, the text has to give the same condition the
/// pending notes do, and the way around a system without FUSE.
#[test]
fn the_download_texts_name_the_condition_and_the_way_around_fuse() {
    let flat = |path: &str| read(path).split_whitespace().collect::<Vec<_>>().join(" ");
    let wiki = flat("docs/wiki/Desktop-App.md");
    assert!(flat("README.md").contains("from a release whose notes list it"));
    assert!(wiki.contains("Use them once the \"Tasqx Desktop\" section of the release notes lists"));
    for text in [wiki, flat("scripts/desktop-release-notes.sh")] {
        assert!(text.contains("APPIMAGE_EXTRACT_AND_RUN=1"));
    }
}

#[test]
fn the_cli_release_does_not_wait_for_the_desktop_build() {
    let release = job(&read(".github/workflows/release.yml"), "release");
    assert!(release.contains(&"needs: [build, package-token]".to_string()));
}

/// The scripts themselves, on a scratch directory and a stand-in `gh`.
#[cfg(unix)]
#[path = "desktop_installers/scripts.rs"]
mod scripts;

/// `desktop-setup-check.sh`, with stand-ins for what only Windows has.
#[cfg(unix)]
#[path = "desktop_installers/setup_check.rs"]
mod setup_check;
