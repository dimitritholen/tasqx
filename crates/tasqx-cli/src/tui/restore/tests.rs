//! The terminal comes back on every way out, once.

use super::*;

/// `IN_RAW_MODE` is a process-global, so the two tests that drive it have to
/// be serialised or cargo's parallel test threads interleave one test's
/// arming with the other's assertion. Same reason `config/file.rs` takes an
/// explicit directory instead of setting `$TASQX_CONFIG_DIR`.
static RAW_FLAG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The bytes that give the user their shell back. Pinned literally because
/// the failure — no cursor, no echo — is invisible to CI and only ever
/// discovered by a person whose terminal is already ruined.
#[test]
fn the_restore_sequence_leaves_the_alt_screen_and_shows_the_cursor() {
    let mut buf: Vec<u8> = Vec::new();
    write_restore(&mut buf).unwrap();
    let s = String::from_utf8(buf).unwrap();
    assert!(
        s.contains("\x1b[?1049l"),
        "must leave the alternate screen: {s:?}"
    );
    assert!(s.contains("\x1b[?25h"), "must show the cursor again: {s:?}");
}

/// Exactly one restore. The hook fires first, then unwinding drops the
/// guard; if both emitted the sequence the second `\x1b[?1049l` would land
/// on a terminal already back on the normal screen and eat the scrollback.
#[test]
fn the_restore_runs_once_even_when_two_paths_claim_it() {
    let flag = AtomicBool::new(true);
    let mut first: Vec<u8> = Vec::new();
    let mut second: Vec<u8> = Vec::new();

    assert!(
        restore_once(&flag, &mut first),
        "the first claim does the work"
    );
    assert!(
        !restore_once(&flag, &mut second),
        "the second claim is a no-op"
    );
    assert!(!first.is_empty());
    assert!(
        second.is_empty(),
        "a second restore must emit nothing: {second:?}"
    );
}

/// A guard that never armed must not emit anything. Restoring a terminal
/// that was never put into the alt screen writes `\x1b[?1049l` to whatever
/// stdout happens to be — including a pipe.
#[test]
fn a_guard_over_an_unarmed_terminal_writes_nothing() {
    let _lock = RAW_FLAG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    IN_RAW_MODE.store(false, Ordering::SeqCst);
    let mut sink: Vec<u8> = Vec::new();
    drop(Restore::new(&mut sink, false));
    assert!(sink.is_empty(), "unarmed guard emitted {sink:?}");
}

/// The classic way a TUI ruins someone's day: a panic inside the alt screen
/// with raw mode on. `Drop` runs while the panic unwinds, so the guard is
/// what covers the panic path (the hook covers *ordering* against the panic
/// message, which `set_hook` being process-global keeps out of this test —
/// its body is `restore_once`, covered above).
///
/// Serialised against the other `IN_RAW_MODE` test by `RAW_FLAG_LOCK`,
/// because the flag is a process-global that cargo's parallel test threads
/// would otherwise interleave. `catch_unwind` stops the unwind inside the
/// closure, so this frame never unwinds and the lock is never poisoned.
#[test]
fn a_panic_inside_the_alt_screen_still_restores_the_terminal() {
    let _lock = RAW_FLAG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // A writer the panicking scope can own and the test can read after.
    let sink = std::sync::Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
    struct Shared(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
    impl Write for Shared {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    IN_RAW_MODE.store(true, Ordering::SeqCst);
    let inner = sink.clone();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _guard = Restore::new(Shared(inner), false);
        panic!("render blew up");
    }));

    assert!(
        result.is_err(),
        "the panic must still propagate, not be swallowed"
    );
    let out = String::from_utf8(sink.lock().unwrap().clone()).unwrap();
    assert!(
        out.contains("\x1b[?1049l") && out.contains("\x1b[?25h"),
        "the terminal was not restored while unwinding: {out:?}"
    );
    assert!(
        !IN_RAW_MODE.load(Ordering::SeqCst),
        "the flag must be cleared by the restore"
    );
}

/// The gap D26's "On terminal safety" note left open on purpose: a panic
/// and the three key-driven exits (`q`, `esc`, `ctrl-c`) are covered, but
/// nothing reached the restore path when the process was asked to
/// terminate from *outside* it — a real SIGTERM, SIGHUP or SIGQUIT sent by
/// `kill`, `timeout`'s deadline, or a supervisor stop.
///
/// Driven with `SIGUSR1` rather than one of the three production signals,
/// so the test binary survives the assertion instead of dying with it —
/// `install_signal_teardown` itself, which really does end the process via
/// `emulate_default_handler`, is exercised only by construction, the same
/// way `install_panic_hook`'s `set_hook` call is (see its doc comment).
/// `spawn_signal_listener` is the real `signal_hook` wiring in both cases;
/// only the signal and the final disposition differ.
#[cfg(unix)]
#[test]
fn a_real_signal_reaches_the_restore_before_the_process_would_die() {
    let _lock = RAW_FLAG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    IN_RAW_MODE.store(true, Ordering::SeqCst);

    let sink: std::sync::Arc<std::sync::Mutex<Vec<u8>>> = Default::default();
    let disabled = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (tx, rx) = std::sync::mpsc::channel();

    let sink2 = sink.clone();
    let disabled2 = disabled.clone();
    let installed = spawn_signal_listener(&[signal_hook::consts::SIGUSR1], move |sig| {
        let mut w = sink2.lock().unwrap_or_else(|e| e.into_inner());
        restore_terminal(&IN_RAW_MODE, &mut *w, || {
            disabled2.fetch_add(1, Ordering::SeqCst);
        });
        let _ = tx.send(sig);
    });
    assert!(
        installed,
        "SIGUSR1 registration must succeed on a real unix process"
    );

    signal_hook::low_level::raise(signal_hook::consts::SIGUSR1)
        .expect("raising a signal against our own process must succeed");

    let seen = rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("the listener thread must receive the signal and call back");
    assert_eq!(seen, signal_hook::consts::SIGUSR1);

    let out = String::from_utf8(sink.lock().unwrap_or_else(|e| e.into_inner()).clone())
        .expect("restore bytes are valid UTF-8");
    assert!(
        out.contains("\x1b[?1049l") && out.contains("\x1b[?25h"),
        "a signal delivered from outside the process must still restore \
             the terminal: {out:?}"
    );
    assert_eq!(
        disabled.load(Ordering::SeqCst),
        1,
        "the signal path must take the console out of raw mode too, not \
             just emit the escape sequences"
    );
    assert!(
        !IN_RAW_MODE.load(Ordering::SeqCst),
        "the flag must be cleared by the restore"
    );
}

/// The half of the restore no escape sequence can do. `\x1b[?1049l` leaves
/// the alt screen and `\x1b[?25h` shows the cursor, but raw mode is a
/// termios (or Windows console-mode) setting, and process exit does not put
/// it back — so the hook has to call `disable_raw_mode` itself.
///
/// It used to not: the hook discarded `restore_once`'s answer, and because
/// Rust runs the hook *before* unwinding, the hook won the latch and the
/// guard's `Drop` then short-circuited on `restore_once(..) && self.raw`.
/// Nothing anywhere called `disable_raw_mode`, and `tasqx config edit`
/// panicking left the user in the shell DESIGN.md D26 names: no echo, no
/// line editing, Ctrl-C dead.
///
/// The console step is injected because a test process has no console to put
/// into raw mode — the same seam `is_interactive_with` uses for the stream
/// facts, for the same reason.
#[test]
fn the_panic_hook_takes_the_console_out_of_raw_mode() {
    let _lock = RAW_FLAG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    IN_RAW_MODE.store(true, Ordering::SeqCst);
    let disabled = std::cell::Cell::new(0usize);
    let mut sink: Vec<u8> = Vec::new();

    assert!(
        panic_restore(&mut sink, || disabled.set(disabled.get() + 1)),
        "the hook is the first claim on an armed terminal"
    );
    assert_eq!(
        disabled.get(),
        1,
        "the hook left the console in raw mode; escape codes cannot undo termios"
    );
    assert!(
        String::from_utf8(sink).unwrap().contains("\x1b[?1049l"),
        "the hook must also leave the alternate screen"
    );
    assert!(
        !IN_RAW_MODE.load(Ordering::SeqCst),
        "the hook must consume the latch so the guard does not restore twice"
    );
}

/// The loser of the latch must not touch the console mode. The hook is
/// process-global: it fires for every panic, including ones raised long
/// after `with_terminal` returned. Calling `disable_raw_mode` there would
/// reach for a console this process is no longer driving.
#[test]
fn a_lost_restore_latch_leaves_the_console_mode_alone() {
    let flag = AtomicBool::new(false);
    let disabled = std::cell::Cell::new(0usize);
    let mut sink: Vec<u8> = Vec::new();

    let claimed = restore_terminal(&flag, &mut sink, || disabled.set(disabled.get() + 1));
    assert!(!claimed, "an unarmed restore must not claim the terminal");
    assert_eq!(
        disabled.get(),
        0,
        "an unarmed restore must not disable raw mode"
    );
    assert!(sink.is_empty(), "an unarmed restore emitted {sink:?}");
}
