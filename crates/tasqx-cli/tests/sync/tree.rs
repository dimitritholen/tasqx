//! What a tasqx that a test ends has started. Windows ends it too, by the job
//! object that the connector is in (`tasqx_core`'s `exec::owned`), but a moment
//! after `wait` says that tasqx itself is gone. In that moment the connector can
//! take the lock of the shared folder that the test has just freed, and die with
//! it (task #509).

use std::process::Child;

/// Each tasqx program under a process, at the moment that this was made.
/// Elsewhere than on Windows it knows of none: see `held::kill_with_connector`.
pub(crate) struct Tree {
    #[cfg(windows)]
    below: Vec<std::os::windows::io::OwnedHandle>,
}

#[cfg(not(windows))]
impl Tree {
    pub(crate) fn under(_child: &Child) -> Tree {
        Tree {}
    }

    pub(crate) fn wait_until_gone(self) {}
}

#[cfg(windows)]
impl Tree {
    /// Ask before `child` is ended: after that nothing says who was its child.
    pub(crate) fn under(child: &Child) -> Tree {
        let all = windows::processes();
        let mut under = vec![child.id()];
        let mut at = 0;
        while let Some(&parent) = under.get(at) {
            let of_it = all.iter().filter(|process| process.parent == parent);
            under.extend(of_it.map(|process| process.id));
            at += 1;
        }
        let below = under[1..].iter().filter_map(|&id| windows::open(id));
        Tree {
            below: below.collect(),
        }
    }

    pub(crate) fn wait_until_gone(self) {
        for process in self.below {
            assert!(windows::is_gone(&process), "a connector is left");
        }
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
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };

    /// Far more than a process that is being ended takes, in milliseconds.
    const AT_MOST: u32 = 30_000;

    pub(super) struct Process {
        pub(super) id: u32,
        pub(super) parent: u32,
    }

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
        let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, id) };
        // SAFETY: the handle is live, and nobody else closes it.
        (!process.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(process) })
    }

    pub(super) fn is_gone(process: &OwnedHandle) -> bool {
        // SAFETY: the handle is live and was opened with the right to wait.
        unsafe { WaitForSingleObject(process.as_raw_handle(), AT_MOST) == WAIT_OBJECT_0 }
    }
}
