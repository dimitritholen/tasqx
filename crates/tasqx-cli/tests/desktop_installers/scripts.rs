//! `scripts/desktop-installers.sh`, run. Each fault leaves the release in the
//! state a real one would, and a second run without it has to finish the job.

use super::root;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

const TAG: &str = "v1.2.3";
const COMMIT: &str = "1111111111111111111111111111111111111111";
const MOVED: &str = "3333333333333333333333333333333333333333";
/// The files of one release, after `tasqx-desktop-<tag>-`. v0.17.0 set them.
const SUFFIXES: [&str; 6] = [
    "linux-x64.AppImage",
    "linux-x64.deb",
    "linux-x64.rpm",
    "macos-arm64.dmg",
    "windows-x64-setup.exe",
    "windows-x64.msi",
];

/// A `gh` over the files in `$STUB`: `assets/`, `body`, `commit`. A fault is a
/// file: `absent` and `draft` count the lookups that find no release or a
/// draft; `fail-at` ends an upload before its nth file; `drop-sums` loses the
/// checksums; `cut` stores every file short; `moves-after` and `edited-after`
/// count the reads after which the tag has moved or the notes were edited;
/// `no-edit` refuses the notes; `lost-at-read` and `moved-at-read` count the
/// reads of the notes after which a checksum is deleted or the tag has moved.
const GH: &str = r#"#!/bin/sh
printf '%s\n' "$*" >> "$STUB/log"
hash() { if command -v sha256sum >/dev/null; then sha256sum <"$1"; else shasum -a 256 <"$1"; fi | cut -c1-64; }
# True while the counter file $1 is above zero, one less each time.
left() {
    [ -e "$STUB/$1" ] || return 1
    n=$(cat "$STUB/$1"); [ "$n" -gt 0 ] || return 1
    echo $((n - 1)) > "$STUB/$1"
}
case "$*" in
*"--json isDraft"*)
    if left absent; then echo "release not found" >&2; exit 1; fi
    if left draft; then echo true; else echo false; fi ;;
*"--json assets"*)
    for f in "$STUB"/assets/*; do
        [ -e "$f" ] && echo "$(basename "$f") sha256:$(hash "$f")"
    done
    exit 0 ;;
*"--json body"*)
    if [ -e "$STUB/lost-at-read" ] && ! left lost-at-read; then rm -f "$STUB"/assets/*.deb.sha256; fi
    if [ -e "$STUB/moved-at-read" ] && ! left moved-at-read; then cp "$STUB/moved" "$STUB/commit"; fi
    if [ -e "$STUB/edited-after" ] && ! left edited-after; then echo "- by hand" >> "$STUB/body"; fi
    cat "$STUB/body" ;;
"api repos/o/r/commits/refs/tags/v1.2.3 "*)
    if [ -e "$STUB/moves-after" ] && ! left moves-after; then cp "$STUB/moved" "$STUB/commit"; fi
    cat "$STUB/commit" ;;
"release upload "*"--clobber")
    for f in "$@"; do
        [ -f "$f" ] || continue
        if [ -e "$STUB/fail-at" ] && ! left fail-at; then echo "HTTP 502" >&2; exit 1; fi
        case "$f" in *.sha256) [ -e "$STUB/drop-sums" ] && continue ;; esac
        cp "$f" "$STUB/assets/"
        if [ -e "$STUB/cut" ]; then echo short > "$STUB/assets/$(basename "$f")"; fi
    done ;;
"release edit "*)
    [ ! -e "$STUB/no-edit" ] || { echo "HTTP 500" >&2; exit 1; }
    while [ "$1" != --notes-file ]; do shift; done
    cp "$2" "$STUB/body" ;;
*) echo "unexpected: gh $*" >&2; exit 9 ;;
esac
"#;

/// A scratch directory with the bundles of one build in `bundles/` and the
/// release to fill in `gh/`.
struct Rig(PathBuf);

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Rig {
    fn new(name: &str) -> Rig {
        let dir = std::env::temp_dir().join(format!("tasqx-di-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let rig = Rig(dir);
        rig.bundles("first build");
        fs::create_dir_all(rig.0.join("gh/assets")).unwrap();
        rig.put("gh/commit", COMMIT);
        rig.put("gh/moved", MOVED);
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

    /// A rig whose installers are named and ready to attach.
    fn staged(name: &str) -> Rig {
        let rig = Rig::new(name);
        rig.stage();
        rig
    }

    /// What the three build legs upload, named as Tauri names it.
    fn bundles(&self, bytes: &str) {
        for (runner, file) in [
            ("windows", "nsis/Tasqx Desktop_1.2.3_x64-setup.exe"),
            ("windows", "msi/Tasqx Desktop_1.2.3_x64_en-US.msi"),
            ("macos", "dmg/Tasqx Desktop_1.2.3_aarch64.dmg"),
            ("ubuntu", "appimage/Tasqx Desktop_1.2.3_amd64.AppImage"),
            ("ubuntu", "deb/Tasqx Desktop_1.2.3_amd64.deb"),
            ("ubuntu", "rpm/Tasqx Desktop-1.2.3-1.x86_64.rpm"),
        ] {
            let dir = format!("bundles/tasqx-desktop-{runner}-latest");
            self.put(&format!("{dir}/{file}"), &format!("{bytes} {file}"));
            self.put(&format!("{dir}/commit.txt"), &format!("{COMMIT}\n"));
        }
    }

    fn put(&self, path: &str, text: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn command(&self, script: &str, args: &[&str], tag: &str) -> (bool, String) {
        let path = std::env::var("PATH").unwrap();
        let out = Command::new("bash")
            .arg(root().join("scripts").join(script))
            .args(args)
            .current_dir(&self.0)
            .env("PATH", format!("{}:{path}", self.0.join("bin").display()))
            .env("STUB", self.0.join("gh"))
            .env("RELEASE_TAG", tag)
            .env("RELEASE_COMMIT", COMMIT)
            .env("GITHUB_REPOSITORY", "o/r")
            .env("WAIT_MINUTES", "2")
            .env("POLL_SECONDS", "0")
            .output()
            .expect("run bash");
        let text = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
        (out.status.success(), text.into_owned())
    }

    fn run(&self, args: &[&str]) -> (bool, String) {
        self.command("desktop-installers.sh", args, TAG)
    }

    fn stage(&self) {
        let (ok, out) = self.run(&["stage", "bundles", "installers"]);
        assert!(ok, "{out}");
    }

    fn section(&self, mode: &str) -> String {
        let (ok, out) = self.command("desktop-release-notes.sh", &[mode, TAG], TAG);
        assert!(ok, "{out}");
        out
    }

    /// Attach, expecting success, a complete set and ready notes.
    fn attach(&self) -> String {
        let (ok, out) = self.run(&["attach", "installers"]);
        assert!(ok, "{out}");
        assert_eq!(self.files("gh/assets"), self.files("installers"));
        assert!(self.body().contains(&self.section("ready")), "{out}");
        assert!(!self.body().contains("not confirmed yet"));
        out
    }

    /// Attach with the fault files given, expecting it to fail saying `why`
    /// and the notes not to call the set ready. Then without: it completes.
    fn attach_fails_then_completes(&self, faults: &[(&str, &str)], why: &str) {
        for (name, value) in faults {
            self.put(&format!("gh/{name}"), value);
        }
        let (ok, out) = self.run(&["attach", "installers"]);
        assert!(!ok && out.contains(why), "wanted {why:?}: {out}");
        assert!(!self.body().contains("Take one:"), "ready after: {out}");
        for (name, _) in faults {
            fs::remove_file(self.0.join("gh").join(name)).unwrap();
        }
        self.put("gh/commit", COMMIT);
        self.attach();
    }

    fn body(&self) -> String {
        fs::read_to_string(self.0.join("gh/body")).unwrap()
    }

    /// The log lines of the calls that change a release, and a fresh log.
    fn writes(&self) -> Vec<String> {
        let log = fs::read_to_string(self.0.join("gh/log")).unwrap_or_default();
        self.put("gh/log", "");
        log.lines()
            .filter(|l| l.starts_with("release upload") || l.starts_with("release edit"))
            .map(str::to_string)
            .collect()
    }

    fn files(&self, dir: &str) -> BTreeMap<String, String> {
        fs::read_dir(self.0.join(dir))
            .unwrap()
            .map(|e| e.unwrap().path())
            .map(|p| {
                let name = p.file_name().unwrap().to_str().unwrap().to_string();
                (name, fs::read_to_string(p).unwrap())
            })
            .collect()
    }
}

#[test]
fn every_installer_gets_its_release_name_and_a_checksum_beside_it() {
    let out = Rig::staged("names").files("installers");
    let want: Vec<String> = SUFFIXES
        .iter()
        .map(|s| format!("tasqx-desktop-{TAG}-{s}"))
        .flat_map(|n| [n.clone(), format!("{n}.sha256")])
        .collect();
    assert_eq!(out.keys().cloned().collect::<Vec<_>>(), want);
    for name in want.iter().filter(|n| !n.ends_with(".sha256")) {
        let (hash, rest) = out[&format!("{name}.sha256")].split_at(64);
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(rest, format!("  {name}\n"), "the sha256sum format");
        // brew-formula.sh takes *.tar.gz.sha256; the rest build full names
        // that start with the version.
        assert!(!name.ends_with(".tar.gz") && !name.ends_with(".zip"));
    }
}

#[test]
fn a_build_that_cannot_be_named_truthfully_is_refused() {
    let mac = "bundles/tasqx-desktop-macos-latest";
    let dmg = format!("{mac}/dmg/Tasqx Desktop_1.2.3_aarch64.dmg");
    for (name, instead) in [
        ("missing", None),
        ("arch", Some("Tasqx Desktop_1.2.3_x64.dmg")),
        ("version", Some("Tasqx Desktop_1.2.4_aarch64.dmg")),
    ] {
        let rig = Rig::new(name);
        fs::remove_file(rig.0.join(&dmg)).unwrap();
        if let Some(file) = instead {
            rig.put(&format!("{mac}/dmg/{file}"), "x");
        }
        let (ok, out) = rig.run(&["stage", "bundles", "installers"]);
        assert!(!ok && out.contains("no *_1.2.3_aarch64.dmg"), "{out}");
    }
    let rig = Rig::new("commits");
    rig.put(&format!("{mac}/commit.txt"), MOVED);
    let (ok, out) = rig.run(&["stage", "bundles", "installers"]);
    assert!(!ok && out.contains("macos-latest built 3333"), "{out}");
}

#[test]
fn a_tag_that_is_not_a_version_runs_nothing() {
    let rig = Rig::staged("tag");
    for tag in ["v1.2.3;touch pwned", "$(touch pwned)", "../v1.2.3", "-R"] {
        for args in [
            vec!["commit"],
            vec!["stage", "bundles", "installers"],
            vec!["attach", "installers"],
        ] {
            let (ok, out) = rig.command("desktop-installers.sh", &args, tag);
            assert!(!ok && out.contains("not a version tag"), "{tag}: {out}");
        }
    }
    assert!(!rig.0.join("pwned").exists() && !rig.0.join("gh/log").exists());
}

#[test]
fn a_complete_release_is_not_touched_again() {
    let rig = Rig::staged("again");
    rig.attach();
    let writes = rig.writes();
    // Pending before the first file, ready after the last.
    assert_eq!(writes.len(), 3, "{writes:?}");
    assert!(writes[1].starts_with("release upload"), "{writes:?}");
    rig.attach();
    assert_eq!(rig.writes(), Vec::<String>::new());
}

#[test]
fn only_what_is_missing_or_wrong_is_replaced() {
    let rig = Rig::staged("some");
    rig.attach();
    rig.writes();
    let deb = format!("gh/assets/tasqx-desktop-{TAG}-linux-x64.deb");
    let sum = format!("gh/assets/tasqx-desktop-{TAG}-macos-arm64.dmg.sha256");
    rig.put(&deb, "other bytes");
    fs::remove_file(rig.0.join(&sum)).unwrap();
    rig.attach();
    let upload = &rig.writes()[1];
    assert_eq!(upload.matches("installers/").count(), 2, "{upload}");
    assert!(upload.contains("linux-x64.deb ") && upload.contains("dmg.sha256 "));
}

#[test]
fn an_upload_that_stops_halfway_leaves_pending_notes_and_a_rerun_completes_it() {
    let rig = Rig::staged("halfway");
    rig.attach_fails_then_completes(&[("fail-at", "3")], "HTTP 502");

    // Also when it was replacing a complete release with another build.
    rig.bundles("second build");
    rig.stage();
    rig.attach_fails_then_completes(&[("fail-at", "5")], "HTTP 502");
}

#[test]
fn files_that_arrive_short_or_not_at_all_never_make_the_notes_ready() {
    let rig = Rig::staged("cut");
    rig.attach_fails_then_completes(&[("cut", "")], "not on the release as built");
    let rig = Rig::staged("sums");
    rig.attach_fails_then_completes(&[("drop-sums", "")], ".deb.sha256");
}

#[test]
fn a_tag_that_moves_is_caught_before_the_upload_and_after_it() {
    let rig = Rig::staged("moved");
    rig.attach_fails_then_completes(&[("moves-after", "0")], "v1.2.3 moved");
    let rig = Rig::staged("moves");
    rig.attach_fails_then_completes(&[("moves-after", "1")], "v1.2.3 moved");
}

/// Two reads of the notes go with the pending text. The third is what the
/// ready text is made from, so what changes there is only seen by a look at
/// the files and the tag that comes after it.
#[test]
fn the_files_and_the_tag_are_read_again_after_the_ready_text_is_rendered() {
    let rig = Rig::staged("lost");
    rig.attach_fails_then_completes(&[("lost-at-read", "2")], ".deb.sha256");
    let rig = Rig::staged("late");
    rig.attach_fails_then_completes(&[("moved-at-read", "2")], "v1.2.3 moved");
}

/// All twelve files can be there while the notes still say pending: the last
/// write failed. So the text speaks of what is confirmed, not of what is there.
#[test]
fn the_pending_text_is_also_true_beside_a_whole_set() {
    let rig = Rig::staged("whole");
    rig.put("gh/body", &rig.section("pending"));
    rig.put("gh/no-edit", "");
    let (ok, out) = rig.run(&["attach", "installers"]);
    assert!(!ok && out.contains("HTTP 500"), "{out}");
    let body = rig.body();
    assert_eq!(rig.files("gh/assets").len(), 12);
    assert!(body.contains("not confirmed yet") && body.contains("once this section lists it"));
    for claim in ["complete", "missing", "failed", "still going"] {
        assert!(!body.contains(claim), "{claim:?} in {body}");
    }
}

#[test]
fn it_waits_for_the_release_to_be_published() {
    let rig = Rig::staged("wait");
    rig.put("gh/absent", "1");
    rig.put("gh/draft", "2");
    let out = rig.attach();
    assert_eq!(out.matches("waiting for the v1.2.3 release").count(), 3);

    let how = "gh workflow run desktop.yml -f tag=v1.2.3";
    let rig = Rig::staged("never");
    rig.attach_fails_then_completes(&[("absent", "99")], how);
    let rig = Rig::staged("draft");
    rig.attach_fails_then_completes(&[("draft", "99")], "still a draft");
    let rig = Rig::staged("edit");
    rig.attach_fails_then_completes(&[("no-edit", "")], "HTTP 500");
}

#[test]
fn a_notes_edit_made_meanwhile_is_kept() {
    // The first read is what the rewrite is made from, the second the check.
    let rig = Rig::staged("race");
    rig.attach_fails_then_completes(&[("edited-after", "1")], "someone edited the notes");
    assert!(rig.body().contains("\n- by hand\n"));
}

#[test]
fn only_the_generated_section_of_the_notes_changes() {
    let after = "# Deployment note\n\nkeep\n\n## What's Changed\n* x";
    let full = "**Full Changelog**: https://example.com/a...b";
    let rig = Rig::staged("notes");
    let (pending, ready) = (rig.section("pending"), rig.section("ready"));
    // Between markers, whatever stands around them, CRLF included.
    for (old, new) in [
        (
            format!("a\r\n\r\n{pending}{after}"),
            format!("a\r\n\r\n{ready}{after}"),
        ),
        (
            format!("a\n\n## Tasqx Desktop\nby hand\n\n### Next\nb\n{full}"),
            format!("a\n\n{ready}\n### Next\nb\n{full}"),
        ),
        (
            format!("a\n## Tasqx Desktop\n\nby hand\n{full}"),
            format!("a\n{ready}\n{full}"),
        ),
        (
            "a\n\n## Tasqx Desktop\n\nby hand".to_string(),
            format!("a\n\n{ready}"),
        ),
        // The other form of a heading, over one line and over two.
        (
            "a\n\n## Tasqx Desktop\n\nby hand\n\nDeployment\n----------\nkeep".to_string(),
            format!("a\n\n{ready}\nDeployment\n----------\nkeep"),
        ),
        (
            "a\n\n## Tasqx Desktop\n\nby hand\n\nTwo\r\nlines\r\n===\r\nkeep".to_string(),
            format!("a\n\n{ready}\nTwo\r\nlines\r\n===\r\nkeep"),
        ),
        ("a".to_string(), format!("a\n\n{ready}")),
    ] {
        rig.put("gh/body", &old);
        rig.attach();
        assert_eq!(rig.body().trim_end(), new.trim_end(), "from {old:?}");
    }
    // Half a pair of markers says nothing safe about where the section ends.
    rig.put(
        "gh/body",
        &pending.replace("<!-- tasqx-desktop:end -->", after),
    );
    let (ok, out) = rig.run(&["attach", "installers"]);
    assert!(!ok && out.contains("repair them by hand"), "{out}");
    assert!(rig.body().contains("# Deployment note"));
}
