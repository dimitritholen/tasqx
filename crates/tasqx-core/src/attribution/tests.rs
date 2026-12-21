//! What the tests of several attribution modules share: the discovery roots, a
//! live tick, and the entries they read back.

use std::path::{Path, PathBuf};

use jiff::Timestamp;

use super::*;
use crate::engine::Engine;
use crate::error::ApiError;
use crate::tokens::UsageSample;

// Serialises every test that touches the DISCOVERY branch.
//
// Discovery scans process-global roots, and one of its tests
// (`contested_discovery_samples_stay_terminal_rather_than_retrying`) plants
// a transcript and points `$CLAUDE_CONFIG_DIR` at it with `set_var` — which
// every other thread in this binary sees, because environment variables are
// per-process and `cargo test` runs tests as threads.
//
// That was not a theoretical hazard. Its planted sample is stamped
// `2020-01-01T10:10:00Z`, and the sibling
// `discovery_finding_nothing_stays_terminal_rather_than_retrying` asserts
// that a scan over `2020-01-01T10:00Z..11:00Z` finds NOTHING — the same
// hour. When the two overlapped, the second test's scan saw the first
// test's transcript through the override, `found` came back true, and it
// failed at `assert!(!r.found)`. Measured on Linux: 1 failure in 15 runs of
// the full lib binary, and 0 in 20 runs of either test on its own, which is
// exactly the profile of a race and exactly the profile of a flake nobody
// can reproduce from the failure message.
//
// The old code carried a `// SAFETY:` note claiming the concurrent readers
// "tolerate an extra root". They do tolerate it; that was never the
// problem. The problem is that the extra root CONTAINS an in-window sample
// for the window another test is asserting is empty, so tolerating it is
// precisely what makes the measurement wrong.
//
// Both tests take this lock, so the override is never live while another
// discovery scan runs. Poisoning is deliberately ignored: a panic in one
// test has already failed that test, and turning it into a cascade of
// unrelated failures hides the original.
pub(super) use crate::tokens::DISCOVERY_ENV;

pub(super) fn pending_entries(engine: &Engine) -> Result<Vec<PendingAttribution>, ApiError> {
    Ok(pending_with_sessions(engine)?
        .into_iter()
        .filter(|(_, _, sessions)| sessions.is_empty())
        .map(|(pa, _, _)| pa)
        .collect())
}

pub(super) fn compute_attribution(
    pa: &PendingAttribution,
    now: Timestamp,
) -> Result<AttributionResult, ApiError> {
    compute_attribution_sessions(pa, &[], &[], now)
}

/// Parse an RFC3339 instant for the `now` argument of `compute_attribution`.
pub(super) fn ts(s: &str) -> Timestamp {
    s.parse().expect("valid RFC3339 test timestamp")
}

/// Points every one of `default_roots`'s three candidate locations at
/// `dir` for the duration of `f`, restoring every variable afterward. The
/// caller must already hold [`DISCOVERY_ENV`].
///
/// `roots_from` ALWAYS appends the two standard locations under the real
/// `$HOME`/`%USERPROFILE%` regardless of a `$CLAUDE_CONFIG_DIR`
/// override — by design, so a daemon's override never hides a real
/// transcript from itself — which means overriding `CLAUDE_CONFIG_DIR`
/// alone does not stop a scan from also reading the developer's own
/// `~/.claude`. That was a low-probability flake while discovery matched
/// only a DATE window (an unrelated real transcript from another hour
/// never landed in a fixture's window); D188's location-by-call matches
/// on TASK REF CONTENT instead, with no date filter at the file-selection
/// stage, so a real session naming ref "1" — the short_id nearly every
/// fixture here uses — matches regardless of what year the fixture
/// picks. Measured, not theoretical: this machine's own Claude Code
/// history holds a `tasqx_complete_task` call for ref "1", and both
/// `discovery_finding_nothing_stays_terminal_rather_than_retrying` and
/// `contested_discovery_samples_stay_terminal_rather_than_retrying`
/// failed against it before `HOME` was overridden too.
pub(crate) fn with_isolated_roots<R>(dir: &Path, f: impl FnOnce() -> R) -> R {
    let prev_cfg = std::env::var_os("CLAUDE_CONFIG_DIR");
    let prev_home = std::env::var_os("HOME");
    let prev_profile = std::env::var_os("USERPROFILE");
    // SAFETY: the caller holds `DISCOVERY_ENV`, the only lock guarding any
    // concurrent reader of these three variables in this binary.
    unsafe {
        std::env::set_var("CLAUDE_CONFIG_DIR", dir);
        std::env::set_var("HOME", dir);
        std::env::set_var("USERPROFILE", dir);
    }
    let out = f();
    unsafe {
        match prev_cfg {
            Some(v) => std::env::set_var("CLAUDE_CONFIG_DIR", v),
            None => std::env::remove_var("CLAUDE_CONFIG_DIR"),
        }
        match prev_home {
            Some(v) => std::env::set_var("HOME", v),
            None => std::env::remove_var("HOME"),
        }
        match prev_profile {
            Some(v) => std::env::set_var("USERPROFILE", v),
            None => std::env::remove_var("USERPROFILE"),
        }
    }
    out
}

/// A `done` event payload carrying a transcript path, SERIALISED rather than
/// formatted.
///
/// These tests rewrite event payloads directly, because the engine stamps
/// completions with wall-clock time and the windows under test are
/// field-observed instants. The payload must be built by [`serde_json`]: a
/// transcript path is an OS path, and on Windows it is `C:\Users\…`, whose
/// backslashes are not valid JSON escapes. Interpolating one into a
/// hand-written JSON string yields a document that is well-formed on Linux
/// and malformed on Windows — and it does not fail loudly there, it simply
/// stops parsing into an attributable completion, so the test measures an
/// empty set and reads as a logic bug in the engine. That is what held
/// `test (windows-latest)` red from 2026-07-26.
pub(super) fn done_payload(completed: &str, transcript_path: &str) -> String {
    serde_json::json!({
        "completed": completed,
        "client": "claude-code",
        "transcript_path": transcript_path,
    })
    .to_string()
}

pub(super) fn sample(ts: &str, input: u64, output: u64) -> UsageSample {
    UsageSample {
        id: None,
        ts: ts.to_string(),
        model: None,
        input_tokens: input,
        output_tokens: output,
        cache_read_tokens: 0,
        cache_creation_tokens: 0,
    }
}

pub(super) fn count_rows(engine: &Engine, sql: &str) -> i64 {
    engine.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}

/// The pending entry and fallback sessions for one task, by `#n`.
pub(super) fn pending_for(
    engine: &Engine,
    short_id: i64,
) -> Option<(PendingAttribution, Vec<String>)> {
    pending_sessions_for(engine, short_id)
        .map(|(pa, sessions)| (pa, sessions.into_iter().map(|s| s.session_id).collect()))
}

/// The pending entry and its full fallback sessions, by `#n`.
pub(super) fn pending_sessions_for(
    engine: &Engine,
    short_id: i64,
) -> Option<(PendingAttribution, Vec<FallbackSession>)> {
    pending_with_sessions(engine)
        .unwrap()
        .into_iter()
        .find(|(pa, _, _)| pa.short_id == short_id)
        .map(|(pa, _, sessions)| (pa, sessions))
}

/// A scratch root for the engine-level D247 tests.
pub(super) fn fallback_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "tasqx-attr-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(dir.join("projects").join("proj")).unwrap();
    dir
}

/// Run one live tick over `engine` with every root pointed at `dir`, and
/// return the input tokens stored for `short_id`.
pub(super) fn tick_input(engine: &Engine, dir: &Path, short_id: i64) -> i64 {
    tick(engine, dir);
    engine
        .conn()
        .query_row(
            "SELECT COALESCE(SUM(u.input_tokens), 0) FROM token_usage u \
             JOIN tasks t ON t.id = u.task_id WHERE t.short_id = ?1",
            [short_id],
            |r| r.get(0),
        )
        .unwrap()
}

/// One live tick over `engine` with every root pointed at `dir`; the
/// results it stored.
pub(super) fn tick(engine: &Engine, dir: &Path) -> Vec<AttributionResult> {
    let mut stored = Vec::new();
    let _guard = DISCOVERY_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let roots = [("CODEX_HOME", ".codex"), ("GEMINI_DATA_DIR", ".gemini")];
    let prev: Vec<_> = roots.iter().map(|(k, _)| std::env::var_os(k)).collect();
    for (k, sub) in roots {
        // SAFETY: `DISCOVERY_ENV` is held; restored below.
        unsafe { std::env::set_var(k, dir.join(sub)) };
    }
    with_isolated_roots(dir, || {
        for (pa, neighbours, sessions) in &pending_with_sessions(engine).unwrap() {
            // A transient (retry) result writes nothing, as on the live tick.
            if let Ok(r) =
                compute_attribution_sessions(pa, neighbours, sessions, crate::clock::now())
            {
                attribute_one(engine, pa, &r).unwrap();
                stored.push(r);
            }
        }
    });
    for ((k, _), v) in roots.iter().zip(prev) {
        match v {
            Some(v) => unsafe { std::env::set_var(k, v) },
            None => unsafe { std::env::remove_var(k) },
        }
    }
    stored
}
