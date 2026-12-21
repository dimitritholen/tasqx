//! `scripts/desktop-installers.sh` and `scripts/desktop-attach.sh`, run.

use super::{root, SUFFIXES};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const TAG: &str = "v1.2.3";
const COMMIT: &str = "1111111111111111111111111111111111111111";

/// A scratch directory with the bundles of one build and a release to fill:
/// `gh/` holds the release's assets, notes and tag commit as plain files.
struct Rig(PathBuf);

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A `gh` over the files in `$STUB`. `release` exists once `polls` lookups
/// have been made; `cut` makes every upload arrive short.
const GH: &str = r#"#!/bin/sh
printf '%s\n' "$*" >> "$STUB/log"
hash() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -c1-64; }
case "$*" in
*"--json tagName"*)
    left=$(cat "$STUB/polls")
    [ "$left" -gt 0 ] || exit 0
    echo $((left - 1)) > "$STUB/polls"
    echo "release not found" >&2
    exit 1 ;;
*"--json assets"*)
    for f in "$STUB"/assets/*; do echo "$(basename "$f") sha256:$(hash "$f")"; done ;;
*"--json body"*) cat "$STUB/body" ;;
"api repos/o/r/commits/refs/tags/v1.2.3 "*) cat "$STUB/commit" ;;
"release upload "*"--clobber")
    for f in "$@"; do
        [ -f "$f" ] || continue
        cp "$f" "$STUB/assets/"
        if [ -e "$STUB/cut" ]; then echo short > "$STUB/assets/$(basename "$f")"; fi
    done ;;
"release edit "*)
    while [ "$1" != --notes-file ]; do shift; done
    cp "$2" "$STUB/body" ;;
*) echo "unexpected: gh $*" >&2; exit 9 ;;
esac
"#;

impl Rig {
    fn new(name: &str) -> Rig {
        let dir = std::env::temp_dir().join(format!("tasqx-di-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let rig = Rig(dir);
        rig.bundles();
        fs::create_dir_all(rig.0.join("gh/assets")).unwrap();
        rig.put("gh/polls", "0");
        rig.put("gh/commit", COMMIT);
        rig.put("gh/body", "## What's Changed\n* a thing\n");
        rig.put("bin/gh.txt", GH);
        // Installed by a child, so this process never holds a write fd on an
        // executable another test's fork could inherit (ETXTBSY).
        let ok = Command::new("install")
            .args(["-m", "755", "gh.txt", "gh"])
            .current_dir(rig.0.join("bin"))
            .status()
            .unwrap();
        assert!(ok.success());
        rig
    }

    /// What the three build legs upload, named as Tauri names it.
    fn bundles(&self) {
        for (runner, file) in [
            ("windows-latest", "nsis/Tasqx Desktop_1.2.3_x64-setup.exe"),
            ("windows-latest", "msi/Tasqx Desktop_1.2.3_x64_en-US.msi"),
            ("macos-latest", "dmg/Tasqx Desktop_1.2.3_aarch64.dmg"),
            (
                "ubuntu-latest",
                "appimage/Tasqx Desktop_1.2.3_amd64.AppImage",
            ),
            ("ubuntu-latest", "deb/Tasqx Desktop_1.2.3_amd64.deb"),
            ("ubuntu-latest", "rpm/Tasqx Desktop-1.2.3-1.x86_64.rpm"),
        ] {
            self.put(&format!("bundles/tasqx-desktop-{runner}/{file}"), file);
            self.put(
                &format!("bundles/tasqx-desktop-{runner}/commit.txt"),
                &format!("{COMMIT}\n"),
            );
        }
    }

    fn put(&self, path: &str, text: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn run(&self, script: &str, args: &[&str], tag: &str) -> (bool, String) {
        let path = format!(
            "{}:{}",
            self.0.join("bin").display(),
            std::env::var("PATH").unwrap()
        );
        let out = Command::new("bash")
            .arg(root().join("scripts").join(script))
            .args(args)
            .current_dir(&self.0)
            .env("PATH", path)
            .env("STUB", self.0.join("gh"))
            .env("RELEASE_TAG", tag)
            .env("GITHUB_REPOSITORY", "o/r")
            .env("WAIT_MINUTES", "2")
            .env("POLL_SECONDS", "0")
            .output()
            .expect("run bash");
        let text = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
        (out.status.success(), text.into_owned())
    }

    fn stage(&self) -> (bool, String) {
        self.run("desktop-installers.sh", &["bundles", "installers"], TAG)
    }

    fn attach(&self) -> (bool, String) {
        self.run("desktop-attach.sh", &["installers"], TAG)
    }

    fn staged(&self) {
        let (ok, out) = self.stage();
        assert!(ok, "{out}");
    }

    fn body(&self) -> String {
        fs::read_to_string(self.0.join("gh/body")).unwrap()
    }

    fn log(&self) -> String {
        fs::read_to_string(self.0.join("gh/log")).unwrap_or_default()
    }
}

fn files(dir: &Path) -> BTreeMap<String, String> {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap())
        .map(|e| {
            (
                e.file_name().into_string().unwrap(),
                fs::read_to_string(e.path()).unwrap(),
            )
        })
        .collect()
}

#[test]
fn every_installer_gets_its_release_name_and_a_checksum_beside_it() {
    let rig = Rig::new("names");
    rig.staged();
    let mut out = files(&rig.0.join("installers"));
    assert_eq!(
        out.remove("commit.txt").as_deref().map(str::trim),
        Some(COMMIT)
    );
    let mut want: Vec<String> = SUFFIXES
        .iter()
        .map(|s| format!("tasqx-desktop-{TAG}-{s}"))
        .flat_map(|n| [format!("{n}.sha256"), n])
        .collect();
    want.sort();
    assert_eq!(out.keys().cloned().collect::<Vec<_>>(), want);
    for name in want.iter().filter(|n| !n.ends_with(".sha256")) {
        let sum = &out[&format!("{name}.sha256")];
        let (hash, rest) = sum.split_at(64);
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()), "{sum}");
        assert_eq!(rest, format!("  {name}\n"), "the sha256sum format");
    }
}

#[test]
fn a_build_that_cannot_be_named_truthfully_is_refused() {
    let bundles = "bundles/tasqx-desktop-macos-latest";
    let dmg = format!("{bundles}/dmg/Tasqx Desktop_1.2.3_aarch64.dmg");

    // Missing, built for another architecture, or of another version.
    for (name, instead) in [
        ("missing", None),
        ("arch", Some("Tasqx Desktop_1.2.3_x64.dmg")),
        ("version", Some("Tasqx Desktop_1.2.4_aarch64.dmg")),
    ] {
        let rig = Rig::new(name);
        fs::remove_file(rig.0.join(&dmg)).unwrap();
        if let Some(file) = instead {
            rig.put(&format!("{bundles}/dmg/{file}"), "x");
        }
        let (ok, out) = rig.stage();
        assert!(!ok && out.contains("::error::"), "{name}: {out}");
    }

    let rig = Rig::new("commits");
    rig.put(&format!("{bundles}/commit.txt"), "2222\n");
    let (ok, out) = rig.stage();
    assert!(!ok && out.contains("another system built"), "{out}");
}

#[test]
fn a_tag_that_is_not_a_version_runs_nothing() {
    let rig = Rig::new("tag");
    rig.staged();
    for tag in ["v1.2.3;touch pwned", "$(touch pwned)", "../v1.2.3", "-R"] {
        for (script, args) in [
            ("desktop-installers.sh", vec!["bundles", "installers"]),
            ("desktop-attach.sh", vec!["installers"]),
        ] {
            let (ok, out) = rig.run(script, &args, tag);
            assert!(!ok && out.contains("not a version tag"), "{tag}: {out}");
        }
    }
    assert!(!rig.0.join("pwned").exists());
    assert_eq!(rig.log(), "", "gh was called");
}

#[test]
fn attaching_twice_leaves_the_same_release() {
    let rig = Rig::new("twice");
    rig.staged();
    // What release.yml published: the pending section, then GitHub's notes.
    let (_, pending) = rig.run("desktop-release-notes.sh", &["pending", TAG], TAG);
    let rest = "**Full Changelog**: https://example.com/a...b";
    rig.put(
        "gh/body",
        &format!("### Fixed\r\n\r\n- it\r\n\n{pending}\n{rest}\n"),
    );
    rig.put("gh/assets/tasqx-v1.2.3-x86_64-pc-windows-msvc.zip", "cli");

    let (ok, out) = rig.attach();
    assert!(ok, "{out}");
    let (body, assets) = (rig.body(), files(&rig.0.join("gh/assets")));
    assert_eq!(assets.len(), 13, "12 files beside the CLI's: {assets:?}");
    assert!(!assets.contains_key("commit.txt"));
    assert!(
        body.starts_with(&format!(
            "### Fixed\n\n- it\n\n{rest}\n\n## Tasqx Desktop\n"
        )),
        "{body}"
    );
    assert!(!body.contains("not on this release yet"), "{body}");
    assert!(body.contains("tasqx-desktop-v1.2.3-macos-arm64.dmg"));

    let (ok, out) = rig.attach();
    assert!(ok, "{out}");
    assert_eq!(rig.body(), body);
    assert_eq!(files(&rig.0.join("gh/assets")), assets);
    assert_eq!(rig.log().matches("release edit").count(), 1);
}

#[test]
fn it_waits_for_the_release_and_says_what_to_run_when_none_comes() {
    let rig = Rig::new("wait");
    rig.staged();
    rig.put("gh/polls", "3");
    let (ok, out) = rig.attach();
    assert!(ok, "{out}");
    assert_eq!(out.matches("waiting for the v1.2.3 release").count(), 3);

    let rig = Rig::new("never");
    rig.staged();
    rig.put("gh/polls", "99");
    let (ok, out) = rig.attach();
    assert!(
        !ok && out.contains("gh workflow run desktop.yml -f tag=v1.2.3"),
        "{out}"
    );
    assert!(!rig.log().contains("release upload"));
}

#[test]
fn a_moved_tag_or_a_cut_off_upload_is_a_failure() {
    let rig = Rig::new("moved");
    rig.staged();
    rig.put("gh/commit", "3333");
    let (ok, out) = rig.attach();
    assert!(!ok && out.contains("but v1.2.3 is 3333"), "{out}");
    assert!(!rig.log().contains("release upload"));

    let rig = Rig::new("cut");
    rig.staged();
    rig.put("gh/cut", "");
    let (ok, out) = rig.attach();
    assert!(!ok && out.contains("does not match its checksum"), "{out}");
    assert!(!rig.log().contains("release edit"));
}
