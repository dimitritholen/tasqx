//! How a command reaches a store: the daemon-or-local `Backend`, the socket
//! and store-path resolution behind it, and the direct `Engine` openers the
//! local branch and the pure-read verbs share. Split out of `lib.rs` (measure
//! its current size with `wc -l crates/tasqx-cli/src/lib.rs`) along the seam
//! its own section comments drew; the observable behavior — routing, D74's
//! `$TASQX_DB` note, the retirement marker dance — is pinned by the daemon
//! integration suites.

use std::path::PathBuf;

use serde_json::{json, Value};
use tasqx_core::{daemon, dispatch, ApiError, Engine, ErrorCode};

use crate::config;

/// Where a one-shot command's dispatch runs: in-process against a local
/// [`Engine`] (default / no daemon), or over the socket against a running
/// daemon (single writer). Both return the identical `result` value, so every
/// `run_*` renders the same regardless of transport.
pub(crate) enum Backend {
    Local(Engine),
    /// The socket is kept alongside the connection because it is the only
    /// honest answer to "where did this write go?" — `config store` reports it,
    /// and recomputing it later would re-resolve the flag/env and could name a
    /// different target than the one actually connected to.
    Remote {
        conn: daemon::Conn,
        socket: String,
    },
}

impl Backend {
    /// The socket this process is routing through, or `None` when it holds the
    /// store itself.
    pub(crate) fn remote_socket(&self) -> Option<&str> {
        match self {
            Backend::Local(_) => None,
            Backend::Remote { socket, .. } => Some(socket.as_str()),
        }
    }
}

impl Backend {
    /// Route one method+params to the core dispatch, locally or via the daemon.
    pub(crate) fn call(&mut self, method: &str, params: &Value) -> Result<Value, ApiError> {
        match self {
            Backend::Local(engine) => dispatch(engine, method, params),
            Backend::Remote { conn, .. } => {
                let mut env = conn
                    .request(method, params)
                    .map_err(|e| ApiError::internal(format!("daemon transport error: {e}")))?;
                if env.get("ok") == Some(&Value::Bool(true)) {
                    // Taken, not cloned: the envelope is owned and about to be
                    // dropped, and for `store.export` through a daemon the
                    // clone was a full copy of the entire store document.
                    Ok(env
                        .as_object_mut()
                        .and_then(|o| o.remove("result"))
                        .unwrap_or(Value::Null))
                } else {
                    Err(api_error_from_env(&env))
                }
            }
        }
    }
}

/// Reconstruct a typed [`ApiError`] from a daemon error-response envelope, so a
/// routed command yields the same exit code + message as the in-process path.
pub(crate) fn api_error_from_env(env: &Value) -> ApiError {
    let body = env.get("error");
    let code = match body.and_then(|b| b.get("code")).and_then(Value::as_str) {
        Some("not_found") => ErrorCode::NotFound,
        Some("conflict") => ErrorCode::Conflict,
        Some("unsupported_version") => ErrorCode::UnsupportedVersion,
        Some("internal") => ErrorCode::Internal,
        _ => ErrorCode::BadRequest,
    };
    let message = body
        .and_then(|b| b.get("message"))
        .and_then(Value::as_str)
        .unwrap_or("daemon error")
        .to_string();
    let data = body.and_then(|b| b.get("data")).cloned();
    ApiError::new(code, message, data)
}

/// Resolve the socket address: `--socket` > `$TASQX_SOCK` > platform default.
pub(crate) fn resolve_socket(flag: Option<&str>) -> String {
    flag.map(str::to_string)
        .or_else(|| std::env::var("TASQX_SOCK").ok().filter(|s| !s.is_empty()))
        .unwrap_or_else(default_socket)
}

/// The stable default socket address (DESIGN.md §2). Documented targets:
///  * Windows: the named pipe `\\.\pipe\tasqx-default`.
///  * Linux:   `$XDG_RUNTIME_DIR/tasqx/tasqx.sock` (falls back to the data dir).
///  * macOS:   `<data dir>/tasqx.sock` (no runtime dir on macOS).
pub(crate) fn default_socket() -> String {
    #[cfg(windows)]
    {
        "tasqx-default".to_string()
    }
    #[cfg(unix)]
    {
        if let Some(dirs) = directories::ProjectDirs::from("dev", "tasqx", "tasqx") {
            if let Some(rt) = dirs.runtime_dir() {
                return rt.join("tasqx.sock").to_string_lossy().into_owned();
            }
            return dirs
                .data_dir()
                .join("tasqx.sock")
                .to_string_lossy()
                .into_owned();
        }
        "/tmp/tasqx.sock".to_string()
    }
}

/// Build the backend: prefer a reachable daemon (single writer), else fall back
/// to a direct in-process Engine — the pre-daemon behaviour, unchanged. A
/// missing/stale socket falls back immediately (no hang).
///
/// **A pinned clock routes in-process, as if `--no-daemon` were passed.**
/// `TASQX_NOW` is read per process (`clock.rs`, D149) and nothing on the wire
/// carries it, so a daemon started unpinned — or pinned to another instant —
/// would stamp, score and filter at ITS clock while this process parsed dates
/// and rendered at the pin: one command, two instants, and neither end able to
/// notice. Comparing pins across a socket would be machinery for a case nobody
/// should be in, because the pin is a capture hook and a capture is one-shot.
/// Silent rather than a note, deliberately: `scripts/snap.sh` folds stderr into
/// the captured image, so a line here would land in the picture. The other half
/// of the rule is `clock::refuse_to_serve_a_pin`, which stops `tasqx daemon`
/// and `tasqx watch` from starting on a pinned clock at all.
///
/// **An explicit `$TASQX_DB` is never overridden by a daemon on another store
/// (D204).** A daemon whose store is the same file routes as ever; one on a
/// different file, found only on the default socket, is passed over silently
/// and the command runs in-process against `$TASQX_DB`; one the operator named
/// (`--socket`, `$TASQX_SOCK`) is a contradiction and is refused.
pub(crate) fn open_backend(
    socket_flag: Option<&str>,
    no_daemon: bool,
) -> Result<Backend, ApiError> {
    let no_daemon = no_daemon || crate::clock::pin().is_some();
    if !no_daemon {
        // Explicit, not resolved: a note about "no daemon at <addr>" is only
        // worth printing when the operator named that address themselves —
        // the default address silently having no daemon is the common case
        // (`tasqx` with nothing configured), not a transition to flag.
        let explicit =
            socket_flag.is_some() || std::env::var("TASQX_SOCK").is_ok_and(|v| !v.is_empty());
        let target = resolve_socket(socket_flag);
        if let Some(mut conn) = daemon::try_connect(&target) {
            let elsewhere = tasqx_db_elsewhere(&mut conn)
                .map_err(|e| ApiError::internal(format!("daemon transport error: {e}")))?;
            let Some((db, daemon_store)) = elsewhere else {
                return Ok(Backend::Remote {
                    conn,
                    socket: target,
                });
            };
            if explicit {
                let named = if socket_flag.is_some() {
                    "--socket"
                } else {
                    "$TASQX_SOCK"
                };
                let serves = daemon_store.as_deref().map_or(
                    "a store it cannot name (it is an older tasqx)".to_string(),
                    |s| s.to_string(),
                );
                return Err(ApiError::bad_request(format!(
                    "$TASQX_DB names {db}, but the daemon at {target} ({named}) serves {serves}; \
                     refusing to guess which store you meant. Unset $TASQX_DB to use the \
                     daemon's store, or pass --no-daemon (or drop {named}) to use {db} \
                     in-process"
                )));
            }
            let _ = BYPASSED.set(Bypassed {
                socket: target,
                store: daemon_store,
            });
            return Ok(Backend::Local(open_engine()?));
        }
        // Finding #14 (audit-2026-09): an explicitly named `--socket` that
        // turns out unreachable used to fall back to in-process silently, exit
        // 0 — but `--socket`'s own `--help` promises single-writer routing
        // "when a daemon is reachable", and a caller who passed the flag
        // stated an intention the fallback then quietly broke. The env-var and
        // default-discovery paths stay silent on purpose (D74 already covers
        // them via `report_daemon_retirement`, and neither is a stated
        // intention the way an explicit flag is).
        if socket_flag.is_some() {
            eprintln!(
                "tasqx: warning: no daemon at {target}; this command ran in-process instead \
                 (single-writer routing did not happen)"
            );
        }
        // The connect failed and this command is about to address a different
        // store than the last one did, if a daemon recently retired here. Say
        // so once (D74). Deliberately not on the `--no-daemon` path: there the
        // operator chose the in-process store themselves.
        let reported_retirement = report_daemon_retirement(&target);
        // #236.4: a daemon killed outright (SIGKILL, a crash) leaves no
        // retirement marker, so `reported_retirement` is false and — before
        // this — nothing was said at all. A live daemon announces itself on
        // every command (the note above); a dead one must not fall back in
        // silence and look the same.
        if !reported_retirement && explicit {
            eprintln!("tasqx: note: no daemon at {target}; running in-process against $TASQX_DB");
        }
    }
    Ok(Backend::Local(open_engine()?))
}

/// A daemon on the default socket this process did not route through, because
/// `$TASQX_DB` names another store (D204). Set at most once, by
/// [`open_backend`], so `config store` reports the decision that was made
/// rather than re-deriving it.
pub(crate) struct Bypassed {
    pub(crate) socket: String,
    pub(crate) store: Option<String>,
}

pub(crate) static BYPASSED: std::sync::OnceLock<Bypassed> = std::sync::OnceLock::new();

/// `$TASQX_DB` when it is set and names a different file than the store this
/// daemon answers from, with the daemon's store (`core.capabilities.store`,
/// D74). `None` means routing through the daemon honours the variable: it is
/// unset, or it names the daemon's own file. A daemon that cannot name its
/// store cannot prove they agree, so it counts as elsewhere — the one shared
/// decision every routed verb and the completion callback go through (D204).
pub(crate) fn tasqx_db_elsewhere(
    conn: &mut daemon::Conn,
) -> std::io::Result<Option<(String, Option<String>)>> {
    match std::env::var("TASQX_DB").ok().filter(|v| !v.is_empty()) {
        Some(db) => db_elsewhere(conn, db),
        None => Ok(None),
    }
}

/// [`tasqx_db_elsewhere`] for a given `$TASQX_DB`, so a test need not set the
/// process-wide variable.
///
/// A request that gets no answer is an error, not a store the daemon cannot
/// name: a timeout, a hang-up, a refusal, or a reply deadline that could not be
/// armed. Counting one as elsewhere sent an explicit `--socket` to a store
/// mismatch refusal, and the default socket silently on to the file in-process,
/// while the daemon that owns the store may still be holding it (D296). Only an
/// answer that names no store is D204's "cannot prove they agree".
fn db_elsewhere(
    conn: &mut daemon::Conn,
    db: String,
) -> std::io::Result<Option<(String, Option<String>)>> {
    let env = conn.request("core.capabilities", &json!({}))?;
    let store = env
        .pointer("/result/store")
        .and_then(Value::as_str)
        .map(str::to_string);
    if store.as_deref().is_some_and(|s| same_store(s, &db)) {
        return Ok(None);
    }
    Ok(Some((db, store)))
}

/// Where an idle-retired daemon leaves its note (D74): beside `config.toml`,
/// keyed by the socket — the D57 marker precedent, because state lives in a
/// sibling file, never inside the user's config. The socket is sanitized for a
/// filename (a Unix socket address is a path) and recorded verbatim inside the
/// file; the content compare in [`report_daemon_retirement`] is what is
/// trusted, the filename is only a rendezvous.
pub(crate) fn daemon_retired_marker(socket: &str) -> Option<PathBuf> {
    let sanitized: String = socket
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect();
    config::config_dir().map(|d| d.join(format!("daemon-retired-{sanitized}")))
}

/// D74's client half: the first command whose daemon connect fails reads the
/// retirement note, reports the transition on stderr, and consumes the marker
/// so the note is said once — D57's marker-then-print discipline, inverted
/// (print-then-delete, because a note that cannot be delivered should survive
/// for the next command to try).
///
/// The recorded socket must equal the one this command resolved: two addresses
/// can sanitize to one filename, and a note about a different daemon is not
/// this command's transition.
///
/// Returns whether the D74 note was printed, so [`open_backend`] can tell a
/// reported idle retirement apart from a connect failure with no marker at
/// all (#236.4) — the two states call for different stderr, not a doubled-up
/// one.
pub(crate) fn report_daemon_retirement(target: &str) -> bool {
    let Some(marker) = daemon_retired_marker(target) else {
        return false;
    };
    let Ok(body) = std::fs::read_to_string(&marker) else {
        return false;
    };
    let field = |key: &str| {
        body.lines()
            .find_map(|l| l.strip_prefix(key).map(str::trim))
            .filter(|v| !v.is_empty())
    };
    if field("socket ") != Some(target) {
        return false;
    }
    let owned = field("store ").filter(|s| *s != "-");
    let when = field("retired ");
    eprintln!(
        "tasqx: note: the daemon at {target} left on its idle timeout{}{}; this and later \
         commands open the local store in-process — `tasqx config store` names it",
        when.map(|w| format!(" at {w}")).unwrap_or_default(),
        owned
            .map(|s| format!(" and its store {s} is no longer being served"))
            .unwrap_or_default(),
    );
    let _ = std::fs::remove_file(&marker);
    true
}

/// Resolve the store path and open the engine. The open's own error keeps
/// its code: a store busy past the timeout is a retryable `conflict`, not
/// `internal` (#12).
pub(crate) fn open_engine() -> Result<Engine, ApiError> {
    let path = db_path().map_err(ApiError::internal)?;
    crate::config_cmd::open_configured(&path.to_string_lossy())
}

/// Open an Engine at an explicit `--db` path (the daemon), else the default
/// store. Creates parent directories so a fresh `--db path/to/tasks.db` works.
pub(crate) fn open_engine_at(db: Option<&str>) -> Result<Engine, ApiError> {
    match db {
        Some(p) => {
            if let Some(parent) = PathBuf::from(p).parent() {
                if !parent.as_os_str().is_empty() {
                    let _ = std::fs::create_dir_all(parent);
                }
            }
            crate::config_cmd::open_configured(p)
        }
        None => open_engine(),
    }
}

/// Answer "which store does this process actually write to?".
///
/// All inputs are passed rather than read here, so both daemon branches are
/// reachable from a test without a listening socket.
///
/// The two cases are NOT variations on one sentence. In-process, the local file
/// IS the store. Through a daemon, it is not: `open_backend` prefers a reachable
/// daemon and the remote path never consults `TASQX_DB`, so the local path is
/// inert and reporting it would restate the exact falsehood this surface exists
/// to kill. The local `path` is therefore still absent on the daemon branch —
/// but the daemon's own file is not guessed, it is `daemon_store`: the caller
/// asked the daemon (`core.capabilities.store`, D74), which retires D47's "a
/// client cannot know the daemon's file" without touching what D47 actually
/// forbade. `None` here means an older daemon that predates the field, and the
/// answer degrades to naming the socket alone rather than inventing a path.
///
/// `routing` says which D204 branch applied: `daemon` (no `$TASQX_DB`),
/// `daemon_same_store` (`$TASQX_DB` names the daemon's file), `local`, or
/// `local_tasqx_db_differs` (a default-socket daemon on another store was
/// passed over, named in `bypassed_daemon`). The refusal branch never gets
/// here — it exits before any command runs.
pub(crate) fn store_location(
    remote_socket: Option<&str>,
    daemon_store: Option<&str>,
    tasqx_db_set: bool,
    bypassed: Option<&Bypassed>,
    path: Result<PathBuf, String>,
) -> (Value, String) {
    if let Some(socket) = remote_socket {
        let owns = match daemon_store {
            Some(store) => format!("the daemon owns the store: {store}"),
            None => "the daemon owns the store; an older tasqx, it cannot name it".to_string(),
        };
        let (routing, why) = if tasqx_db_set {
            ("daemon_same_store", "$TASQX_DB names this same store.")
        } else {
            (
                "daemon",
                "Pass --no-daemon to work on another store in-process instead.",
            )
        };
        return (
            json!({
                "backend": "daemon",
                "routing": routing,
                "socket": socket,
                "store": daemon_store.map(str::to_string),
            }),
            format!("daemon at {socket}\n  {owns}\n  {why}\n"),
        );
    }
    match path {
        Ok(p) => {
            let p = p.to_string_lossy().into_owned();
            let Some(b) = bypassed else {
                return (
                    json!({ "backend": "local", "routing": "local", "path": p }),
                    format!("{p}\n  in-process; this file is the store.\n"),
                );
            };
            let serves = b.store.as_deref().unwrap_or("a store it cannot name");
            (
                json!({
                    "backend": "local",
                    "routing": "local_tasqx_db_differs",
                    "path": p,
                    "bypassed_daemon": { "socket": b.socket, "store": b.store },
                }),
                format!(
                    "{p}\n  in-process; this file is the store. $TASQX_DB names it, so the \
                     daemon at {} (serving {serves}) was not used.\n",
                    b.socket
                ),
            )
        }
        // A path this process could not resolve is a fact, not an omission: it
        // is exactly the state in which every later command fails, and naming it
        // here is cheaper than reading that failure off a write.
        Err(e) => (
            json!({ "backend": "local", "path": Value::Null, "error": e }),
            format!("(no store path: {e})\n"),
        ),
    }
}

/// #184: decide whether `api`/`mcp serve` should note an ambient `$TASQX_SOCK`
/// they are never going to route through. Pure — every fact about the world is
/// passed in — so the decision is unit-testable without a socket, a process or
/// a real store; the caller ([`crate::serve::ambient_socket::note_ambient_socket_if_unused`])
/// owns the env reads and the probe connection.
///
/// D73 keeps `$TASQX_SOCK` ambient (never refused) on these verbs: an exported
/// variable is not a per-command routing request, and refusing it would break
/// every `mcp serve` an MCP host launches into an environment that happens to
/// export it. That ruling stands — this adds visibility, not a refusal. Left
/// completely silent, though, an ambient value naming a *live* daemon, with
/// `$TASQX_DB` unset, reproduces the exact wrong-store trap D73's flag
/// refusal exists to prevent: the verb opens the platform default store
/// in-process while a daemon it could see answers a different one, and
/// nothing said so (#184's Observed section: 25 tasks on the daemon, `total:
/// 0` from `api`, stderr empty, a brand-new store file on disk). The note
/// fires only when there is a live divergent store to warn about — a stale or
/// absent `$TASQX_SOCK`, an explicit `$TASQX_DB`, or a daemon that turns out
/// to answer from the exact file this verb would open anyway, stays quiet.
pub(crate) fn ambient_socket_note(
    verb: &str,
    tasqx_sock: Option<&str>,
    tasqx_db_set: bool,
    daemon_reachable: bool,
    daemon_store: Option<&str>,
    local_store: &str,
) -> Option<String> {
    let socket = tasqx_sock.filter(|s| !s.is_empty())?;
    if tasqx_db_set || !daemon_reachable {
        return None;
    }
    // When the daemon can name its store (D74) and it is the very file this
    // verb resolves by default, there is nothing divergent to warn about:
    // opening it in-process answers from the right data, just without the
    // daemon's single-writer coordination. A reviewer caught the first
    // version of this fix firing here anyway — "opened X — the daemon there
    // answers from X" with identical paths — which is the precondition the
    // task's own Verification annotation names ("daemon serving a
    // non-default store") and this branch had never checked.
    if daemon_store.is_some_and(|s| same_store(s, local_store)) {
        return None;
    }
    let owns = daemon_store
        .map(|s| format!(" — the daemon there answers from {s}"))
        .unwrap_or_default();
    Some(format!(
        "tasqx: note: $TASQX_SOCK names a daemon at {socket}, but `{verb}` opens an \
         in-process store and never routes through it; $TASQX_DB is not \
         set, so it just opened {local_store}{owns}. Set $TASQX_DB to work on the daemon's \
         own store, or address the daemon directly."
    ))
}

/// Do these two store paths name the same file? Canonicalized when both exist
/// on disk (the ordinary case: the daemon has already opened its store, so a
/// symlink or a relative-vs-absolute spelling still compares equal); a plain
/// string comparison otherwise, since a brand-new default store this verb has
/// not opened yet cannot be canonicalized at all. Used only to decide whether
/// [`ambient_socket_note`] has a divergence to report — never to open a file.
fn same_store(a: &str, b: &str) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => a == b,
    }
}

pub(crate) fn db_path() -> Result<PathBuf, String> {
    db_path_resolved(true)
}

/// The store path a command WOULD open, resolved without touching the disk.
///
/// The completion callback (`complete::lookup`) needs the same answer
/// [`db_path`] gives and none of its side effects. That is not a preference:
/// the whole promise of the `$TASQX_COMPLETE` path is that pressing Tab creates
/// nothing, and [`db_path`] creates the parent directory of `$TASQX_DB` and the
/// platform data directory before it returns. A Tab press on a machine that has
/// never run tasqx would therefore author `%APPDATA%\tasqx\tasqx\data\`, and
/// `tests/completion/store_untouched.rs` asserts against the filesystem that it does not.
///
/// Split off [`db_path`] rather than written beside it, because the two must
/// agree about WHERE the store is or completion offers ids from a store no
/// command reads. A second copy of the `$TASQX_DB`-then-`ProjectDirs` rule is
/// exactly the parallel-copy drift this repository keeps paying for; the
/// difference between the two callers is one boolean and nothing else.
pub(crate) fn db_path_read_only() -> Result<PathBuf, String> {
    db_path_resolved(false)
}

/// `$TASQX_DB` if set and non-empty, else the platform data dir. `create_dirs`
/// decides whether the containing directory is brought into existence on the
/// way — see [`db_path_read_only`] for why that is a caller's choice rather
/// than a fixed behaviour.
pub(crate) fn db_path_resolved(create_dirs: bool) -> Result<PathBuf, String> {
    if let Ok(p) = std::env::var("TASQX_DB") {
        if !p.is_empty() {
            if create_dirs {
                if let Some(parent) = PathBuf::from(&p).parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
            }
            return Ok(PathBuf::from(p));
        }
    }
    let dirs = directories::ProjectDirs::from("dev", "tasqx", "tasqx")
        .ok_or_else(|| "cannot determine a data directory".to_string())?;
    let dir = dirs.data_dir();
    if create_dirs {
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot create data dir: {e}"))?;
    }
    Ok(dir.join("tasks.db"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tasqx_core::test_support::{set_reply_deadline, silent_daemon};

    fn probe_socket(label: &str) -> String {
        if cfg!(windows) {
            format!("tasqx-cli-probe-{label}-{}", std::process::id())
        } else {
            std::env::temp_dir()
                .join(format!(
                    "tasqx-cli-probe-{label}-{}.sock",
                    std::process::id()
                ))
                .to_string_lossy()
                .into_owned()
        }
    }

    /// Probe `db_elsewhere` against a daemon that accepts and answers nothing,
    /// closing after `hold`.
    fn probe_a_silent_daemon(label: &str, hold: Duration) -> std::io::Result<()> {
        let socket = probe_socket(label);
        let server = silent_daemon(&socket, hold).expect("bind");
        let mut conn = daemon::try_connect(&socket).expect("connect");
        set_reply_deadline(&mut conn, Duration::from_millis(200));
        let outcome = db_elsewhere(&mut conn, "elsewhere/tasks.db".to_string());
        drop(conn);
        server.join().expect("server thread");
        if cfg!(unix) {
            let _ = std::fs::remove_file(&socket);
        }
        outcome.map(|_| ())
    }

    /// A silent daemon on the store probe is a timeout, not a daemon on
    /// another store. The probe used to drop the error, so with `$TASQX_DB`
    /// set an explicit `--socket` was refused as a store mismatch and the
    /// default socket fell back to the file in-process, both while the daemon
    /// that owns the store still held it (D296).
    #[test]
    fn a_silent_daemon_on_the_store_probe_is_a_timeout_not_another_store() {
        assert_eq!(
            probe_a_silent_daemon("silent", Duration::from_secs(2)).map_err(|e| e.kind()),
            Err(std::io::ErrorKind::TimedOut),
            "a silent daemon is not a daemon on another store"
        );
    }

    /// Any transport failure on the probe is an error, not an unknown store:
    /// only an answer that names no store means D204's "cannot prove they
    /// agree". A daemon that hangs up stands in here for every other way the
    /// request can fail to reach an answer, the Windows watchdog that cannot
    /// start included.
    #[test]
    fn a_daemon_that_hangs_up_on_the_store_probe_is_an_error_not_another_store() {
        assert!(
            probe_a_silent_daemon("hangup", Duration::ZERO).is_err(),
            "a probe that got no answer must not read as a daemon on another store"
        );
    }
}
