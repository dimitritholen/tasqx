//! `tasqx watch`: a screen on a terminal, a line per event on a pipe.

use std::io::IsTerminal;
use std::process::exit;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tasqx_core::daemon;

use crate::backend::resolve_socket;
use crate::theme::Ctx;
use crate::{clock, emit_open, render};

use super::watch;
use super::watch::terminal::{Leave, Terminal};
use super::watch_connection::{watch_feed, watch_first, watch_reconnect};

/// How often `watch` on a terminal reads the queue again without a push: what
/// a filter and the urgency order say moves with the clock (`due.before:tomorrow`
/// over midnight), and the daemon pushes only what somebody changed.
pub(super) const WATCH_REFRESH: Duration = Duration::from_secs(60);

/// Whether `watch` draws a screen, or streams lines. A legacy Windows console
/// gets colour codes from every command (`Caps::ansi`) whether or not it took
/// VT; a screen drawn there would be a page of escapes, so it asks for `vt`
/// itself.
pub(super) fn watch_draws(stdout_tty: bool, ansi: bool, vt: impl FnOnce() -> bool) -> bool {
    stdout_tty && ansi && vt()
}

/// `tasqx watch [filter]`: subscribe to a daemon and re-render on every push.
/// On a terminal it draws into the alternate screen, laid out for the window
/// as it is at each frame (D321) and bounded to what it can show: the top of
/// the `-urgency`-sorted list, never whatever tail a too-tall frame happened
/// to leave behind once it scrolled (#206). On a pipe, or a terminal that
/// takes no escapes, it streams one line per event (DESIGN.md §6a). It never
/// auto-spawns a daemon; it hints instead on the very first connect. Once
/// subscribed, a connection that later dies (daemon restart, crash,
/// idle-timeout exit) is retried with backoff rather than ending the session
/// (#236.5), and the last frame stays on screen saying so.
pub(crate) fn run_watch(socket_flag: Option<&str>, no_daemon: bool, filter: &[String], ctx: &Ctx) {
    // Before the `--no-daemon` refusal below, because this is the more specific
    // answer: `watch` is the one command that CANNOT run in-process, so a pin
    // has nowhere to go here (D149). Its whole job is to re-render as a daemon's
    // clock moves, which is the opposite of a frozen one.
    clock::refuse_to_serve_a_pin();
    if no_daemon {
        eprintln!("tasqx watch: --no-daemon is set, but watch requires a running daemon");
        exit(1);
    }
    let socket = resolve_socket(socket_flag);
    let mut conn = match daemon::try_connect(&socket) {
        Some(c) => c,
        None => {
            eprintln!("tasqx watch: no daemon reachable at {socket}");
            eprintln!("hint: start one with `tasqx daemon` (add `--socket {socket}` to match)");
            exit(1);
        }
    };
    if let Err(e) = conn.subscribe() {
        eprintln!("tasqx watch: subscribe failed: {e}");
        exit(1);
    }

    // `from_argv`, not `join(" ")` — see `run_list`. `watch` re-sends this
    // string on every event, so a mis-split here would be wrong forever.
    let filter_str = if filter.is_empty() {
        "@working".to_string()
    } else {
        tasqx_core::filter::from_argv(filter)
    };

    // #206: both halves return instead of calling `exit`, so the terminal is
    // given back before the error is printed and the process ends. `exit`
    // runs no destructors, and a message printed inside the alternate screen
    // goes away with it.
    let done = if watch_draws(
        std::io::stdout().is_terminal(),
        ctx.caps.ansi,
        crate::theme::stdout_takes_vt,
    ) {
        watch_screen(conn, &socket, &filter_str, ctx)
    } else {
        watch_stream(conn, &socket, &filter_str, ctx)
    };
    match done {
        Ok(()) => exit(0),
        Err(e) => {
            eprintln!("tasqx watch: {e}");
            exit(1);
        }
    }
}

/// `watch` on a terminal: a thread owns the connection and hands over each
/// answer, and this one draws. Reading a push blocks, and a window changes
/// size without one (task #32).
///
/// Everything written goes through one [`Terminal`], and so does every way
/// out: a return drops [`Leave`], and the interrupt and the panic hook take
/// the screen back through it too. All three are in place before the first
/// byte is written. There is no raw mode: `watch` reads nothing from stdin,
/// and raw mode would only turn off the interrupt that ends it.
fn watch_screen(conn: daemon::Conn, socket: &str, filter: &str, ctx: &Ctx) -> Result<(), String> {
    let term = Terminal::new(std::io::stdout());
    let _leave = Leave(term.clone());
    // Before the first read as well, so an interrupt during it is the same
    // clean stop. Best-effort: with a handler already installed (nothing else
    // in this process sets one before `watch` runs), Ctrl-C falls back to the
    // OS default.
    let stop = term.clone();
    let _ = ctrlc::set_handler(move || stop.leave_and(|| exit(0)));
    let (hook, prev) = (term.clone(), std::panic::take_hook());
    std::panic::set_hook(Box::new(move |info| {
        hook.leave_in_panic();
        prev(info);
    }));

    // Read before the alternate screen opens, so a filter the daemon refuses
    // is answered on the screen the command was typed on.
    let (conn, result) = watch_first(conn, filter)?.unzip();
    let view = watch::View {
        filter: filter.to_string(),
        read: result.is_some().then(clock::now),
        lost: result.is_none(),
        result: result.unwrap_or(Value::Null),
        dropped: 0,
        told: false,
    };
    term.enter()
        .map_err(|e| format!("could not enter the alternate screen: {e}"))?;
    let (tx, rx) = std::sync::mpsc::channel();
    {
        let (socket, filter) = (socket.to_string(), filter.to_string());
        std::thread::spawn(move || watch_feed(conn, &socket, &filter, WATCH_REFRESH, &tx));
    }
    // Set by the terminal's own notice of a new size, where there is one: a
    // window that came back to the size it had between two looks is told apart
    // from one that never moved.
    let moved = Arc::new(AtomicBool::new(false));
    #[cfg(unix)]
    let _ = signal_hook::flag::register(signal_hook::consts::SIGWINCH, Arc::clone(&moved));
    // A terminal that will not say its size keeps the last one it said.
    let mut last = (80, 24);
    let look = move || {
        let moved = moved.swap(false, Ordering::SeqCst);
        last = ratatui::crossterm::terminal::size().unwrap_or(last);
        (last, moved)
    };
    watch::follow(ctx, view, &rx, look, clock::now, |f| term.draw(f))
}

/// `watch` through a pipe: the table once, then one line per event.
fn watch_stream(conn: daemon::Conn, socket: &str, filter: &str, ctx: &Ctx) -> Result<(), String> {
    // As `list` prints it. `false` when the reader closed the pipe.
    let table = |result: &Value| emit_open(&render::task_table(ctx, result, clock::now()));
    let mut conn = match watch_first(conn, filter)? {
        Some((_, result)) if !table(&result) => return Ok(()),
        first => first.map(|(conn, _)| conn),
    };
    loop {
        let Some(live) = conn.as_mut() else {
            eprintln!("tasqx watch: connection lost; reconnecting…");
            let (fresh, result) = watch_reconnect(socket, filter, |delay| {
                eprintln!(
                    "tasqx watch: daemon unreachable at {socket}; reconnecting in {:.1}s…",
                    delay.as_secs_f64()
                );
                std::thread::sleep(delay);
            })?;
            eprintln!("tasqx watch: reconnected to {socket}");
            // The working set may have moved while disconnected; the whole
            // table again is the only way to know it is current.
            if !table(&result) {
                return Ok(());
            }
            conn = Some(fresh);
            continue;
        };
        match live.next_frame() {
            Ok(Some(daemon::Frame::Event(evt))) => {
                let data = evt.get("data").cloned().unwrap_or(Value::Null);
                if !emit_open(&format!("{}\n", watch_stream_line(&data))) {
                    // `watch | head`: the reader left, so the stream is
                    // over — cleanly, not as a BrokenPipe panic.
                    return Ok(());
                }
            }
            // A stray response (none expected here) is harmless; ignore it.
            Ok(Some(daemon::Frame::Response(_))) => {}
            Ok(None) | Err(_) => conn = None,
        }
    }
}

/// One non-TTY `watch` line per push: `op=` plus whichever attribution fields
/// the frame carries.
///
/// `dropped` is the load-bearing one (#249): the daemon computes exactly how
/// many events a congested subscriber lost and puts the count *in* the gap
/// frame, because — `daemon/hub.rs`'s own words — a silent drop leaves "nothing in
/// the stream to attribute the difference to". This renderer used to read
/// `op` and `short_id` and nothing else, so the attribution died at the last
/// hop: a script tallying the stream learned it lost events and could not
/// learn how many, while the number existed, was computed, was sent, and was
/// logged on the far side of the socket.
pub(crate) fn watch_stream_line(data: &Value) -> String {
    let op = data.get("op").and_then(Value::as_str).unwrap_or("change");
    let mut line = format!("task.changed op={op}");
    if let Some(s) = data.get("short_id").and_then(Value::as_i64) {
        line.push_str(&format!(" short_id={s}"));
    }
    if let Some(d) = data.get("dropped").and_then(Value::as_i64) {
        line.push_str(&format!(" dropped={d}"));
    }
    line
}
