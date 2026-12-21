//! The serving surfaces: `tasqx daemon`, `watch`'s subscribe-and-repaint
//! loop, the `api` stdio one-shot, and the MCP stdio server with its panic
//! containment. Everything here owns stdout as a self-framed protocol or
//! never returns; the emit seam it writes through is `output`, and the Exit
//! terminal is in `entry`.

use std::io::{BufRead, IsTerminal, Read, Write};
use std::process::exit;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tasqx_core::{daemon, handle_envelope, ApiError, McpServer, Scope};

use crate::backend::{
    ambient_socket_note, api_error_from_env, daemon_retired_marker, db_path_read_only, open_engine,
    open_engine_at, resolve_socket, Backend,
};
use crate::command::McpAction;
use crate::config_cmd::{
    config_board_port, config_daemon_idle_timeout, config_detail_time_format, config_is_enabled,
    config_mcp_add_status, config_otlp_port,
};
use crate::theme::Ctx;
use crate::{clock, config, emit, emit_open, render, CmdOutcome};

mod watch;
#[cfg(test)]
mod watch_feed_tests;

use watch::terminal::{Leave, Terminal};

/// `tasqx daemon`: open one Engine and serve the local socket until Ctrl-C.
/// Diagnostics go to stderr; the socket carries the newline-delimited JSON API.
///
/// Refused outright on a pinned clock (D149): a daemon outlives the capture
/// that pinned it and would answer every later client at a frozen instant.
pub(crate) fn run_daemon(socket_flag: Option<&str>, db: Option<&str>) {
    clock::refuse_to_serve_a_pin();
    let socket = resolve_socket(socket_flag);
    let engine = match open_engine_at(db) {
        Ok(e) => e,
        Err(e) => {
            // #91: the typed code and its exit status, as `run_api` does, so
            // a supervisor tells a retryable busy store from an internal fault.
            eprintln!("tasqx daemon: {e}");
            exit(e.exit_code());
        }
    };

    // Ctrl-C (SIGINT) OR a plain `kill` (SIGTERM — what systemd `stop`,
    // `docker stop` and supervisord send) flips the shutdown flag; `serve`
    // then unwinds its accept loop and removes the Unix socket file (a no-op
    // for Windows named pipes). The `termination` feature on `ctrlc` (Cargo.toml)
    // is what makes SIGTERM reach this handler on Unix — without it, only
    // SIGINT did, so an operator who is not watching a terminal killed the
    // daemon silently and left a stale socket behind (#236.1).
    let shutdown = Arc::new(AtomicBool::new(false));
    {
        let sd = shutdown.clone();
        if let Err(e) = ctrlc::set_handler(move || sd.store(true, Ordering::SeqCst)) {
            eprintln!("tasqx daemon: could not install signal handler: {e}");
        }
    }

    // #17: token attribution is opt-in (DESIGN §10). When enabled, the daemon
    // spawns a third background thread that parses AI tool transcripts to
    // attribute token usage to completed tasks. Off by default.
    let tokens_enabled = config_is_enabled("tokens.enabled");

    // #18: the local OTLP receiver is opt-in (DESIGN §10). When `[otlp] enabled`,
    // the daemon binds a std TcpListener on 127.0.0.1:<port> to ingest token
    // telemetry from AI tools; off by default => no listener thread.
    let otlp_port = config_is_enabled("otlp.enabled").then(config_otlp_port);

    // D5: a daemon may self-terminate once nothing needs it. Off unless
    // `[daemon] idle_timeout` says otherwise — see `DaemonOptions::idle_timeout`
    // for why the 15 minutes D5 names is the auto-spawn default and not this
    // one. Announced on its own line only when armed, so the banner an operator
    // who never configured it sees is byte-for-byte the one they saw before.
    let idle_timeout = config_daemon_idle_timeout();

    // D74: a retirement note this daemon may have left on a previous idle exit
    // is stale the moment a daemon serves this address again — clear it before
    // any client can read yesterday's transition as today's.
    let retired_marker = daemon_retired_marker(&socket);
    if let Some(marker) = &retired_marker {
        let _ = std::fs::remove_file(marker);
    }

    // The banner — listening, D74's store line, and the idle arming — is
    // printed by `serve_with_options` itself, after the bind succeeds. It used
    // to print here, ahead of the bind, so a second daemon on a held address
    // announced `listening` and then contradicted itself (#250).
    let options = daemon::DaemonOptions {
        tokens_enabled,
        otlp_port,
        idle_timeout,
        retired_marker,
        ..Default::default()
    };
    match daemon::serve_with_options(engine, &socket, shutdown, options) {
        Ok(()) => eprintln!("tasqx daemon: stopped"),
        Err(e) => {
            eprintln!("tasqx daemon: bind/serve failed on {socket}: {e}");
            exit(1);
        }
    }
}

/// The reconnect backoff `run_watch` uses once a subscribed connection dies
/// mid-session (#236.5): starts short so a daemon restart (an upgrade, a
/// crash) is barely noticed, and caps so a pane left open for a day polls at
/// a sane rate rather than spinning.
const WATCH_RECONNECT_INITIAL_DELAY: Duration = Duration::from_millis(200);
const WATCH_RECONNECT_MAX_DELAY: Duration = Duration::from_secs(10);

/// How often `watch` on a terminal reads the queue again without a push: what
/// a filter and the urgency order say moves with the clock (`due.before:tomorrow`
/// over midnight), and the daemon pushes only what somebody changed.
const WATCH_REFRESH: Duration = Duration::from_secs(60);

/// Block until a new connection to `socket` is up, subscribed, and has
/// answered with a fresh queue, retrying with exponential backoff: the pane is
/// meant to be left open for a day, so a daemon restart, an upgrade, or
/// `daemon.idle_timeout` firing must not kill the view permanently (#236.5).
/// `wait` hears each delay and sleeps it.
///
/// One backoff covers all three steps, so a daemon that takes the subscription
/// and drops the read is retried no faster than one that is not there. The
/// caller drops its failed connection first, and each one that fails here is
/// dropped before the wait. Returns an error only when the daemon refuses the
/// question; otherwise the way out is the user asking (Ctrl-C / SIGTERM).
fn watch_reconnect(
    socket: &str,
    filter: &str,
    mut wait: impl FnMut(Duration),
) -> Result<(daemon::Conn, Value), String> {
    let mut delay = WATCH_RECONNECT_INITIAL_DELAY;
    loop {
        if let Some(mut conn) = daemon::try_connect(socket) {
            if conn.subscribe().is_ok() {
                match watch_fetch(&mut conn, filter) {
                    Ok(result) => return Ok((conn, result)),
                    Err(Fetch::Refused(e)) => return Err(e),
                    Err(Fetch::Lost) => {}
                }
            }
        }
        wait(delay);
        delay = (delay * 2).min(WATCH_RECONNECT_MAX_DELAY);
    }
}

/// The queue read for the first time over the connection `watch` opened with.
/// `None` when that connection died under it, which is then retried like any
/// later loss; an error only when the daemon refused the question.
fn watch_first(
    mut conn: daemon::Conn,
    filter: &str,
) -> Result<Option<(daemon::Conn, Value)>, String> {
    match watch_fetch(&mut conn, filter) {
        Ok(result) => Ok(Some((conn, result))),
        Err(Fetch::Refused(e)) => Err(e),
        Err(Fetch::Lost) => Ok(None),
    }
}

/// Whether `watch` draws a screen, or streams lines. A legacy Windows console
/// gets colour codes from every command (`Caps::ansi`) whether or not it took
/// VT; a screen drawn there would be a page of escapes, so it asks for `vt`
/// itself.
fn watch_draws(stdout_tty: bool, ansi: bool, vt: impl FnOnce() -> bool) -> bool {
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

/// The connection's side of [`watch_screen`]: one [`watch::Update`] per push
/// and one every `refresh`, until nobody is listening. No connection means the
/// one it had is lost, and closed: reaching the daemon again comes first.
fn watch_feed(
    mut conn: Option<daemon::Conn>,
    socket: &str,
    filter: &str,
    refresh: Duration,
    tx: &std::sync::mpsc::Sender<watch::Update>,
) {
    use watch::Update;
    let mut read = Instant::now();
    loop {
        let Some(live) = conn.as_mut() else {
            let update = match watch_reconnect(socket, filter, std::thread::sleep) {
                Ok((fresh, result)) => {
                    conn = Some(fresh);
                    read = Instant::now();
                    Update::Queue { result, dropped: 0 }
                }
                Err(e) => Update::Refused(e),
            };
            if tx.send(update).is_err() || conn.is_none() {
                return;
            }
            continue;
        };
        let update = match watch_news(live, refresh.saturating_sub(read.elapsed())) {
            News::Nothing => continue,
            News::Lost => Update::Lost,
            News::Stale { dropped } => match watch_fetch(live, filter) {
                Ok(result) => {
                    read = Instant::now();
                    Update::Queue { result, dropped }
                }
                Err(Fetch::Refused(e)) => {
                    let _ = tx.send(Update::Refused(e));
                    return;
                }
                Err(Fetch::Lost) => Update::Lost,
            },
        };
        if let Update::Lost = update {
            // Closed before the next one is opened: a daemon that stopped
            // answering still counts it against its limit.
            conn = None;
        }
        if tx.send(update).is_err() {
            return;
        }
    }
}

/// What a wait on a subscribed connection came to.
enum News {
    /// A frame that says nothing about the queue.
    Nothing,
    /// The queue must be read again: somebody changed something, `dropped` of
    /// those changes were not pushed one by one, or the clock moved on.
    Stale {
        dropped: i64,
    },
    Lost,
}

/// Wait for a push, but no longer than `limit`.
fn watch_news(conn: &mut daemon::Conn, limit: Duration) -> News {
    match conn.wait_frame(limit) {
        Ok(false) => News::Stale { dropped: 0 },
        Ok(true) => match conn.next_frame() {
            Ok(Some(daemon::Frame::Event(evt))) => News::Stale {
                dropped: evt
                    .pointer("/data/dropped")
                    .and_then(Value::as_i64)
                    .unwrap_or(0),
            },
            // A stray response (none expected here) is harmless.
            Ok(Some(daemon::Frame::Response(_))) => News::Nothing,
            Ok(None) | Err(_) => News::Lost,
        },
        Err(_) => News::Lost,
    }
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

/// Why [`watch_fetch`] has no answer.
enum Fetch {
    /// The connection died under the request; another may still answer it.
    Lost,
    /// The daemon answered, with an error: asking again changes nothing.
    Refused(String),
}

/// The queue `watch` shows, hottest first, over the socket.
fn watch_fetch(conn: &mut daemon::Conn, filter: &str) -> Result<Value, Fetch> {
    let params = json!({ "filter": filter, "sort": ["-urgency"] });
    let mut env = conn
        .request("task.list", &params)
        .map_err(|_| Fetch::Lost)?;
    if env.get("ok") != Some(&Value::Bool(true)) {
        return Err(Fetch::Refused(format!(
            "daemon error: {}",
            env.get("error").map(|e| e.to_string()).unwrap_or_default()
        )));
    }
    // Taken, not cloned: this reads the whole working set on every push.
    Ok(env
        .as_object_mut()
        .and_then(|o| o.remove("result"))
        .unwrap_or(Value::Null))
}

/// #184: probe for a live daemon on the ambient `$TASQX_SOCK` and, when one
/// answers with `$TASQX_DB` unset, print [`ambient_socket_note`] on stderr
/// before this verb opens its own in-process store. Shared by [`run_api`] and
/// [`run_mcp_serve`] — the two verbs D73 keeps off the socket entirely — so
/// the wiring cannot drift between them the way the gap itself did.
///
/// The cheap checks (is `$TASQX_SOCK` even set, is `$TASQX_DB` even unset) run
/// before the probe connection, so the common case — no ambient socket, or an
/// operator who already set `$TASQX_DB` — never dials out at all.
fn note_ambient_socket_if_unused(verb: &str) -> bool {
    let sock = std::env::var("TASQX_SOCK").ok().filter(|s| !s.is_empty());
    let tasqx_db_set = std::env::var("TASQX_DB").is_ok_and(|v| !v.is_empty());
    let Some(socket) = &sock else { return false };
    if tasqx_db_set {
        return false;
    }
    let mut conn = daemon::try_connect(socket);
    let daemon_store = conn.as_mut().and_then(|c| {
        let env = c.request("core.capabilities", &json!({})).ok()?;
        if env.get("ok") != Some(&Value::Bool(true)) {
            return None;
        }
        env.get("result")?
            .get("store")?
            .as_str()
            .map(str::to_string)
    });
    let daemon_reachable = conn.is_some();
    drop(conn);
    let local = db_path_read_only()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|e| format!("(no store path: {e})"));
    if let Some(note) = ambient_socket_note(
        verb,
        Some(socket),
        tasqx_db_set,
        daemon_reachable,
        daemon_store.as_deref(),
        &local,
    ) {
        eprintln!("{note}");
        return true;
    }
    false
}

/// #1122/D208: what `mcp serve` says when `$TASQX_SOCK` is set and the
/// divergent-store note above had nothing to add: the variable is ignored, and
/// why. One line, on stderr — stdout is the JSON-RPC channel.
const MCP_SOCK_IGNORED: &str = "tasqx mcp: note: $TASQX_SOCK is ignored; mcp serve works on the \
     store in-process and does not route through a daemon (DESIGN.md D73, D208)";

/// #228.6: typed bare on a terminal, `tasqx api` used to sit with no prompt
/// and no output — the process was waiting on `read_to_string`, but nothing
/// on screen said so, so it read exactly like a hang. Every other
/// terminal-sensitive verb says so (`dashboard`'s refusal, `config edit`'s
/// "needs an interactive terminal"); this is the same courtesy for the one
/// verb whose own `--help` EXAMPLE is a heredoc.
pub(crate) const API_TTY_HINT: &str =
    "reading one JSON request envelope from stdin; Ctrl-D to send, Ctrl-C to quit";

/// Testable seam for the tty check below: a pure function of the one fact
/// that decides it, the way `dashboard_refusal` takes its terminal facts as
/// plain booleans rather than reading `is_terminal()` itself.
pub(crate) fn api_stdin_hint(stdin_is_tty: bool) -> Option<&'static str> {
    stdin_is_tty.then_some(API_TTY_HINT)
}

/// The stdio one-shot transport.
///
/// Reads the envelope BEFORE opening the store, on purpose: opening the
/// store first meant a store-open failure fired before the request had even
/// been read, so the one response shape a multiplexed caller most needs to
/// correlate — the one that fires when the whole store is unreachable — was
/// also the one that could never carry the request `id`.
pub(crate) fn run_api() {
    note_ambient_socket_if_unused("api");

    if let Some(hint) = api_stdin_hint(std::io::stdin().is_terminal()) {
        eprintln!("{hint}");
    }

    let mut input = String::new();
    if std::io::stdin().read_to_string(&mut input).is_err() {
        let env = json!({
            "tasqx": "1", "ok": false,
            "error": { "code": "bad_request", "message": "could not read stdin" }
        });
        emit(&format!("{env}\n"));
        exit(2);
    }

    let engine = match open_engine() {
        Ok(e) => e,
        Err(e) => {
            let id = tasqx_core::dispatch::peek_envelope_id(&input);
            let env = tasqx_core::dispatch::error_envelope(id, &e);
            emit(&format!("{env}\n"));
            exit(e.exit_code());
        }
    };

    let response = handle_envelope(&engine, &input);
    // The manual (`tasqx manual json-api`) promises "exit codes mirror the
    // error model: 0 ok, 2 bad_request, 4 not_found, 5 conflict" — the same
    // mapping every CLI verb already applies to its `ApiError`. Before this,
    // `run_api` printed the envelope and fell off the end, so the process's
    // own exit code stayed 0 regardless of `ok`, and a `set -e` wrapper or a
    // `tasqx api ... || rollback` around a refused write saw success (#169).
    // `api_error_from_env` is the same reconstruction the daemon-routed path
    // already uses to turn an error envelope back into an `ApiError`, so this
    // reuses it rather than re-deriving the code->exit table a second time.
    let code = if response.get("ok") == Some(&Value::Bool(true)) {
        0
    } else {
        api_error_from_env(&response).exit_code()
    };
    emit(&format!(
        "{}\n",
        serde_json::to_string(&response).unwrap_or_default()
    ));
    exit(code);
}

/// The `tasqx mcp` subcommand family (DESIGN.md §7, D7). `instructions`
/// returns through [`mcp_instructions`] instead, so it keeps the standard
/// `--json` result and error envelope.
pub(crate) fn run_mcp(action: &McpAction) {
    if let McpAction::Serve {
        scope,
        legacy_tools,
        tools,
    } = action
    {
        let profile = tasqx_core::mcp::Profile::parse(tools).unwrap_or_default();
        run_mcp_serve(scope_of(scope), *legacy_tools, profile);
    }
}

fn scope_of(s: &str) -> Scope {
    if s == "read" {
        Scope::Read
    } else {
        Scope::Write
    }
}

/// D253: the handshake string for the current directory and the packer's own
/// counts, read through `be` like every other read (D204, D332). The freshness
/// line comes from a dry sweep (a diagnostic never writes) and says "would be
/// refreshed": the docs are packed as stored, before that refresh.
pub(crate) fn mcp_instructions(be: &mut Backend, scope: &str) -> CmdOutcome {
    use tasqx_core::mcp;
    let scope = scope_of(scope);
    let workdir = std::env::current_dir().ok();
    let refresh = if scope.allows_write() {
        mcp::refresh_line(be.call("memory.refresh", &json!({ "dry_run": true })), true)
    } else {
        None
    };
    let params = mcp::handshake_rulings_params(workdir.as_deref(), scope, refresh.as_deref());
    let rulings = match be.call("memory.rulings", &params) {
        Err(e) if lacks_rulings(&e) => {
            tasqx_core::dispatch(&daemon_store(be)?, "memory.rulings", &params)?
        }
        answer => answer?,
    };
    let h = mcp::handshake_from_rulings(&rulings, scope, refresh.as_deref());
    let cap = tasqx_core::mcp::MCP_INSTRUCTIONS_CAP;
    let json = serde_json::json!({
        "instructions": h.text,
        "project": rulings["project"],
        "inference": rulings["inference"],
        "shown": h.shown, "gist": h.gist, "omitted": h.omitted,
        "bytes": h.bytes, "cap": cap,
    });
    let mut human = format!(
        "{}\n{} rulings: {} shown, {} with gist, {} omitted \u{b7} {} / {cap} bytes\n",
        h.text.trim_end_matches('\n'),
        h.shown + h.omitted,
        h.shown,
        h.gist,
        h.omitted,
        h.bytes
    );
    if refresh
        .as_deref()
        .is_some_and(|l| l.contains("would be refreshed"))
    {
        human.push_str("note: docs are shown as stored, before that refresh.\n");
    }
    Ok((json, human))
}

/// A daemon from before D332 answers `memory.rulings` as an unknown method.
fn lacks_rulings(e: &ApiError) -> bool {
    e.code == tasqx_core::ErrorCode::BadRequest
        && e.message.starts_with("unknown method: memory.rulings")
}

/// The daemon's own store opened here, for a method the daemon is too old to
/// answer. The store is the daemon's: it is opened for reading only, so a
/// missing one is an error and nothing is created or migrated (D332). A daemon
/// that cannot name its store is refused: any other file could hold another
/// workspace's rulings.
fn daemon_store(be: &mut Backend) -> Result<tasqx_core::Engine, ApiError> {
    let named = be.call("core.capabilities", &json!({}))?;
    match named["store"].as_str() {
        Some(store) => tasqx_core::Engine::open_read_only(store),
        None => Err(ApiError::bad_request(
            "the daemon is too old to answer memory.rulings and cannot name its store; restart \
             it, or pass --no-daemon to read the local store",
        )),
    }
}

/// Run the MCP stdio server under the operator-selected capability scope.
/// `Scope` configures this local child process; it is not an authentication
/// credential. Diagnostics go to stderr only, while stdout carries nothing but
/// newline-delimited JSON-RPC responses.
pub(crate) fn run_mcp_serve(scope: Scope, legacy_tools: bool, profile: tasqx_core::mcp::Profile) {
    // One line either way: the specific note when a live daemon answers from
    // another store, the generic one otherwise.
    let sock_set = std::env::var("TASQX_SOCK").is_ok_and(|s| !s.is_empty());
    if !note_ambient_socket_if_unused("mcp serve") && sock_set {
        eprintln!("{MCP_SOCK_IGNORED}");
    }
    let engine = match open_engine() {
        Ok(e) => e,
        Err(e) => {
            // #91: the typed code and its exit status, as `run_api` does, so
            // a supervisor tells a retryable busy store from an internal fault.
            eprintln!("tasqx mcp: {e}");
            exit(e.exit_code());
        }
    };
    eprintln!("tasqx mcp: serving over stdio (scope={})", scope.as_str());

    // #96/D157: the launch directory names the project whose standing
    // rulings the handshake carries; outside a checkout the client's first
    // root replaces it once the session is initialized (D314).
    let server = McpServer::new(&engine, scope)
        .with_time_format(config_detail_time_format())
        .with_add_status(&config_mcp_add_status())
        .with_workdir(std::env::current_dir().ok())
        .with_legacy_tools(legacy_tools)
        .with_profile(profile);
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    // Hold both locks for the whole session: this process writes nothing else
    // to either handle while serving, and the guard is what keeps a stray
    // `println!` from ever interleaving with a response frame on stdout.
    mcp_stdio_loop(
        &mut stdin.lock(),
        &mut stdout.lock(),
        &mut std::io::stderr(),
        MCP_MAX_LINE_BYTES,
        |msg| server.handle_message(msg),
        |code, message| server.unaddressed_error(code, message),
        || server.take_outgoing(),
    );
}

/// D309: the longest stdin line `tasqx mcp serve` reads, newline included —
/// the daemon's frame cap (`MAX_FRAME_BYTES`), far past any real tool call. A
/// longer line is refused and skipped without being buffered, so a peer that
/// never sends `\n` cannot grow this process without bound.
pub(crate) const MCP_MAX_LINE_BYTES: usize = 1 << 20;

/// The read/dispatch/write half of [`run_mcp_serve`], factored out so both the
/// panic containment and the stdin-failure diagnostic can be driven from tests
/// without a real process's stdio. `dispatch` is the injection seam: the server
/// passes `McpServer::handle_message`, tests pass a closure that panics; the
/// server passes [`MCP_MAX_LINE_BYTES`] as `max_line`, tests a small cap.
/// `unaddressed` spells the answer to a line whose `id` cannot be read; the
/// server passes `McpServer::unaddressed_error`, whose spelling depends on the
/// negotiated revision (D309). `outgoing` drains what the server sends
/// unprompted, a `roots/list` request (D314): each is its own line, written
/// after the reply to the message that queued it.
pub(crate) fn mcp_stdio_loop(
    reader: &mut impl BufRead,
    out: &mut impl Write,
    errs: &mut impl Write,
    max_line: usize,
    dispatch: impl Fn(&Value) -> Option<Value>,
    unaddressed: impl Fn(i64, String) -> Value,
    outgoing: impl Fn() -> Vec<Value>,
) {
    let mut line = Vec::new();

    loop {
        let resp = match read_capped_line(reader, &mut line, max_line) {
            Ok(StdinLine::Eof) => break, // EOF: peer closed stdin.
            Ok(StdinLine::TooLong) => Some(unaddressed(
                -32600,
                format!("Invalid Request: line exceeds the {max_line}-byte limit"),
            )),
            // D309: a byte that is not UTF-8 costs its line, not the session.
            Ok(StdinLine::Line) => match std::str::from_utf8(&line) {
                Err(e) => Some(unaddressed(
                    -32700,
                    format!("Parse error: invalid UTF-8: {e}"),
                )),
                Ok(text) if text.trim().is_empty() => continue,
                Ok(text) => match serde_json::from_str::<Value>(text.trim()) {
                    // Contain a dispatch panic the way the daemon does
                    // (daemon/connection.rs, `handle_conn`): this server runs unsupervised
                    // inside an agent's process, so a panic reachable from any
                    // tool call — today the recurrence overflow, tomorrow
                    // whatever a new verb introduces — must cost that one call,
                    // not the whole session. `AssertUnwindSafe` is required
                    // because rusqlite's `Connection` is not `RefUnwindSafe`,
                    // and sufficient because `MutationContext` rolls its
                    // `Transaction` back while unwinding and the `Engine` is
                    // held bare (no lock to poison, hence no `lock_recover`
                    // analogue here).
                    Ok(msg) => {
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| dispatch(&msg)))
                            .unwrap_or_else(|_| internal_errors(&msg))
                    }
                    Err(e) => Some(unaddressed(-32700, format!("Parse error: {e}"))),
                },
            },
            // A read failure ends the session, so it is the operator's last
            // chance to learn why: dropping `e` made an I/O fault on stdin
            // indistinguishable from the peer closing cleanly.
            Err(e) => {
                let _ = writeln!(errs, "tasqx mcp: stdin read failed: {e}");
                break;
            }
        };
        for frame in resp.into_iter().chain(outgoing()) {
            let _ = writeln!(out, "{}", serde_json::to_string(&frame).unwrap_or_default());
            let _ = out.flush();
        }
    }
}

/// What one capped read of stdin produced; a `Line`'s bytes are in the buffer.
pub(crate) enum StdinLine {
    Eof,
    Line,
    TooLong,
}

/// Read up to and including the next `\n` into `buf` as raw bytes, so a line
/// that is not UTF-8 is still a line. Past `max` bytes the rest of the line is
/// consumed and dropped, and the answer is `TooLong`.
pub(crate) fn read_capped_line(
    reader: &mut impl BufRead,
    buf: &mut Vec<u8>,
    max: usize,
) -> std::io::Result<StdinLine> {
    buf.clear();
    loop {
        let available = match reader.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if available.is_empty() {
            return Ok(if buf.is_empty() {
                StdinLine::Eof
            } else {
                StdinLine::Line
            });
        }
        let newline = available.iter().position(|&b| b == b'\n');
        let take = newline.map_or(available.len(), |i| i + 1);
        if buf.len() + take > max {
            reader.consume(take);
            buf.clear();
            if newline.is_none() {
                skip_line(reader)?;
            }
            return Ok(StdinLine::TooLong);
        }
        buf.extend_from_slice(&available[..take]);
        reader.consume(take);
        if newline.is_some() {
            return Ok(StdinLine::Line);
        }
    }
}

/// Consume the rest of an over-long line without keeping any of it.
fn skip_line(reader: &mut impl BufRead) -> std::io::Result<()> {
    loop {
        let available = match reader.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if available.is_empty() {
            return Ok(());
        }
        match available.iter().position(|&b| b == b'\n') {
            Some(i) => {
                reader.consume(i + 1);
                return Ok(());
            }
            None => {
                let n = available.len();
                reader.consume(n);
            }
        }
    }
}

/// The answer to a dispatch that panicked: an internal error for each request
/// in it. Gated on a present, non-null `id`: a notification is answered with
/// silence by contract, and an `id: null` error would put a frame nobody asked
/// for on the stdout channel reserved for responses. A batch (D309) has no `id`
/// of its own, so its requests are answered one by one. `McpServer` contains a
/// panic per batch member itself, so for a batch this is only the backstop for
/// one that escapes that.
fn internal_errors(msg: &Value) -> Option<Value> {
    let internal = |m: &Value| {
        m.get("id").filter(|id| !id.is_null()).map(|id| {
            json!({
                "jsonrpc": "2.0", "id": id.clone(),
                "error": { "code": -32603, "message": "internal error" }
            })
        })
    };
    match msg {
        Value::Array(batch) => {
            let replies: Vec<Value> = batch.iter().filter_map(internal).collect();
            (!replies.is_empty()).then_some(Value::Array(replies))
        }
        _ => internal(msg),
    }
}

/// The board's secret: 32 random bytes as hex. With a fixed port it is kept in
/// `board-token` beside `config.toml` (owner-only, 0600) and reused, so the URL
/// a user bookmarked still works after a restart; with a free port it is new
/// every run and never written.
fn board_token(fixed_port: bool) -> Result<String, String> {
    board_token_in(fixed_port, config::config_dir().as_deref())
}

fn board_token_in(fixed_port: bool, dir: Option<&std::path::Path>) -> Result<String, String> {
    let path = fixed_port
        .then(|| dir.map(|d| d.join("board-token")))
        .flatten();
    if let Some(p) = &path {
        if let Ok(t) = std::fs::read_to_string(p) {
            let t = t.trim();
            if t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Ok(t.to_string());
            }
        }
    }
    let token = random_hex(32)?;
    if let Some(p) = &path {
        tasqx_core::atomic_file::write_atomic(p, token.as_bytes(), Some(0o600))
            .map_err(|e| format!("cannot keep the token in {}: {e}", p.display()))?;
    }
    Ok(token)
}

fn random_hex(bytes: usize) -> Result<String, String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|e| format!("no randomness from the OS: {e}"))?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

/// `tasqx board`: bind 127.0.0.1, print the URL, open the browser, and serve
/// until Ctrl-C. Needs a running daemon, like `watch`: the page is fed by its
/// pushes and reads and writes through it. `writes` is `--scope write`.
pub(crate) fn run_board(
    socket_flag: Option<&str>,
    no_daemon: bool,
    port_flag: Option<u16>,
    no_open: bool,
    writes: bool,
    ctx: &Ctx,
) {
    clock::refuse_to_serve_a_pin();
    if no_daemon {
        eprintln!("tasqx board: --no-daemon is set, but board requires a running daemon");
        exit(1);
    }
    let socket = resolve_socket(socket_flag);
    if daemon::try_connect(&socket).is_none() {
        eprintln!("tasqx board: no daemon reachable at {socket}");
        eprintln!("hint: start one with `tasqx daemon` (add `--socket {socket}` to match)");
        exit(1);
    }
    let port = config_board_port(port_flag);
    let made = board_token(port != 0).and_then(|token| Ok((token, random_hex(16)?)));
    let (token, nonce) = match made {
        Ok(v) => v,
        Err(e) => {
            eprintln!("tasqx board: {e}");
            exit(1);
        }
    };
    let page = crate::html::board::page(&ctx.theme, writes)
        .replace(crate::html::board::NONCE_SLOT, &nonce);
    let shutdown = Arc::new(AtomicBool::new(false));
    let board = match tasqx_core::board::Board::bind(
        std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        port,
        tasqx_core::board::BoardOptions {
            socket: socket.clone(),
            token,
            nonce,
            page,
        },
        shutdown.clone(),
    ) {
        Ok(b) => b.with_writes(writes),
        Err(e) => {
            eprintln!("tasqx board: cannot bind 127.0.0.1:{port}: {e}");
            exit(1);
        }
    };
    {
        let sd = shutdown.clone();
        if let Err(e) = ctrlc::set_handler(move || sd.store(true, Ordering::SeqCst)) {
            eprintln!("tasqx board: could not install signal handler: {e}");
        }
    }
    let url = board.url();
    eprintln!(
        "tasqx board: serving on 127.0.0.1:{}{} (Ctrl-C stops it)",
        board.port(),
        if writes { "" } else { ", read-only" }
    );
    println!("{url}");
    if !no_open {
        if let Err(e) = crate::docs::open::open_in_browser(std::path::Path::new(&url)) {
            eprintln!("tasqx board: could not open a browser ({e}); open the URL above");
        }
    }
    board.serve();
    eprintln!("tasqx board: stopped");
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_fixed_port_keeps_its_token_private_and_a_free_port_writes_none() {
        let dir = std::env::temp_dir().join(format!("tasqx-pr637-token-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);

        let free = board_token_in(false, Some(&dir)).unwrap();
        assert_eq!(free.len(), 64);
        assert!(
            !dir.join("board-token").exists(),
            "a free port persists nothing"
        );
        assert_ne!(
            free,
            board_token_in(false, Some(&dir)).unwrap(),
            "new every run"
        );

        let first = board_token_in(true, Some(&dir)).unwrap();
        assert_eq!(first, board_token_in(true, Some(&dir)).unwrap(), "reused");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("board-token"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "owner-only");
        }
        // A mangled file is replaced, not trusted.
        std::fs::write(dir.join("board-token"), "short").unwrap();
        assert_eq!(board_token_in(true, Some(&dir)).unwrap().len(), 64);
        let _ = std::fs::remove_dir_all(&dir);
    }

    use super::*;

    /// #228.6: `tasqx api` on a bare terminal used to give no prompt and no
    /// output while it blocked on `read_to_string` — indistinguishable from a
    /// hang. Piped stdin (the documented, scripted usage) must stay exactly
    /// as quiet as before: the hint is for the interactive case only.
    #[test]
    fn the_stdin_hint_fires_only_on_a_real_terminal() {
        assert_eq!(api_stdin_hint(false), None, "piped stdin must stay silent");
        assert_eq!(api_stdin_hint(true), Some(API_TTY_HINT));
    }
}
