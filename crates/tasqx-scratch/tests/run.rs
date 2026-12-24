//! A test binary leaves nothing in the temp folder, however it ends.
//!
//! Each test runs this same binary again, as a run of its own in an empty temp
//! folder, with one of the ignored tests at the end of this file as its only
//! test.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// A run of the ignored test `role`, with `base` as its temp folder.
fn run_of(role: &str, base: &Path) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", role, "--ignored", "--nocapture"])
        .env_remove("TASQX_TEST_SCRATCH")
        .env_remove(tasqx_scratch::KEEP);
    for temp in ["TMPDIR", "TEMP", "TMP"] {
        command.env(temp, base);
    }
    command
}

fn left_in(base: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(base).unwrap();
    entries.map(|e| e.unwrap().path()).collect()
}

fn assert_empty(base: &Path) {
    let left = left_in(base);
    assert!(left.is_empty(), "left behind: {left:?}");
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn a_run_that_passes_leaves_nothing() {
    let base = tasqx_scratch::dir("run-passes");
    let out = run_of("passes", &base).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"));
    assert_empty(&base);
}

#[test]
fn a_run_with_a_failed_test_leaves_nothing_and_still_fails() {
    let base = tasqx_scratch::dir("run-fails");
    let out = run_of("fails", &base).output().unwrap();
    assert_eq!(out.status.code(), Some(101), "{}", stderr(&out));
    assert_empty(&base);
}

#[test]
fn a_run_that_aborts_leaves_nothing_and_still_fails() {
    let base = tasqx_scratch::dir("run-aborts");
    let out = run_of("aborts", &base).output().unwrap();
    assert!(!out.status.success());
    assert_empty(&base);
}

/// Windows refuses to remove a folder with an open file in it, so the process
/// has to be gone first.
#[cfg(any(windows, target_os = "linux"))]
#[test]
fn a_process_the_tests_forgot_is_stopped_and_named() {
    let base = tasqx_scratch::dir("run-forgets");
    let out = run_of("forgets_a_child", &base).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert!(stderr(&out).contains("which outlived the tests"));
    assert_empty(&base);
}

#[test]
fn a_failed_run_is_kept_on_request_and_a_passed_one_is_not() {
    let base = tasqx_scratch::dir("run-kept");
    for (role, kept) in [("passes", 0), ("fails", 1)] {
        let out = run_of(role, &base)
            .env(tasqx_scratch::KEEP, "1")
            .output()
            .unwrap();
        assert_eq!(left_in(&base).len(), kept, "{role}: {}", stderr(&out));
    }
    let run = left_in(&base).remove(0);
    let folder = left_in(&run).remove(0);
    assert!(folder.join("file").is_file());
}

/// Without a job object or a parent-death signal the tests go on after the
/// outer process is killed, and so their folder stays in use.
#[cfg(any(windows, target_os = "linux"))]
#[test]
fn the_next_run_removes_what_a_killed_one_left() {
    let base = tasqx_scratch::dir("run-killed");
    let mut killed = run_of("waits", &base)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let said = std::io::BufReader::new(killed.stdout.take().unwrap());
    std::io::BufRead::lines(said)
        .map_while(Result::ok)
        .find(|line| line.contains("waiting"))
        .expect("the run says when it is under way");
    killed.kill().unwrap();
    killed.wait().unwrap();
    let left = left_in(&base);
    assert_eq!(left.len(), 2, "a folder and its lock file: {left:?}");
    // Returns once the tests of the killed run are gone too.
    let lock = left.iter().find(|p| p.is_file()).unwrap();
    File::open(lock).unwrap().lock().unwrap();

    run_of("passes", &base).output().unwrap();
    assert_empty(&base);
}

fn leave_a_file() {
    let folder = tasqx_scratch::dir("role");
    std::fs::write(folder.join("file"), "x").unwrap();
    std::fs::write(std::env::temp_dir().join("loose"), "x").unwrap();
    // As a test does that removes its folder on its last line and never gets there.
    std::mem::forget(folder);
}

#[test]
#[ignore = "a role: started by the tests above"]
fn passes() {
    leave_a_file();
}

#[test]
#[ignore = "a role: started by the tests above"]
fn fails() {
    let folder = tasqx_scratch::dir("role");
    std::fs::write(folder.join("file"), "x").unwrap();
    panic!("on purpose");
}

#[test]
#[ignore = "a role: started by the tests above"]
fn aborts() {
    leave_a_file();
    std::process::abort();
}

#[test]
#[ignore = "a role: started by the tests above"]
fn forgets_a_child() {
    let held = File::create(std::env::temp_dir().join("held")).unwrap();
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "waits", "--ignored", "--nocapture"])
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::piped())
        .stdout(held)
        .stderr(Stdio::null())
        .spawn()
        .map(|mut child| std::mem::forget(child.stdin.take()))
        .unwrap();
}

#[test]
#[ignore = "a role: started by the tests above"]
fn waits() {
    leave_a_file();
    println!("waiting");
    // Until it is killed: the other end of this pipe never writes, and the one
    // of `forgets_a_child` is closed with its process.
    let _ = std::io::stdin().read_line(&mut String::new());
    std::thread::sleep(std::time::Duration::from_secs(60));
}
