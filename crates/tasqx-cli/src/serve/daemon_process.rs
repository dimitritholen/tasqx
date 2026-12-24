//! `tasqx daemon`: one process that holds the store open and serves the local
//! socket.

use std::process::exit;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tasqx_core::{daemon, Engine};

use crate::backend::{daemon_retired_marker, open_engine_at, resolve_socket};
use crate::clock;
use crate::config_cmd::{config_daemon_idle_timeout, config_is_enabled, config_otlp_port};
use crate::sync;

/// `tasqx daemon`: open one Engine and serve the local socket until Ctrl-C.
/// Diagnostics go to stderr; the socket carries the newline-delimited JSON API.
///
/// Refused outright on a pinned clock (D149): a daemon outlives the capture
/// that pinned it and would answer every later client at a frozen instant.
pub(crate) fn run_daemon(socket_flag: Option<&str>, db: Option<&str>, sync_faster: u32) {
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
    let times = sync::Times::default().divided_by(sync_faster);
    match serve_and_keep(engine, &socket, &shutdown, options, times) {
        Ok(()) => eprintln!("tasqx daemon: stopped"),
        Err(e) => {
            eprintln!("tasqx daemon: bind/serve failed on {socket}: {e}");
            exit(1);
        }
    }
}

/// Serve until the end, with the syncs beside it: the automatic one, which is
/// off until `sync.automatic` is on (D366), and those that a client asks for
/// (D379).
fn serve_and_keep(
    engine: Engine,
    socket: &str,
    shutdown: &Arc<AtomicBool>,
    mut options: daemon::DaemonOptions,
    times: sync::Times,
) -> std::io::Result<()> {
    let syncs = sync::Syncs::begin(&engine, socket, times, shutdown);
    options.sync = syncs.as_ref().map(sync::Syncs::host);
    let served = daemon::serve_with_options(engine, socket, shutdown.clone(), options);
    shutdown.store(true, Ordering::SeqCst);
    if let Some(syncs) = syncs {
        syncs.end();
    }
    served
}
