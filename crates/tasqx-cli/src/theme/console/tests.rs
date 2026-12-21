//! Whose console a probe speaks for.

use super::*;

/// A pipe is not a legacy console, and the console probe does not speak for
/// one. `GetConsoleMode` fails on every redirected Windows handle, so
/// colour forced through a pipe — `CLICOLOR_FORCE=1 tasqx list | less -R`,
/// a CI log, and this suite's own forced fixtures — was handed `cmd.exe`'s
/// profile. The same command on Linux and macOS got the modern one, since
/// `enable_vt` is hardcoded true there, which is why only Windows went red.
#[test]
fn a_failed_console_probe_speaks_only_for_a_console() {
    // A real pre-VT console: its own answer stands, both ways.
    assert!(!vt_for(true, || false), "a console answers for itself");
    assert!(vt_for(true, || true));
    // A pipe: the probe cannot answer for it, so it does not get a veto.
    assert!(vt_for(false, || false), "a pipe is not a legacy console");
}

/// VT is a per-HANDLE mode on Windows, so "is VT on?" has no answer until
/// the stream is named — and `enable_vt` probed `STD_OUTPUT_HANDLE`
/// whatever it was asked about, while `Caps::detect_stderr` passed
/// stderr's own `is_terminal()`. On `tasqx export > slice.json` with a
/// console stderr — D126's own example — the note's capability was read
/// off the redirected stdout, and the probe vetoed for a console nobody
/// had asked about. Both callers now name their own handle; this pins that
/// those two handles are not the same one.
#[test]
fn each_stream_names_its_own_console_handle() {
    assert_eq!(STD_OUTPUT_HANDLE, -11i32 as u32, "GetStdHandle's stdout id");
    assert_eq!(STD_ERROR_HANDLE, -12i32 as u32, "GetStdHandle's stderr id");
    assert_ne!(
        STD_OUTPUT_HANDLE, STD_ERROR_HANDLE,
        "stderr's capability would be read off stdout's console"
    );
}
