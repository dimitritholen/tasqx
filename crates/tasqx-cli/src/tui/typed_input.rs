//! Throwing away what was typed at the terminal before a question was shown.

use std::io::IsTerminal;

/// Discard the keys the terminal holds for stdin that nothing has read yet, so
/// a line read next was typed after this call. Nothing when stdin is not a
/// terminal: a pipe holds input meant to be read.
pub(crate) fn discard_typed_input() {
    if std::io::stdin().is_terminal() {
        flush();
    }
}

#[cfg(unix)]
fn flush() {
    // SAFETY: tcflush only reads its two integer arguments; fd 0 is stdin,
    // which the caller found to be a terminal, and a failure is a return code.
    unsafe {
        libc::tcflush(libc::STDIN_FILENO, libc::TCIFLUSH);
    }
}

#[cfg(windows)]
fn flush() {
    use std::os::windows::io::AsRawHandle;

    #[link(name = "kernel32")]
    extern "system" {
        fn FlushConsoleInputBuffer(handle: *mut core::ffi::c_void) -> i32;
    }
    let handle = std::io::stdin().as_raw_handle();
    // SAFETY: the handle is the process's stdin, a console as the caller
    // checked, and stays open for the call; a failure is a return code.
    unsafe {
        FlushConsoleInputBuffer(handle);
    }
}

#[cfg(not(any(unix, windows)))]
fn flush() {}
