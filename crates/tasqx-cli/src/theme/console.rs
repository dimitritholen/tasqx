//! What the console behind a stream takes: VT escapes and 24-bit colour.

use std::io::IsTerminal;

use crate::theme::caps::build_draws_rgb;

/// Whether VT processing is available for the stream we are about to write to.
///
/// On Windows the console needs VT explicitly enabled for ANSI to work, and
/// [`enable_vt`] asks the CONSOLE behind THIS stream's handle for it. A pipe is
/// not a console: `GetConsoleMode` fails on every redirected handle, and the
/// fallback that failure triggers — 16 colours and ASCII, or `Caps::PLAIN`
/// outright under `NO_COLOR` — describes a real pre-VT `cmd.exe`, not whatever
/// is reading the other end of a pipe. So the probe may only VETO for a stream
/// that IS a console. A forced pipe keeps the modern profile, which is what
/// forcing means (D76) and what Linux and macOS already did, `enable_vt` being
/// hardcoded true there.
///
/// Both halves of that sentence have to hold for it to mean anything: the
/// caller must pass the handle of the very stream whose `is_terminal()` it
/// passed, or the probe vetoes for a console that was never asked about.
pub(super) fn vt_for(stream_is_terminal: bool, probe: impl FnOnce() -> bool) -> bool {
    if !stream_is_terminal {
        return true;
    }
    probe()
}

/// `GetStdHandle` ids, named in portable code rather than inside the
/// `cfg(windows)` module: the mapping is the half that was wrong — stderr's
/// capability read off stdout's console — and out here it can be tested on
/// every platform instead of only the one that breaks.
pub(super) const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5; // (DWORD)-11

pub(super) const STD_ERROR_HANDLE: u32 = 0xFFFF_FFF4; // (DWORD)-12

#[cfg(windows)]
pub(super) fn enable_vt(handle: u32) -> bool {
    winvt::enable(handle)
}

#[cfg(not(windows))]
pub(super) fn enable_vt(_handle: u32) -> bool {
    true
}

/// Whether stdout takes cursor movement and erases, not only the colour codes
/// `Caps::ansi` promises: a legacy Windows console is given those and shows
/// everything else as text. For a screen that writes its own escapes (`watch`).
pub(crate) fn stdout_takes_vt() -> bool {
    vt_for(std::io::stdout().is_terminal(), || {
        enable_vt(STD_OUTPUT_HANDLE)
    })
}

/// Whether there is a Windows console here that draws 24-bit colour.
pub(super) fn console_draws_rgb() -> bool {
    windows_version().is_some_and(|(major, build)| build_draws_rgb(major, build))
}

/// Windows' `(major, build)`, or `None` on another platform.
#[cfg(windows)]
fn windows_version() -> Option<(u32, u32)> {
    winvt::version()
}

#[cfg(not(windows))]
fn windows_version() -> Option<(u32, u32)> {
    None
}

#[cfg(windows)]
mod winvt {
    use core::ffi::c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetStdHandle(n: u32) -> *mut c_void;
        fn GetConsoleMode(h: *mut c_void, mode: *mut u32) -> i32;
        fn SetConsoleMode(h: *mut c_void, mode: u32) -> i32;
    }

    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(info: *mut OsVersionInfo) -> i32;
    }

    /// `OSVERSIONINFOW`.
    #[repr(C)]
    struct OsVersionInfo {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        service_pack: [u16; 128],
    }

    const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;
    const INVALID_HANDLE: isize = -1;

    /// Windows' `(major, build)`. `RtlGetVersion` rather than `GetVersionEx`,
    /// which answers 6.2 to a program without a compatibility manifest.
    pub fn version() -> Option<(u32, u32)> {
        let mut info = OsVersionInfo {
            size: core::mem::size_of::<OsVersionInfo>() as u32,
            major: 0,
            minor: 0,
            build: 0,
            platform: 0,
            service_pack: [0; 128],
        };
        // SAFETY: `info` is a live OSVERSIONINFOW with its size filled in.
        (unsafe { RtlGetVersion(&mut info) } == 0).then_some((info.major, info.build))
    }

    /// Try to turn on VT processing for the stream `handle` names. Returns true
    /// if VT is (now) on, false on a legacy console that refuses it.
    ///
    /// The handle is the caller's, not a constant here: VT is a per-handle mode,
    /// so answering for stdout when asked about stderr is a wrong answer, not a
    /// close one.
    pub fn enable(handle: u32) -> bool {
        unsafe {
            let h = GetStdHandle(handle);
            if h.is_null() || h as isize == INVALID_HANDLE {
                return false;
            }
            let mut mode: u32 = 0;
            if GetConsoleMode(h, &mut mode) == 0 {
                // Not a real console (e.g. redirected) — caller's is_tty guards this.
                return false;
            }
            if mode & ENABLE_VIRTUAL_TERMINAL_PROCESSING != 0 {
                return true;
            }
            SetConsoleMode(h, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
        }
    }
}

#[cfg(test)]
mod tests;
