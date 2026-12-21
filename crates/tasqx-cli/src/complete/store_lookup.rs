//! The guarded lookup: *how* a candidate is fetched safely.
//!
//! *What* the candidates are lives in `complete/candidates/`, and the split is
//! the point: a provider author should not be able to reach the store except
//! through [`lookup`], because every property the failure-policy table promises
//! — no creation, no migration, no stderr, no hang, exit 0 — is enforced here
//! and in `guarded.rs`, and nowhere else.

use super::guarded::guarded;

/// Turn every store lookup off, leaving the structural completion (subcommands,
/// aliases, flags, closed value sets, path hints) working.
///
/// The escape hatch exists because the value half of this feature reads a
/// database on a keystroke, and there is no shortage of ways for that to be the
/// wrong trade for someone: a store on a slow network mount, a machine where
/// the 150 ms budget is spent every time and Tab feels broken, or an operator
/// who simply does not want a shell able to open the file. Set it to anything
/// non-empty and `lookup` answers `None` before it resolves a socket or a path.
///
/// Deliberately NOT wired to a config setting. `config.toml` is read by opening
/// the store's neighbourhood and parsing a file, which is work on the very path
/// this variable exists to make free — and a setting that can only be honoured
/// after doing the thing it disables is a setting that does not work.
const NO_LOOKUP_VAR: &str = "TASQX_NO_COMPLETE_LOOKUP";

/// Wall-clock budget for a WHOLE lookup: resolving the socket, connecting or
/// opening the store, running the provider, and handing the rows back.
///
/// Measured against the human threshold rather than against this machine. A Tab
/// press that answers inside ~100 ms reads as instant; past a couple hundred
/// milliseconds the shell appears to have hung, and the user has already started
/// typing over whatever eventually arrives. 150 ms is chosen to sit above a
/// local SQLite read of a normal store (single-digit milliseconds) and a daemon
/// round trip (likewise), and below the point where the terminal feels stuck.
///
/// It is a budget for the WHOLE lookup and not a per-step timeout on purpose:
/// three steps that are each "fast enough" still add up to a stall, and the user
/// experiences the sum. `storage::open_read_only`'s 30 ms busy timeout is sized
/// to fit underneath this rather than the other way round.
pub(super) const LOOKUP_BUDGET: std::time::Duration = std::time::Duration::from_millis(150);

/// Overrides [`LOOKUP_BUDGET`], in whole milliseconds. Test scaffolding, not a
/// switch, and named in the exception list in `docs/generated/tests.rs` as such.
///
/// `tests/completion/` drives the shipped binary as a subprocess and asks it
/// WHAT it offers. The budget answers a different question and has its own
/// guard, `super::guarded::tests::a_lookup_that_blows_the_budget_yields_nothing_promptly`,
/// which measures the clock directly. Without this seam every content test also
/// races the machine it runs on: a cold SQLite open on a loaded CI runner
/// overruns 150 ms, and losing that race prints zero candidates at exit 0 —
/// which is indistinguishable from a completer that is broken. That is not a
/// hypothetical failure mode. It reddened CI on two platforms at once, in two
/// different tests, while the same suite was green locally, and the assertion
/// message said only `got []`.
///
/// An unparseable or absent value means the shipped budget, so a typo in the
/// fixture cannot quietly grant an unbounded one.
const BUDGET_VAR: &str = "TASQX_COMPLETE_BUDGET_MS";

/// [`LOOKUP_BUDGET`], or what [`BUDGET_VAR`] says instead.
fn budget() -> std::time::Duration {
    std::env::var(BUDGET_VAR)
        .ok()
        .and_then(|v| v.parse().ok())
        .map_or(LOOKUP_BUDGET, std::time::Duration::from_millis)
}

/// Run `f` against a read-only view of the user's store, or answer `None`.
///
/// `None` is the answer for every failure without exception — the escape hatch,
/// an unreachable daemon AND an absent store, a locked database, a provider that
/// blew the budget, a provider that panicked. See the failure-policy section of
/// `complete.rs` for why silence is correct here and nowhere else in the codebase.
///
/// The backend is built inside the worker thread rather than by the caller, so
/// that connecting and opening are inside the budget too. A daemon that accepts
/// the connection and then never answers is the failure this buys protection
/// from, and it is not hypothetical: `try_connect` returning `Some` proves a
/// listener exists, not that it is healthy.
pub(crate) fn lookup<T>(
    f: impl FnOnce(&mut crate::backend::Backend) -> Option<T> + Send + 'static,
) -> Option<T>
where
    T: Send + 'static,
{
    // Before the socket is resolved and before any path is computed, so the
    // escape hatch really is free rather than merely quiet.
    if std::env::var_os(NO_LOOKUP_VAR).is_some_and(|v| !v.is_empty()) {
        return None;
    }
    let budget = budget();
    // A zero budget means there is no time to look anything up, so starting
    // the worker at all is wasted work — and worse, a race: a worker that
    // opens the store and sends before this thread reaches `recv_timeout`
    // hands back an answer a zero-duration wait was supposed to make
    // impossible (#683). Bailing out here, before `guarded` spawns anything,
    // is what actually makes the empty answer a property of the code.
    if budget.is_zero() {
        return None;
    }
    guarded(budget, move || {
        let mut backend = read_only_backend()?;
        f(&mut backend)
    })
}

/// A read-only view of whatever the user's store currently is: the daemon if one
/// answers, else the file, opened so it cannot be created or written.
///
/// **The daemon is preferred for the same reason `open_backend` prefers it**
/// (`backend.rs`), and the reuse is deliberate rather than incidental: a running
/// daemon is the single writer, so asking it is both the freshest answer and the
/// one that leaves the file completely untouched — no second connection, no
/// `-shm`/`-wal` sidecars, nothing. `resolve_socket(None)` is the same
/// resolution every command performs (`--socket` is not available here, but
/// `$TASQX_SOCK` and the platform default are), so completion offers ids from
/// the store a command would actually write to. `try_connect` never spawns a
/// daemon and returns `None` immediately on a missing or stale socket, which is
/// exactly the behaviour a keystroke needs.
///
/// The fallback is [`crate::backend::db_path_read_only`] plus
/// [`tasqx_core::Engine::open_read_only`], and both halves matter: the path
/// resolution must not create the data directory and the open must not create
/// the database. An absent store is an `Err` here, becomes `None`, and becomes
/// zero candidates — the correct answer to "what ids exist?" on a machine with
/// no store.
fn read_only_backend() -> Option<crate::backend::Backend> {
    let socket = crate::backend::resolve_socket(None);
    if let Some(mut conn) = tasqx_core::daemon::try_connect(&socket) {
        // D204: a daemon on another store than `$TASQX_DB` is not the store
        // a command would write to; complete from the file instead.
        if matches!(crate::backend::tasqx_db_elsewhere(&mut conn), Ok(None)) {
            return Some(crate::backend::Backend::Remote { conn, socket });
        }
    }
    local_backend_at(&crate::backend::db_path_read_only().ok()?)
}

/// The file half of [`read_only_backend`], split out so the never-create
/// property is testable without mutating `$TASQX_DB` — which is process-global
/// state that the rest of this test binary's threads are reading concurrently.
fn local_backend_at(path: &std::path::Path) -> Option<crate::backend::Backend> {
    tasqx_core::Engine::open_read_only(&path.to_string_lossy())
        .ok()
        .map(crate::backend::Backend::Local)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The never-create promise at the seam that makes it: an absent store is
    /// `None` and the path is still absent afterwards, sidecars included.
    ///
    /// Driven through [`local_backend_at`] rather than [`lookup`] because
    /// `$TASQX_DB` is process-global and this test binary runs its tests in
    /// parallel threads — setting it here would change the store under whatever
    /// else is running. The end-to-end version, through the real binary with its
    /// own environment, is `tests/completion/store_untouched.rs`.
    #[test]
    fn an_absent_store_yields_no_backend_and_creates_nothing() {
        let dir = std::env::temp_dir().join(format!(
            "tasqx-complete-absent-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create the fixture dir");
        let db = dir.join("tasks.db");

        assert!(
            local_backend_at(&db).is_none(),
            "an absent store must not yield a backend"
        );

        let left: Vec<String> = std::fs::read_dir(&dir)
            .expect("read the fixture dir")
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            left.is_empty(),
            "a completion lookup against a machine with no store must leave \
             nothing behind, found {left:?}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
