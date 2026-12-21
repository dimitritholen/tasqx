//! Guards for the desktop installers a GitHub release carries (DESIGN.md
//! D334): who may write to a release, that the CLI's release never waits, that
//! the new files cannot be taken for the CLI's, and the two scripts that name
//! and attach them, run against a stand-in `gh`.
//!
//! Parsing is line-based like the other workflow guards
//! (`desktop_workflow.rs`): no YAML model, and every scan pins a floor.

use std::fs;
use std::path::{Path, PathBuf};

/// The files of one release, after `tasqx-desktop-<tag>-`. v0.17.0 set them.
const SUFFIXES: [&str; 6] = [
    "windows-x64-setup.exe",
    "windows-x64.msi",
    "macos-arm64.dmg",
    "linux-x64.AppImage",
    "linux-x64.deb",
    "linux-x64.rpm",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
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

fn has(lines: &[String], line: &str) -> bool {
    lines.iter().any(|l| l == line)
}

#[test]
fn only_the_attach_job_can_write_and_never_for_a_pull_request() {
    let text = read(".github/workflows/desktop.yml");
    let top: Vec<&str> = text
        .lines()
        .skip_while(|l| *l != "permissions:")
        .skip(1)
        .take_while(|l| !l.trim().is_empty())
        .collect();
    assert_eq!(top, ["  contents: read"], "every job starts read-only");

    let writes = text
        .lines()
        .filter(|l| !l.trim().starts_with('#') && l.contains(": write"))
        .count();
    let attach = job(&text, "attach");
    assert!(has(&attach, "contents: write"));
    assert_eq!(writes, 1, "a second permission to write in desktop.yml");
    assert!(
        has(
            &attach,
            "if: github.event_name != 'pull_request' && (inputs.tag != '' || github.ref_type == 'tag')"
        ),
        "the attach job must run for a tag only: {attach:?}"
    );
    assert!(has(&attach, "persist-credentials: false"));

    let attaching = text
        .lines()
        .filter(|l| l.contains("run:") && l.contains("desktop-attach.sh"))
        .count();
    assert_eq!(attaching, 1, "one step attaches, in the attach job");
    assert!(has(
        &attach,
        "run: bash scripts/desktop-attach.sh installers"
    ));
}

#[test]
fn the_attach_job_waits_for_every_check_and_pins_its_actions() {
    let text = read(".github/workflows/desktop.yml");
    assert!(has(&job(&text, "installers"), "needs: [changes, build]"));
    let attach = job(&text, "attach");
    assert!(has(&attach, "needs: installers"));
    let actions: Vec<&str> = attach
        .iter()
        .filter_map(|l| l.split_once("uses: "))
        .map(|(_, action)| action)
        .collect();
    assert_eq!(actions.len(), 2, "{actions:?}");
    for action in actions {
        let sha = action.split(['@', ' ']).nth(1).unwrap_or("");
        assert!(
            sha.len() == 40 && sha.chars().all(|c| c.is_ascii_hexdigit()),
            "{action} runs beside a token that can write: pin it by commit"
        );
    }
}

/// A tag name is text someone else may have chosen. It may reach a shell as an
/// environment variable, never as an expression pasted into the script.
#[test]
fn a_tag_name_never_becomes_part_of_a_script() {
    let text = read(".github/workflows/desktop.yml");
    let used: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#'))
        .filter(|l| ["inputs.tag", "github.ref"].iter().any(|n| l.contains(n)))
        .collect();
    assert!(used.len() >= 5, "found {used:?}; fix this guard");
    for line in used {
        let key = line.split(':').next().unwrap_or("");
        assert!(
            [
                "RELEASE_TAG",
                "group",
                "cancel-in-progress",
                "ref",
                "if",
                "- if"
            ]
            .contains(&key),
            "a tag name in a place that may be a script: {line}"
        );
    }
}

/// A manual run builds the commit of the tag it names, and signs like the
/// tag's own run would, or it would swap signed installers for unsigned ones.
#[test]
fn a_manual_run_builds_and_signs_what_the_tag_run_does() {
    let text = read(".github/workflows/desktop.yml");
    let build = job(&text, "build");
    assert!(has(
        &build,
        "ref: ${{ inputs.tag && format('refs/tags/{0}', inputs.tag) || '' }}"
    ));
    let secrets: Vec<&String> = build
        .iter()
        .filter(|l| l.starts_with("APPLE_") && l.contains("secrets."))
        .collect();
    assert_eq!(secrets.len(), 6, "{secrets:?}");
    for line in secrets {
        assert!(line.contains("env.RELEASE_TAG != '' && secrets."), "{line}");
    }
}

#[test]
fn the_cli_release_does_not_wait_for_the_desktop_build() {
    let release = job(&read(".github/workflows/release.yml"), "release");
    assert!(has(&release, "needs: [build, package-token]"));
    let notes = release
        .iter()
        .position(|l| l.contains("desktop-release-notes.sh pending"))
        .expect("the release says its installers are still to come");
    assert!(
        release[notes + 1].contains("|| echo \"::warning::"),
        "a failing desktop text must not stop the CLI release: {}",
        release[notes + 1]
    );
}

/// install.sh, install.ps1, Homebrew and Scoop build or match the names of the
/// CLI's archives; no desktop file may be one of them.
#[test]
fn no_desktop_file_can_be_taken_for_a_cli_archive() {
    let script = read("scripts/desktop-installers.sh");
    let placed: Vec<&str> = script
        .lines()
        .filter(|l| l.starts_with("place "))
        .filter_map(|l| l.split_whitespace().last())
        .collect();
    assert_eq!(placed, SUFFIXES, "the set every release carries (v0.17.0)");
    assert!(script.contains("name=\"tasqx-desktop-${tag}-$4\""));

    // What each reader takes: a glob on the ending, or a full name.
    assert!(read("scripts/brew-formula.sh").contains("--pattern \"*.tar.gz.sha256\""));
    assert!(read("scripts/scoop-manifest.sh").contains("--pattern \"${WINDOWS}.sha256\""));
    assert!(read("install.sh").contains("/${tag}/tasqx-${tag}-${target}.tar.gz\""));
    assert!(read("install.ps1").contains("/$tag/tasqx-$tag-$target.zip\""));
    for suffix in placed {
        for ending in [".tar.gz", ".zip"] {
            assert!(!suffix.ends_with(ending), "{suffix} looks like an archive");
        }
    }
}

/// The two texts that say which file to take name every file there is.
#[test]
fn the_notes_and_the_wiki_name_every_installer() {
    let notes = read("scripts/desktop-release-notes.sh");
    let wiki = read("docs/wiki/Getting-Started.md");
    for suffix in SUFFIXES {
        assert!(notes.contains(suffix), "the release notes miss {suffix}");
        assert!(wiki.contains(suffix), "Getting Started misses {suffix}");
    }
    for (name, text) in [("notes", &notes), ("wiki", &wiki)] {
        for word in ["More info", "Run anyway", "Open Anyway", "tasqx daemon"] {
            assert!(text.contains(word), "the {name} lost {word:?}");
        }
    }
}

/// The scripts themselves, on a scratch directory and a stand-in `gh`.
#[cfg(unix)]
#[path = "desktop_installers/scripts.rs"]
mod scripts;
