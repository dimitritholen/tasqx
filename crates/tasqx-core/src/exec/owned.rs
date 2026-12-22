//! A child that does not outlive the process that started it (D337).
//!
//! A connector writes its settings and its remote on its own; one left running
//! after tasqx died, and with it the store's sync lock, can write after the next
//! tasqx took that lock and finished. So the child goes when this process goes:
//!
//! * **Windows** — the child is put in a job object that kills what is in it
//!   once its last handle closes, and only this process holds that handle. One
//!   that cannot be put there is stopped, and the run fails (D351).
//! * **Linux** — the child asks the kernel for `SIGKILL` when the thread that
//!   started it ends; [`super::run`] waits on that same thread.
//! * **Elsewhere** (macOS) — nothing ties it; D337 records the cost.

use std::path::Path;
use std::process::{Child, Command, Stdio};

use super::ExecError;

/// What ties a running child to this process; the child is reaped first.
pub(super) struct Tie {
    #[cfg(windows)]
    _job: Option<job::Job>,
}

/// Spawn `cmd` with its three streams piped, tied to this process.
pub(super) fn spawn(cmd: &mut Command, program: &Path) -> Result<(Child, Tie), ExecError> {
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(target_os = "linux")]
    die_with_parent(cmd);
    let child = cmd.spawn().map_err(|source| ExecError::Spawn {
        program: program.to_path_buf(),
        source,
    })?;
    #[cfg(windows)]
    return tied(child, job::Job::holding, program);
    #[cfg(not(windows))]
    Ok((child, Tie {}))
}

/// `child` with the job `hold` puts it in. When that fails the child is stopped
/// and reaped: untied it could outlive this process. A child that has already
/// ended is refused a job too, and needs none; how it ended is the caller's to
/// read. Until this returns no child has its request, so none has done
/// anything.
#[cfg(windows)]
fn tied(
    mut child: Child,
    hold: impl FnOnce(&Child) -> std::io::Result<job::Job>,
    program: &Path,
) -> Result<(Child, Tie), ExecError> {
    let why = match hold(&child) {
        Ok(job) => return Ok((child, Tie { _job: Some(job) })),
        Err(why) => why,
    };
    if ends_within(&mut child, ENDING) {
        return Ok((child, Tie { _job: None }));
    }
    let _ = child.kill();
    let _ = child.wait();
    Err(ExecError::Spawn {
        program: program.to_path_buf(),
        source: std::io::Error::new(
            why.kind(),
            format!("Windows did not let tasqx tie it to itself, so it was stopped: {why}"),
        ),
    })
}

/// How long a child that was refused a job gets to end by itself: Windows
/// refuses one from the moment it starts to end, a little before it has.
#[cfg(windows)]
const ENDING: std::time::Duration = std::time::Duration::from_millis(500);

#[cfg(windows)]
fn ends_within(child: &mut Child, wait: std::time::Duration) -> bool {
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) if started.elapsed() < wait => std::thread::sleep(super::POLL),
            _ => return false,
        }
    }
}

#[cfg(target_os = "linux")]
fn die_with_parent(cmd: &mut Command) {
    use std::os::unix::process::CommandExt;
    let parent = std::process::id() as libc::pid_t;
    // SAFETY: the closure runs in the forked child before `exec` and calls only
    // `prctl`, `getppid` and `_exit`, which are async-signal-safe, and builds an
    // `io::Error` from errno, which does not allocate.
    unsafe {
        cmd.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            // The parent may have died before the request was made.
            if libc::getppid() != parent {
                libc::_exit(1);
            }
            Ok(())
        });
    }
}

#[cfg(windows)]
mod job {
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    /// A job object that kills what is in it when this handle closes.
    pub(super) struct Job(HANDLE);

    impl Job {
        /// A new job holding `child`, or why Windows refused one.
        pub(super) fn holding(child: &Child) -> std::io::Result<Job> {
            // SAFETY: a null name and null security attributes make an unnamed
            // job whose handle is not inherited, so no child holds it open.
            let job = Job(unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) });
            if job.0.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            // SAFETY: the struct is plain data for which all zeroes is valid.
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = std::mem::size_of_val(&info) as u32;
            // SAFETY: `job.0` is a live job handle, `info` outlives the call and
            // `size` is its size; the child's handle is live while `child` is.
            let tied = unsafe {
                SetInformationJobObject(
                    job.0,
                    JobObjectExtendedLimitInformation,
                    (&raw const info).cast(),
                    size,
                ) != 0
                    && AssignProcessToJobObject(job.0, child.as_raw_handle() as HANDLE) != 0
            };
            if tied {
                Ok(job)
            } else {
                // Read before `job` is dropped, which makes a call of its own.
                Err(std::io::Error::last_os_error())
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: the handle is this struct's own and closed only here.
            unsafe { CloseHandle(self.0) };
        }
    }
}

#[cfg(all(test, any(windows, target_os = "linux")))]
mod tests {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    const ROLE: &str = "TASQX_EXEC_OWNED_ROLE";
    const DIR: &str = "TASQX_EXEC_OWNED_DIR";
    const NAME: &str = "exec::owned::tests::a_child_dies_with_the_process_that_ran_it";

    /// This test binary running only this test, as `role`.
    fn this_test(role: &str, dir: &Path) -> Command {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args([NAME, "--exact", "--nocapture", "--test-threads=1"])
            .env(ROLE, role)
            .env(DIR, dir);
        cmd
    }

    /// The child says it started, and later that it is still there; the
    /// parent runs it through [`super::super::run`] and waits.
    fn play(role: &str, dir: &Path) {
        if role == "child" {
            std::fs::write(dir.join("started"), "").unwrap();
            std::thread::sleep(Duration::from_secs(3));
            std::fs::write(dir.join("survived"), "").unwrap();
        } else {
            let limits = super::super::Limits {
                timeout: Duration::from_secs(60),
                ..Default::default()
            };
            let _ = super::super::run(&mut this_test("child", dir), b"", &limits);
        }
    }

    #[test]
    fn a_child_dies_with_the_process_that_ran_it() {
        if let (Ok(role), Some(dir)) = (std::env::var(ROLE), std::env::var_os(DIR)) {
            return play(&role, &PathBuf::from(dir));
        }
        let dir = std::env::temp_dir().join(format!("tasqx-exec-owned-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut parent = this_test("parent", &dir);
        let mut parent = parent.stdout(Stdio::null()).spawn().unwrap();
        let started = Instant::now();
        while !dir.join("started").exists() {
            assert!(started.elapsed() < Duration::from_secs(30), "no child");
            std::thread::sleep(Duration::from_millis(20));
        }
        parent.kill().unwrap();
        parent.wait().unwrap();
        std::thread::sleep(Duration::from_secs(5));
        assert!(
            !dir.join("survived").exists(),
            "the child outlived the process that ran it"
        );
    }

    /// `cmd` started with its request pipe open, as [`super::spawn`] does.
    #[cfg(windows)]
    fn started(cmd: &mut Command) -> std::process::Child {
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped());
        cmd.spawn().unwrap()
    }

    /// Task #250: it was returned as if it had been tied.
    #[cfg(windows)]
    #[test]
    fn a_child_that_cannot_be_tied_is_stopped_and_the_run_fails() {
        // Runs for half a minute and reads nothing, so only a kill ends it now.
        let ping = ["-n", "30", "127.0.0.1"];
        let mut child = started(Command::new("ping.exe").args(ping));
        let begun = Instant::now();
        let mut out = child.stdout.take().unwrap();
        let refuse = |_: &_| Err(std::io::Error::from_raw_os_error(5));
        let e = super::tied(child, refuse, Path::new("connector.exe")).err();
        let said = e.expect("not run untied").to_string();
        assert!(said.starts_with("cannot run connector.exe: "), "{said}");
        assert!(said.contains("so it was stopped"), "{said}");
        // Its end of the pipe closes only when it is gone.
        std::io::Read::read_to_end(&mut out, &mut Vec::new()).unwrap();
        assert!(begun.elapsed() < Duration::from_secs(15), "it ran on");
    }

    /// Windows refuses a job to a child that has ended, whose answer still
    /// counts.
    #[cfg(windows)]
    #[test]
    fn a_child_that_ended_before_it_was_tied_is_not_an_error() {
        let mut child = started(Command::new("cmd.exe").args(["/c", "exit 7"]));
        // `wait` would close the request pipe; `try_wait` keeps it.
        while child.try_wait().unwrap().is_none() {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(super::job::Job::holding(&child).is_err(), "no longer so");
        let (mut child, _tie) =
            super::tied(child, super::job::Job::holding, Path::new("cmd.exe")).unwrap();
        assert_eq!(child.wait().unwrap().code(), Some(7));
    }
}
