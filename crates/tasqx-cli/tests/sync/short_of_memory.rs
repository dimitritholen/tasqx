//! A sync and a setup that Windows gives too little memory to open a snapshot (task #652).
#![cfg(windows)]

use std::io::Write;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
};

use crate::world::{Machine, World};

/// Enough for tasqx and its connector, and half of what a snapshot takes.
const TOO_LITTLE: usize = 32 << 20;

/// Limit `child`, and each process it starts, to [`TOO_LITTLE`].
fn limit(child: &Child) {
    // SAFETY: a null name and null security attributes make an unnamed job. The
    // struct is plain data for which all zeroes is valid, it outlives the call
    // that gets its size, and both handles are live. The limit stays on the
    // processes in the job after its handle is closed.
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        assert!(!job.is_null(), "{}", std::io::Error::last_os_error());
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_PROCESS_MEMORY;
        info.ProcessMemoryLimit = TOO_LITTLE;
        let is_limited = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            std::mem::size_of_val(&info) as u32,
        ) != 0
            && AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE) != 0;
        assert!(is_limited, "{}", std::io::Error::last_os_error());
        CloseHandle(job);
    }
}

/// What `args` say with too little memory, and their exit code.
fn with_too_little(m: &Machine, args: &[&str]) -> (Option<i32>, String) {
    let tasqx = m.cmd(args);
    let words = std::iter::once(tasqx.get_program()).chain(tasqx.get_args());
    let line: Vec<String> = words.map(|w| format!("\"{}\"", w.display())).collect();
    // A shell that waits for a line, so that the limit is there before tasqx is.
    let mut shell = Command::new("cmd");
    shell.raw_arg(format!("/d /s /c \"set /p go= & {}\"", line.join(" ")));
    for (name, value) in tasqx.get_envs() {
        match value {
            Some(value) => shell.env(name, value),
            None => shell.env_remove(name),
        };
    }
    shell.stdin(Stdio::piped());
    shell.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = shell.spawn().expect("spawn cmd");
    limit(&child);
    let mut stdin = child.stdin.take().expect("its stdin");
    stdin.write_all(b"\r\n").expect("let it go on");
    drop(stdin);
    let out = child.wait_with_output().expect("its answer");
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    (out.status.code(), said)
}

/// The snapshot and the passphrase are right, so neither is blamed, and it is
/// no error that waits for a person: exit 1, which an automatic sync tries again.
#[test]
fn a_snapshot_that_no_memory_was_left_for_is_not_called_wrong() {
    let world = World::new("short-of-memory");
    let (a, b) = (world.machine("a"), world.machine("b"));
    a.set_up();
    b.set_up();
    a.ok(&["add", "Renew the passport"]);
    a.ok(&["sync"]);

    let (code, said) = with_too_little(&b, &["sync"]);
    assert!(said.contains("not enough free memory"), "{said}");
    assert!(said.contains("nothing it holds was merged"), "{said}");
    assert!(!said.contains("passphrase"), "{said}");
    assert_eq!(code, Some(1), "{said}");

    let got = b.json(&["sync"]);
    assert_eq!(got["tasks_new"], 1, "{got}");
}

/// A setup tries the passphrase on the copy that is there (D354).
#[test]
fn a_setup_without_the_memory_to_try_the_passphrase_does_not_call_it_wrong() {
    let world = World::new("short-of-memory-setup");
    let (a, b) = (world.machine("a"), world.machine("b"));
    a.set_up();
    a.ok(&["add", "Renew the passport"]);
    a.ok(&["sync"]);

    let path = format!("path={}", world.remote().display());
    let (code, said) = with_too_little(&b, &["sync", "setup", "dir", "--set", &path]);
    assert!(said.contains("not enough free memory"), "{said}");
    assert!(!said.contains("is not the one"), "{said}");
    assert_ne!(code, Some(0), "{said}");
    assert!(!b.state_file().exists(), "nothing was set up");
}
