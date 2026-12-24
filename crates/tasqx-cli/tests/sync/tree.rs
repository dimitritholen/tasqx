//! What a tasqx that a test ends has started. Windows ends it too, by the job
//! object that the connector is in (`tasqx_core`'s `exec::owned`), but a moment
//! after `wait` says that tasqx itself is gone. In that moment the connector can
//! take the lock of the shared folder that the test has just freed, and die with
//! it (task #509). A sync that a daemon started ends by itself when the daemon
//! is gone, and its connector with it, on Unix too.

use std::process::Child;

#[cfg(unix)]
use unix as system;
#[cfg(windows)]
use windows as system;

/// Each process under another, at the moment that this was made. On Windows only
/// the tasqx programs.
pub(crate) struct Tree {
    below: Vec<system::Handle>,
}

impl Tree {
    /// Ask before `child` is ended: after that nothing says who was its child.
    pub(crate) fn under(child: &Child) -> Tree {
        let all = system::processes();
        let mut under = vec![child.id()];
        let mut at = 0;
        while let Some(&parent) = under.get(at) {
            let of_it = all.iter().filter(|process| process.parent == parent);
            under.extend(of_it.map(|process| process.id));
            at += 1;
        }
        let below = under[1..].iter().filter_map(|&id| system::open(id));
        Tree {
            below: below.collect(),
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.below.len()
    }

    /// End each of them, and leave their parent.
    pub(crate) fn end(self) {
        assert!(!self.below.is_empty(), "nothing to end");
        self.below.iter().for_each(system::end);
    }

    pub(crate) fn wait_until_gone(self) {
        for process in self.below {
            assert!(system::is_gone(&process), "a connector is left");
        }
    }
}

struct Process {
    id: u32,
    parent: u32,
}

#[cfg(unix)]
mod unix {
    use std::process::Command;
    use std::time::{Duration, Instant};

    use super::Process;

    /// Far more than a process that is being ended takes.
    const AT_MOST: Duration = Duration::from_secs(30);

    pub(super) type Handle = libc::pid_t;

    pub(super) fn processes() -> Vec<Process> {
        let list = Command::new("ps")
            .args(["-A", "-o", "pid=,ppid="])
            .output()
            .expect("run ps");
        assert!(list.status.success(), "no list of processes");
        let list = String::from_utf8(list.stdout).expect("ps writes numbers");
        let numbers = |line: &str| {
            let mut numbers = line.split_whitespace().map(|n| n.parse().ok());
            Some(Process {
                id: numbers.next()??,
                parent: numbers.next()??,
            })
        };
        list.lines().filter_map(numbers).collect()
    }

    pub(super) fn open(id: u32) -> Option<Handle> {
        Handle::try_from(id).ok()
    }

    pub(super) fn end(&process: &Handle) {
        // SAFETY: `kill` takes two numbers and touches no memory of ours.
        unsafe { libc::kill(process, libc::SIGKILL) };
    }

    pub(super) fn is_gone(&process: &Handle) -> bool {
        let started = Instant::now();
        // SAFETY: `kill` takes two numbers and touches no memory of ours; signal
        // 0 only asks whether the process is there.
        while unsafe { libc::kill(process, 0) } == 0 {
            if started.elapsed() > AT_MOST {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        true
    }
}

#[cfg(windows)]
mod windows {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

    use windows_sys::Win32::Foundation::{INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    };

    use super::Process;

    /// Far more than a process that is being ended takes, in milliseconds.
    const AT_MOST: u32 = 30_000;

    pub(super) type Handle = OwnedHandle;

    /// Every tasqx program that runs. The number of a parent can be one that was
    /// given away since, so what is not ours is left out: nobody waits for that.
    pub(super) fn processes() -> Vec<Process> {
        // SAFETY: it takes two numbers, and its answer is checked before use.
        let list = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        assert_ne!(list, INVALID_HANDLE_VALUE, "no list of processes");
        // SAFETY: the handle is live, and nobody else closes it.
        let list = unsafe { OwnedHandle::from_raw_handle(list) };
        // SAFETY: the struct is plain data for which all zeroes is valid.
        let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = Vec::new();
        // SAFETY: the handle is live, and `entry` is writable and says its size.
        let mut is_there = unsafe { Process32FirstW(list.as_raw_handle(), &mut entry) };
        while is_there != 0 {
            if String::from_utf16_lossy(&entry.szExeFile).starts_with("tasqx") {
                found.push(Process {
                    id: entry.th32ProcessID,
                    parent: entry.th32ParentProcessID,
                });
            }
            // SAFETY: as above.
            is_there = unsafe { Process32NextW(list.as_raw_handle(), &mut entry) };
        }
        found
    }

    /// `None` for one that is gone already.
    pub(super) fn open(id: u32) -> Option<OwnedHandle> {
        // SAFETY: it takes numbers only, and its answer is checked before use.
        let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, 0, id) };
        // SAFETY: the handle is live, and nobody else closes it.
        (!process.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(process) })
    }

    pub(super) fn end(process: &OwnedHandle) {
        // SAFETY: the handle is live and was opened with the right to end it.
        unsafe { TerminateProcess(process.as_raw_handle(), 1) };
    }

    pub(super) fn is_gone(process: &OwnedHandle) -> bool {
        // SAFETY: the handle is live and was opened with the right to wait.
        unsafe { WaitForSingleObject(process.as_raw_handle(), AT_MOST) == WAIT_OBJECT_0 }
    }
}
