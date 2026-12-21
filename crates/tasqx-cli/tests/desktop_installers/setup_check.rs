//! `scripts/desktop-setup-check.sh`, run with stand-ins for the Windows tools
//! and the installer. The real ones run in the Desktop workflow; this holds
//! what a healthy runner never shows, that a dirty uninstall is a failure.

use super::root;
use std::fs;
use std::path::Path;
use std::process::Command;

/// `$HOME_DIR` stands for `%LOCALAPPDATA%`, and the file `listed` in it for the
/// registry entry. With `$STUCK` set the app's data cannot be deleted.
const TOOLS: [(&str, &str); 8] = [
    ("cygpath", "echo \"$2\""),
    ("reg", "[ -e \"$HOME_DIR/listed\" ]"),
    ("taskkill", "exit 0"),
    ("sleep", "exit 0"),
    ("timeout", "shift 3; exec \"$@\""),
    // The app dials once it runs, and by then it has written its data.
    ("powershell", "until [ -e \"$HOME_DIR/dev.tasqx.desktop\" ]; do :; done"),
    (
        "rm",
        "case \"$*\" in *dev.tasqx.desktop) [ -z \"$STUCK\" ] || exit 1 ;; esac; exec /bin/rm \"$@\"",
    ),
    (
        "setup.exe",
        r#"d="$HOME_DIR/Tasqx Desktop"; mkdir "$d"; touch "$HOME_DIR/listed"
cp "$BIN/app" "$d/tasqx-desktop.exe"; cp "$BIN/uninstall" "$d/uninstall.exe""#,
    ),
];
const APP: &str = "exec >/dev/null 2>&1; mkdir \"$HOME_DIR/dev.tasqx.desktop\"; exec /bin/sleep 5";
const UNINSTALL: &str = "exec /bin/rm -rf \"$HOME_DIR/Tasqx Desktop\" \"$HOME_DIR/listed\"";

/// Installed by a child, so this process never holds a write fd on an
/// executable another test's fork could inherit (ETXTBSY).
fn tool(bin: &Path, name: &str, body: &str) {
    fs::write(bin.join("source"), format!("#!/bin/sh\n{body}\n")).unwrap();
    let ok = Command::new("install")
        .args(["-m", "755", "source", name])
        .current_dir(bin)
        .status()
        .unwrap();
    assert!(ok.success());
}

fn check(name: &str, stuck: &str) -> (bool, String) {
    let dir = std::env::temp_dir().join(format!("tasqx-sc-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let (bin, home) = (dir.join("bin"), dir.join("home"));
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&home).unwrap();
    for (name, body) in TOOLS {
        tool(&bin, name, body);
    }
    tool(&bin, "app", APP);
    tool(&bin, "uninstall", UNINSTALL);
    let path = std::env::var("PATH").unwrap();
    let out = Command::new("bash")
        .arg(root().join("scripts/desktop-setup-check.sh"))
        .arg(bin.join("setup.exe"))
        .env("PATH", format!("{}:{path}", bin.display()))
        .env("LOCALAPPDATA", &home)
        .env("HOME_DIR", &home)
        .env("BIN", &bin)
        .env("STUCK", stuck)
        .output()
        .expect("run bash");
    fs::remove_dir_all(&dir).unwrap();
    let text = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text.into_owned())
}

#[test]
fn data_that_stays_behind_fails_the_setup_check() {
    let (ok, out) = check("clean", "");
    assert!(ok && out.contains("ok    uninstalled clean"), "{out}");
    let (ok, out) = check("stuck", "1");
    assert!(!ok && out.contains("the app's data is still in"), "{out}");
}
