//! `scripts/desktop-setup-check.sh`, run with stand-ins for the Windows tools
//! and the installer. The real ones run in the Desktop workflow; this holds
//! what a healthy runner never shows, that a dirty uninstall is a failure.

use super::root;
use std::fs;
use std::path::Path;
use std::process::Command;

/// `$HOME_DIR` stands for `%LOCALAPPDATA%`, and the file `listed` in it for the
/// registry entry. `running` in it has a line for each time the app is still
/// listed after it was stopped. `$STUCK` names what does not go away.
const TOOLS: [(&str, &str); 8] = [
    ("cygpath", "echo \"$2\""),
    ("reg", "[ -e \"$HOME_DIR/listed\" ]"),
    ("taskkill", "exit 0"),
    ("sleep", "exit 0"),
    ("timeout", "shift 3; exec \"$@\""),
    // The app dials once it runs, and by then it has written its data.
    (
        "powershell",
        r#"case "$*" in
*WaitForConnection*) until [ -e "$HOME_DIR/dev.tasqx.desktop" ]; do :; done ;;
*Win32_Process*)
    head -n 1 "$HOME_DIR/running"
    [ "$STUCK" = process ] && exit
    sed 1d "$HOME_DIR/running" > "$HOME_DIR/rest"; mv "$HOME_DIR/rest" "$HOME_DIR/running" ;;
*Start-Process*) exec "$COPY" ;;
esac"#,
    ),
    (
        "rm",
        "case \"$*\" in *dev.tasqx.desktop) [ \"$STUCK\" != data ] || exit 1 ;; esac; exec /bin/rm \"$@\"",
    ),
    (
        "setup.exe",
        r#"d="$HOME_DIR/Tasqx Desktop"; mkdir "$d"; touch "$HOME_DIR/listed"
printf '%s\n' '42 tasqx-desktop.exe' '43 msedgewebview2.exe' > "$HOME_DIR/running"
cp "$BIN/app" "$d/tasqx-desktop.exe"; cp "$BIN/uninstall" "$d/uninstall.exe""#,
    ),
];
const APP: &str = "exec >/dev/null 2>&1; mkdir \"$HOME_DIR/dev.tasqx.desktop\"; exec /bin/sleep 5";
/// Like the real one it says nothing about what it could not delete: files of
/// a process that still runs, or itself when started from the install folder.
const UNINSTALL: &str = r#"d="$HOME_DIR/Tasqx Desktop"
[ ! -s "$HOME_DIR/running" ] || exit 0
[ "$STUCK" != abort ] || exit 2
[ "$STUCK" = registry ] || /bin/rm "$HOME_DIR/listed"
/bin/rm "$d/tasqx-desktop.exe"
case "$0" in "$d"/*) exit 0 ;; esac
[ "$STUCK" = file ] || /bin/rm -r "$d""#;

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
fn it_uninstalls_once_the_app_has_closed_and_nothing_holds_the_uninstaller() {
    let (ok, out) = check("clean", "");
    assert!(ok && out.contains("ok    uninstalled clean"), "{out}");
}

#[test]
fn what_stays_behind_fails_the_setup_check_by_name() {
    let entry = r"registry  HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Tasqx Desktop";
    for (stuck, why, left, not_left) in [
        ("data", "the app's data is still in", "", "file  "),
        (
            "process",
            "this still runs",
            "42 tasqx-desktop.exe",
            "file  ",
        ),
        ("file", "this is left", "Tasqx Desktop/uninstall.exe", entry),
        ("registry", "this is left", entry, "file  "),
        ("abort", "the uninstaller failed", entry, "process  "),
    ] {
        let (ok, out) = check(stuck, stuck);
        assert!(
            !ok && out.contains(why) && out.contains(left),
            "{stuck}: {out}"
        );
        assert!(!out.contains(not_left), "{stuck}: {out}");
    }
}
