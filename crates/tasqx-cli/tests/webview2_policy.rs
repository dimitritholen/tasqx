//! `scripts/with-webview2-debug-port.ps1`: the desktop workflow's Windows
//! tauri-driver smoke needs the WebView2 debugging port opened by policy
//! (D304), on a key that may already hold other policy values. The script
//! must merge into what is there and put it all back, on success and on
//! failure alike. Run here against a scratch key under HKCU, never HKLM.
#![cfg(windows)]

use tasqx_scratch as _;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const NAME: &str = "tasqx-desktop.exe";
const FLAG: &str = "--remote-debugging-port=0";

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/with-webview2-debug-port.ps1")
}

fn ps(script: &str) -> Output {
    Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
        ])
        .output()
        .expect("powershell runs")
}

fn ps_ok(script: &str) -> String {
    let out = ps(script);
    assert!(
        out.status.success(),
        "powershell failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A scratch key, removed whatever the test does.
struct Scratch(String);

impl Scratch {
    fn new(tag: &str) -> Self {
        let key = format!(
            "HKCU:\\Software\\tasqx-test-webview2-{tag}-{}",
            std::process::id()
        );
        ps(&format!(
            "Remove-Item -Path '{key}' -Recurse -ErrorAction SilentlyContinue"
        ));
        Scratch(key)
    }
    /// The policy key under the scratch root, as the workflow nests it.
    fn policy(&self) -> String {
        format!("{}\\Policies\\AdditionalBrowserArguments", self.0)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        ps(&format!(
            "Remove-Item -Path '{}' -Recurse -ErrorAction SilentlyContinue",
            self.0
        ));
    }
}

/// Runs the script with a child that records the value it sees, then exits `code`.
fn run(key: &str, seen: &Path, code: i32) -> Output {
    let child = seen.with_extension("ps1");
    std::fs::write(
        &child,
        format!(
            "(Get-Item '{key}').GetValue('{NAME}') | Set-Content -NoNewline '{}'\r\nexit {code}\r\n",
            seen.display()
        ),
    )
    .unwrap();
    let out = with_policy(
        key,
        &format!(
            "powershell -NoProfile -NonInteractive -ExecutionPolicy Bypass -File '{}'",
            child.display()
        ),
    );
    let _ = std::fs::remove_file(child);
    out
}

fn with_policy(key: &str, command: &str) -> Output {
    Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(script())
        .args(["-Key", key, "-Name", NAME, "-Flag", FLAG, "-Run", command])
        .output()
        .expect("the script runs")
}

fn value(key: &str, name: &str) -> String {
    ps_ok(&format!(
        "$k = Get-Item '{key}' -ErrorAction SilentlyContinue; if ($k) {{ $v = $k.GetValue('{name}', $null, 'DoNotExpandEnvironmentNames'); if ($null -ne $v) {{ \"$($k.GetValueKind('{name}'))=$v\" }} else {{ 'absent' }} }} else {{ 'no key' }}"
    ))
}

#[test]
fn an_existing_value_is_merged_into_and_restored_with_its_kind_and_its_neighbours() {
    let scratch = Scratch::new("merge");
    let key = scratch.policy();
    ps_ok(&format!(
        "New-Item -Path '{key}' -Force | Out-Null; \
         New-ItemProperty -Path '{key}' -Name '{NAME}' -Value '--lang=nl' -PropertyType ExpandString | Out-Null; \
         New-ItemProperty -Path '{key}' -Name 'other.exe' -Value '--other' -PropertyType String | Out-Null"
    ));
    let seen = std::env::temp_dir().join(format!("webview2-seen-merge-{}", std::process::id()));

    let out = run(&key, &seen, 0);

    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(&seen).unwrap(),
        format!("--lang=nl {FLAG}")
    );
    assert_eq!(value(&key, NAME), "ExpandString=--lang=nl");
    assert_eq!(value(&key, "other.exe"), "String=--other");
    let _ = std::fs::remove_file(seen);
}

#[test]
fn an_absent_key_is_created_for_the_run_and_removed_after_it() {
    let scratch = Scratch::new("absent");
    let key = scratch.policy();
    let seen = std::env::temp_dir().join(format!("webview2-seen-absent-{}", std::process::id()));

    let out = run(&key, &seen, 0);

    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(std::fs::read_to_string(&seen).unwrap(), FLAG);
    assert_eq!(value(&key, NAME), "no key");
    assert_eq!(
        value(&scratch.0, NAME),
        "no key",
        "the parents it created go too"
    );
    let _ = std::fs::remove_file(seen);
}

#[test]
fn a_failing_run_still_restores_and_passes_its_exit_code_on() {
    let scratch = Scratch::new("fail");
    let key = scratch.policy();
    ps_ok(&format!(
        "New-Item -Path '{key}' -Force | Out-Null; \
         New-ItemProperty -Path '{key}' -Name 'other.exe' -Value '--other' -PropertyType String | Out-Null"
    ));
    let seen = std::env::temp_dir().join(format!("webview2-seen-fail-{}", std::process::id()));

    let out = run(&key, &seen, 7);

    assert_eq!(
        out.status.code(),
        Some(7),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(value(&key, NAME), "absent");
    assert_eq!(value(&key, "other.exe"), "String=--other");
    let _ = std::fs::remove_file(seen);
}

#[test]
fn a_command_that_cannot_start_still_restores_and_fails() {
    let scratch = Scratch::new("nostart");
    let key = scratch.policy();
    ps_ok(&format!(
        "New-Item -Path '{key}' -Force | Out-Null; \
         New-ItemProperty -Path '{key}' -Name '{NAME}' -Value '--lang=nl' -PropertyType String | Out-Null"
    ));

    let out = with_policy(&key, "no-such-command-tasqx");

    assert!(!out.status.success());
    assert_eq!(value(&key, NAME), "String=--lang=nl");
}
