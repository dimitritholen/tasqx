use std::io;
use std::os::unix::process::CommandExt;
use std::process::Command;

/// This process as the parent of every orphan below it.
pub(crate) struct Family;

impl Family {
    pub(crate) fn new() -> Family {
        // SAFETY: sets a flag of this process and touches no memory.
        unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1) };
        Family
    }

    /// Runs the tests and returns their exit code, 128 and the signal's number
    /// when a signal ended them. Reaps orphans on the way: a test that waits for
    /// a grandchild to be gone would see a zombie as alive.
    pub(crate) fn run(&self, tests: &mut Command) -> io::Result<i32> {
        die_with_parent(tests);
        let pid = tests.spawn()?.id() as i32;
        loop {
            let mut status = 0;
            // SAFETY: `status` is a live, writable int for the call.
            let ended = unsafe { libc::waitpid(-1, &mut status, 0) };
            if ended == -1 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                return Ok(1);
            }
            if ended == pid {
                return Ok(match libc::WIFSIGNALED(status) {
                    true => 128 + libc::WTERMSIG(status),
                    false => libc::WEXITSTATUS(status),
                });
            }
        }
    }

    /// Ends every process of the run that is still there, and names them. The
    /// children of a process that ends become this one's, so it goes on until
    /// there are none.
    pub(crate) fn stop_the_rest(self) -> Vec<String> {
        let mut stopped = Vec::new();
        loop {
            let children = children();
            if children.is_empty() {
                return stopped;
            }
            stopped.extend(children.into_iter().filter_map(end));
        }
    }
}

/// Ends the child `pid` and names it, or `None` when it had ended already.
fn end(pid: i32) -> Option<String> {
    // SAFETY: every call takes a child's pid, which stays that child's until it
    // is waited for; a null status is allowed.
    unsafe {
        if libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG) != 0 {
            return None;
        }
        let name = name(pid);
        libc::kill(pid, libc::SIGKILL);
        libc::waitpid(pid, std::ptr::null_mut(), 0);
        Some(name)
    }
}

/// The direct children of this process, which has one thread.
fn children() -> Vec<i32> {
    let list = format!("/proc/self/task/{}/children", std::process::id());
    std::fs::read_to_string(list)
        .unwrap_or_default()
        .split_whitespace()
        .filter_map(|pid| pid.parse().ok())
        .collect()
}

fn name(pid: i32) -> String {
    let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
    format!("{} ({pid})", name.trim())
}

/// Ends the tests when this process is killed.
fn die_with_parent(tests: &mut Command) {
    let parent = std::process::id() as i32;
    // SAFETY: prctl, getppid and _exit are async-signal-safe, and the closure
    // allocates nothing.
    unsafe {
        tests.pre_exec(move || {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            // The parent may have died before the request was made.
            if libc::getppid() != parent {
                libc::_exit(1);
            }
            Ok(())
        });
    }
}
