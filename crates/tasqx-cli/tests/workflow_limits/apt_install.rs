//! `scripts/apt-install.sh`, run with stand-ins for what it calls: a healthy
//! mirror shows neither the retry nor the message.

use super::root;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

/// `sudo` leaves `/etc` alone. `timeout` notes its limit, and answers 124 as
/// often as `$HANGS` says, for the call `$HANGS_IN` names.
const TOOLS: [(&str, &str); 3] = [
    (
        "sudo",
        "[ \"$1\" != tee ] || exec cat >\"$STATE/conf\"\nexec \"$@\"",
    ),
    (
        "timeout",
        r#"shift 2; echo "limit $1 $*" >>"$STATE/calls"; shift
case "$*" in *"$HANGS_IN"*)
    echo x >>"$STATE/hangs"
    [ "$(wc -l <"$STATE/hangs")" -gt "$HANGS" ] || exit 124 ;;
esac
exec "$@""#,
    ),
    ("apt-get", "echo \"apt-get $*\" >>\"$STATE/calls\""),
];

/// Installed by a child, so this process never holds a write fd on an
/// executable another test's fork could inherit (ETXTBSY).
fn tool(bin: &Path, name: &str, body: &str) {
    fs::write(bin.join("source"), format!("#!/bin/sh\n{body}\n")).unwrap();
    let ok = Command::new("install")
        .args(["-m", "755", "source", name])
        .current_dir(bin)
        .status()
        .unwrap();
    assert!(ok.success(), "install {name}");
}

/// The script's outcome and the `apt-get` calls it made.
fn install(hangs_in: &str, hangs: u32) -> (Output, Vec<String>) {
    let dir = tempfile::tempdir().unwrap();
    for (name, body) in TOOLS {
        tool(dir.path(), name, body);
    }
    let path = format!(
        "{}:{}",
        dir.path().display(),
        std::env::var("PATH").unwrap()
    );
    let out = Command::new("bash")
        .arg(root().join("scripts/apt-install.sh"))
        .args(["zsh", "fish"])
        .env("PATH", path)
        .env("STATE", dir.path())
        .env("HANGS_IN", hangs_in)
        .env("HANGS", hangs.to_string())
        .output()
        .unwrap();
    let calls = fs::read_to_string(dir.path().join("calls")).unwrap_or_default();
    let conf = fs::read_to_string(dir.path().join("conf")).unwrap_or_default();
    assert!(
        conf.contains("Acquire::Retries"),
        "apt's own retries: {conf}"
    );
    assert!(conf.contains("Acquire::http::Timeout"), "{conf}");
    let apt = calls.lines().filter(|l| l.starts_with("apt-get"));
    (out, apt.map(str::to_string).collect())
}

fn text(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
}

const UPDATE: &str = "apt-get update";
const DOWNLOAD: &str = "apt-get install -y --download-only zsh fish";
const INSTALL: &str = "apt-get install -y zsh fish";

#[test]
fn a_healthy_mirror_is_asked_once() {
    let (out, calls) = install("nothing", 0);
    assert!(out.status.success(), "{}", text(&out));
    assert_eq!(calls, [UPDATE, DOWNLOAD, INSTALL]);
    assert!(!text(&out).contains("::"), "{}", text(&out));
}

#[test]
fn a_download_that_hangs_is_stopped_named_and_tried_once_more() {
    let (out, calls) = install("--download-only", 1);
    assert!(out.status.success(), "{}", text(&out));
    assert_eq!(calls, [UPDATE, UPDATE, DOWNLOAD, INSTALL]);
    assert!(text(&out).contains("::warning::"), "{}", text(&out));
    assert!(
        text(&out).contains("downloading zsh fish"),
        "{}",
        text(&out)
    );
}

#[test]
fn a_mirror_that_keeps_hanging_fails_and_says_what_hung() {
    for (hangs_in, what) in [
        ("--download-only", "downloading zsh fish"),
        ("update", "reading the package lists"),
    ] {
        let (out, calls) = install(hangs_in, 9);
        assert!(!out.status.success(), "{}", text(&out));
        assert!(!calls.iter().any(|c| c == INSTALL), "{calls:?}");
        let text = text(&out);
        assert!(text.contains("::error::"), "{text}");
        assert!(
            text.contains(&format!("{what} was stopped after")),
            "{text}"
        );
    }
}
