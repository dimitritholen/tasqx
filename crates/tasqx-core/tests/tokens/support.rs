//! What more than one token test module needs: `done` events pinned to a fixed
//! instant, transcript lines, the token counts as the report spells them, and a
//! home directory of its own for the tests that look a transcript up.

use serde_json::json;
use std::path::PathBuf;
use tasqx_core::Engine;

/// A `done` event payload carrying a transcript path, serialised rather than
/// formatted.
///
/// These tests rewrite event payloads directly to pin field-observed instants
/// the engine would otherwise stamp with wall-clock time. The payload has to be
/// built with [`serde_json`] and not with `format!`: a transcript path is an OS
/// path, and on Windows it is `C:\Users\…`, whose backslashes are invalid JSON
/// escapes. A hand-written string is then well-formed on Linux and malformed on
/// Windows — where it does not error, it simply fails to parse into an
/// attributable completion, so the test reports a count of zero and looks like a
/// logic bug in the engine. Twelve tests failed that way and
/// `test (windows-latest)` stayed red for a week.
pub(super) fn done_payload(completed: &str, transcript_path: &str) -> String {
    json!({
        "completed": completed,
        "client": "claude-code",
        "transcript_path": transcript_path,
    })
    .to_string()
}

pub(super) fn pending_entries(e: &Engine) -> Vec<tasqx_core::test_support::PendingAttribution> {
    tasqx_core::test_support::pending_with_sessions(e)
        .unwrap()
        .into_iter()
        .filter(|(_, _, sessions)| sessions.is_empty())
        .map(|(pa, _, _)| pa)
        .collect()
}

pub(super) fn compute_attribution(
    pa: &tasqx_core::test_support::PendingAttribution,
    now: jiff::Timestamp,
) -> Result<tasqx_core::test_support::AttributionResult, tasqx_core::ApiError> {
    tasqx_core::test_support::compute_attribution_sessions(pa, &[], &[], now)
}

/// The one payload of the given event op, parsed. Events are the durable
/// correlation record, so the payload IS the read surface under test.
pub(super) fn event_payload(e: &Engine, op: &str) -> serde_json::Value {
    let raw: String = e
        .conn()
        .query_row(
            "SELECT payload FROM events WHERE op = ?1 ORDER BY id DESC LIMIT 1",
            [op],
            |r| r.get(0),
        )
        .unwrap();
    serde_json::from_str(&raw).unwrap()
}

/// [`event_payload`]'s per-entity counterpart: the newest event of `op` for
/// ONE entity, parsed — for fixtures with more than one task in play, where
/// `event_payload`'s bare `op` filter could read another task's event.
pub(super) fn event_payload_for(e: &Engine, entity_id: &str, op: &str) -> serde_json::Value {
    let raw: String = e
        .conn()
        .query_row(
            "SELECT payload FROM events WHERE entity_id = ?1 AND op = ?2 \
             ORDER BY rowid DESC LIMIT 1",
            (entity_id, op),
            |r| r.get(0),
        )
        .unwrap();
    serde_json::from_str(&raw).unwrap()
}

pub(super) fn scratch_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "tasqx-recompute-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub(super) fn task_uuid(e: &Engine, sid: &serde_json::Value) -> String {
    e.conn()
        .query_row(
            "SELECT id FROM tasks WHERE short_id = ?1",
            [sid.as_i64().unwrap()],
            |r| r.get(0),
        )
        .unwrap()
}

/// Pin every `done` payload of one task to a fixed completion instant and
/// transcript path — the seeded shape of pre-D50 history (engine timestamps
/// are wall-clock, so field-observed windows must be written in afterwards).
pub(super) fn pin_done(e: &Engine, task_uuid: &str, completed: &str, path: &str) {
    e.conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'done'",
            (done_payload(completed, path), task_uuid),
        )
        .unwrap();
}

/// [`pin_done`]'s `session_id` counterpart, for fixtures whose attribution
/// keys off a live session rather than a transcript path.
pub(super) fn pin_done_session(e: &Engine, task_uuid: &str, completed: &str, session_id: &str) {
    e.conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'done'",
            (
                json!({
                    "completed": completed,
                    "client": "claude-code",
                    "session_id": session_id,
                })
                .to_string(),
                task_uuid,
            ),
        )
        .unwrap();
}

pub(super) fn pin_created(e: &Engine, task_uuid: &str, created: &str) {
    e.conn()
        .execute(
            "UPDATE tasks SET created = ?1 WHERE id = ?2",
            (created, task_uuid),
        )
        .unwrap();
}

/// The four-bucket object the recompute report speaks.
pub(super) fn b4c(
    input: i64,
    output: i64,
    cache_read: i64,
    cache_creation: i64,
) -> serde_json::Value {
    json!({
        "input_tokens": input,
        "output_tokens": output,
        "cache_read_tokens": cache_read,
        "cache_creation_tokens": cache_creation,
    })
}

/// The cache-free shorthand: the shape every input/output-only fixture here
/// expects. Spelled through [`b4c`] so a fixture that DOES spend cache cannot
/// be asserted against a hard-coded pair of zeros by accident.
pub(super) fn b4(input: i64, output: i64) -> serde_json::Value {
    b4c(input, output, 0, 0)
}

/// The four counts stored in `token_usage`, for whatever row `where_sql`
/// matches, in [`b4c`]'s shape — so a test that reads the row back and one
/// that reads the report's own figure compare like for like.
pub(super) fn stored_buckets(
    e: &Engine,
    where_sql: &str,
    params: impl rusqlite::Params,
) -> serde_json::Value {
    let (input, output, cache_read, cache_creation): (i64, i64, i64, i64) = e
        .conn()
        .query_row(
            &format!(
                "SELECT input_tokens, output_tokens, cache_read_tokens, cache_creation_tokens \
                 FROM token_usage WHERE {where_sql}"
            ),
            params,
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    b4c(input, output, cache_read, cache_creation)
}

/// One Claude Code transcript line carrying all four usage counts.
pub(super) fn claude_line(
    ts: &str,
    id: &str,
    input: i64,
    output: i64,
    cache_read: i64,
    cache_creation: i64,
) -> String {
    json!({
        "timestamp": ts,
        "message": {
            "id": id,
            "usage": {
                "input_tokens": input,
                "output_tokens": output,
                // The wire names the Claude Code parser reads, which are
                // NOT the column names the store keeps them under.
                "cache_read_input_tokens": cache_read,
                "cache_creation_input_tokens": cache_creation,
            },
        },
    })
    .to_string()
}

/// Seed a self-report row directly, bypassing `token_add`'s #208 guard: the
/// tests that call it deliberately construct the state that guard now refuses to
/// create through the API (a self-report on top of a task the automated
/// pipeline already banked) because it is exactly the PRE-fix history
/// `tokens.recompute`'s `channel_conflict` action exists to repair. Real
/// history from before the guard shipped is indistinguishable from this.
pub(super) fn seed_self_report_row(e: &Engine, task_id: &str, tool: &str, input: i64, output: i64) {
    e.conn()
        .execute(
            "INSERT INTO token_usage (id, task_id, tool, source, model, input_tokens, \
             output_tokens, cache_read_tokens, cache_creation_tokens, confidence, created) \
             VALUES (?1, ?2, ?3, 'self-report', NULL, ?4, ?5, 0, 0, 'medium', ?6)",
            rusqlite::params![
                tasqx_core::clock::uuid_v7().to_string(),
                task_id,
                tool,
                input,
                output,
                tasqx_core::clock::now().to_string(),
            ],
        )
        .unwrap();
}

/// Bank one task's spend through the REAL tick path (pending set → compute →
/// attribute), so the marker carries whatever the live tick would persist —
/// including `sample_ids`. The window is pinned to [10:00, 10:30] on
/// 2026-07-25 and the tick runs at 10:35.
pub(super) fn bank_live(e: &Engine, sid: &serde_json::Value, transcript: &std::path::Path) {
    use tasqx_core::test_support::attribute_one;

    e.task_start(&json!({ "ref": sid })).unwrap();
    let path = transcript.to_string_lossy().into_owned();
    e.task_done(&json!({ "ref": sid, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    let id = task_uuid(e, sid);
    e.conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'start'",
            (r#"{"interval_started":"2026-07-25T10:00:00Z"}"#, &id),
        )
        .unwrap();
    pin_done(e, &id, "2026-07-25T10:30:00Z", &path);

    let now: jiff::Timestamp = "2026-07-25T10:35:00Z".parse().unwrap();
    let pending = pending_entries(e);
    let pa = pending
        .iter()
        .find(|p| p.task_id == id)
        .expect("the completed task is pending attribution");
    let r = compute_attribution(pa, now).unwrap();
    assert!(r.found, "the live bank must succeed");
    attribute_one(e, pa, &r).unwrap();
}

/// Serialises the tests that override `$HOME`/`$CLAUDE_CONFIG_DIR`/
/// `$USERPROFILE` to isolate `locate_transcripts_by_task_call`'s filesystem
/// scan from a developer's real `~/.claude` — the same hazard, and the same
/// fix, `attribution/tests.rs`'s own `DISCOVERY_ENV` guards against.
pub(super) static LOCATE_ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Points every one of Claude Code's default root candidates at `dir` for the
/// duration of `f`, restoring every variable afterward. The caller must
/// already hold [`LOCATE_ENV`].
pub(super) fn with_isolated_home<R>(dir: &std::path::Path, f: impl FnOnce() -> R) -> R {
    let prev_cfg = std::env::var_os("CLAUDE_CONFIG_DIR");
    let prev_home = std::env::var_os("HOME");
    let prev_profile = std::env::var_os("USERPROFILE");
    // SAFETY: the caller holds `LOCATE_ENV`, the only lock this binary uses
    // around these three variables.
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

/// A `done` payload carrying only a `client` — no `transcript_path`, no
/// `session_id` — a `locate` candidate's completion: D188's only anchor for
/// it is the task's own call, never an explicit path.
pub(super) fn pin_done_client_only(e: &Engine, task_uuid: &str, completed: &str, client: &str) {
    e.conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'done'",
            (
                json!({ "completed": completed, "client": client }).to_string(),
                task_uuid,
            ),
        )
        .unwrap();
}

/// A Claude Code transcript line recording a `tasqx_complete_task` MCP call
/// naming `short_id`, timestamped `ts` — D188's location anchor.
pub(super) fn complete_task_call(ts: &str, msg_id: &str, short_id: i64) -> String {
    json!({
        "type": "assistant",
        "timestamp": ts,
        "message": {
            "id": msg_id,
            "content": [{
                "type": "tool_use",
                "name": "mcp__tasqx__tasqx_complete_task",
                "input": { "ref": short_id },
            }],
        },
    })
    .to_string()
}
