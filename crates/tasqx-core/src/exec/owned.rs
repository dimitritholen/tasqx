//! A child that does not outlive the process that started it (D337).
//!
//! A connector writes its settings and its remote on its own; one left running
//! after tasqx died, and with it the store's sync lock, can write after the next
//! tasqx took that lock and finished. So the child goes when this process goes:
//!
//! * **Windows** — the child is put in a job object that kills what is in it
//!   once its last handle closes, and only this process holds that handle.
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
    let tie = Tie {
        #[cfg(windows)]
        _job: job::Job::holding(&child),
    };
    Ok((child, tie))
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
        /// A new job holding `child`, or `None` when Windows refuses one (the
        /// child then runs untied, as it did before D337).
        pub(super) fn holding(child: &Child) -> Option<Job> {
            // SAFETY: a null name and null security attributes make an unnamed
            // job whose handle is not inherited, so no child holds it open.
            let job = Job(unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) });
            if job.0.is_null() {
                return None;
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
            tied.then_some(job)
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
}
