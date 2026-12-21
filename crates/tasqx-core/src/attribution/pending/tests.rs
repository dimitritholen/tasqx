use serde_json::json;

use super::*;
use crate::attribution::attribute_one;
use crate::attribution::tests::{
    compute_attribution, count_rows, done_payload, pending_entries, pending_for,
    pending_sessions_for, ts, with_isolated_roots, DISCOVERY_ENV,
};
use crate::tokens::{CONFIDENCE_HIGH, SOURCE_OTEL, SOURCE_SELF_REPORT};

#[test]
fn pending_set_reads_the_otel_buffer_and_the_write_stamps_source_otel() {
    // End-to-end over a real store: telemetry buffered for a session, a task
    // completed with that session id, and no transcript anywhere. Attribution
    // must reconstruct the tokens from the OTLP buffer and stamp the stored
    // measurement `source=otel` — with never a log-parse for this task.
    let engine = Engine::open_in_memory().unwrap();
    let sid = engine.task_add(&json!({ "title": "t" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    // window_start defaults to `created`; use it as the sample time so the
    // sample lands on the inclusive lower bound without a clock dependency.
    let created: String = engine
        .conn()
        .query_row("SELECT created FROM tasks", [], |r| r.get(0))
        .unwrap();
    engine
        .otlp_ingest(&[crate::otlp::OtlpSample {
            tool: "claude-code".into(),
            session_id: Some("sess-42".into()),
            sample: UsageSample {
                id: None,
                ts: created,
                model: Some("claude-opus-4-8".into()),
                input_tokens: 111,
                output_tokens: 222,
                cache_read_tokens: 5,
                cache_creation_tokens: 0,
            },
        }])
        .unwrap();
    engine
        .task_done(&json!({ "ref": sid, "client": "claude-code", "session_id": "sess-42" }))
        .unwrap();

    let pending = pending_entries(&engine).unwrap();
    assert_eq!(
        pending.len(),
        1,
        "the completed task is pending attribution"
    );
    let pa = &pending[0];
    assert_eq!(
        pa.otel_samples.len(),
        1,
        "the pending-set build read the OTLP buffer by session id"
    );

    // `now` is irrelevant on the otel path (no absent-transcript give-up).
    let r = compute_attribution(pa, ts("2026-07-24T11:05:00Z")).unwrap();
    assert_eq!(r.source, SOURCE_OTEL);
    assert_eq!(r.confidence, CONFIDENCE_HIGH);
    assert!(r.found);
    assert_eq!(r.totals.input, 111);
    assert_eq!(r.totals.output, 222);

    assert!(
        attribute_one(&engine, pa, &r).unwrap(),
        "first write performs it"
    );
    let source: String = engine
        .conn()
        .query_row("SELECT source FROM token_usage", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        source, SOURCE_OTEL,
        "the stored measurement is otel-sourced"
    );
}

#[test]
fn a_self_reported_completion_is_not_re_attributed_and_never_double_counted() {
    // The documented happy path: an agent completes a task self-reporting its
    // spend AND supplying correlation (a session id + transcript). The
    // self-report writes one `token_usage` row in the done transaction. Async
    // attribution then sees a correlated `done` with no marker — it MUST NOT
    // reconstruct a second measurement for the same window, or every report
    // would show double the tokens actually spent.
    let engine = Engine::open_in_memory().unwrap();
    let sid = engine.task_add(&json!({ "title": "t" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    engine
        .task_done(&json!({
            "ref": sid,
            "client": "claude-code",
            "session_id": "sess-77",
            "input_tokens": 1000,
            "output_tokens": 500,
        }))
        .unwrap();
    assert_eq!(
        count_rows(&engine, "SELECT COUNT(*) FROM token_usage"),
        1,
        "the self-report is the single measurement"
    );

    let pending = pending_entries(&engine).unwrap();
    assert_eq!(pending.len(), 1, "correlated completion is pending");
    let pa = &pending[0];
    assert!(
        pa.self_reported,
        "the pending-set build flags the self-reported completion"
    );

    // Isolated from the real `~/.claude` (see `with_isolated_roots`).
    // Unlike the two tests in `discovery/tests.rs`, a stale window cannot protect
    // this one: `pa.window_start`/`window_end` come from THIS task's real
    // wall-clock `created`/completion instants, i.e. "now" — so a call
    // this very session made moments ago against the REAL store (this
    // Claude Code conversation, running real `tasqx_start_timer`/
    // `tasqx_complete_task` calls for its own ref, is exactly such
    // activity) would sit well inside `LOCATE_SLACK_SECS` of it. The
    // timestamp bound in `contains_task_call` cannot tell that call apart
    // from a real one for THIS in-memory test task, so the real `~/.claude`
    // has to stay out of reach entirely rather than merely unlikely to
    // match.
    let dir = std::env::temp_dir().join(format!(
        "tasqx-attr-selfreport-no-roots-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _guard = DISCOVERY_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let r =
        with_isolated_roots(&dir, || compute_attribution(pa, ts("2026-07-24T11:05:00Z"))).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        !r.found,
        "no second measurement: the self-report is authoritative"
    );

    assert!(
        attribute_one(&engine, pa, &r).unwrap(),
        "the task is still terminated with a marker so it leaves the queue"
    );
    assert_eq!(
        count_rows(&engine, "SELECT COUNT(*) FROM token_usage"),
        1,
        "still exactly one measurement — no double count"
    );
    assert_eq!(
        count_rows(
            &engine,
            "SELECT COUNT(*) FROM events WHERE op = 'tokens.attributed'"
        ),
        1,
        "and one terminating marker, so it never re-enters the pending set"
    );
    // A second tick is a clean no-op: the marker now sits past the done.
    assert!(pending_entries(&engine).unwrap().is_empty());
}

/// #13's gap, closed by D50's "one task never mixes channels": a
/// self-report that arrives via `token.add` AFTER the completion (not in
/// the done payload) must exclude log-parse exactly like a done-time
/// self-report — otherwise async attribution reconstructs a second
/// measurement for spend the caller already reported.
#[test]
fn a_token_add_self_report_after_done_also_excludes_log_parse() {
    let engine = Engine::open_in_memory().unwrap();
    let sid = engine.task_add(&json!({ "title": "t" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    // Completed with correlation but WITHOUT done-time token counts, so the
    // done payload carries no `tokens` key.
    engine
        .task_done(&json!({ "ref": sid, "client": "claude-code", "session_id": "sess-9" }))
        .unwrap();
    engine
        .token_add(&json!({
            "ref": sid,
            "source": SOURCE_SELF_REPORT,
            "tool": "claude-code",
            "confidence": "medium",
            "input_tokens": 500,
            "output_tokens": 100,
        }))
        .unwrap();

    let pending = pending_entries(&engine).unwrap();
    assert_eq!(
        pending.len(),
        1,
        "still carried through the queue so it receives its marker"
    );
    assert!(
        pending[0].self_reported,
        "a stored self-report row excludes log-parse like a done-time one"
    );
    // And compute honours the flag: marker only, no second measurement.
    // Isolated from the real `~/.claude` (see `with_isolated_roots` and
    // the sibling test above): this task's window is also real
    // wall-clock "now", which a stale-date fixture cannot protect
    // against the way the two tests in `discovery/tests.rs` do.
    let dir = std::env::temp_dir().join(format!(
        "tasqx-attr-selfreport-no-roots-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _guard = DISCOVERY_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let r = with_isolated_roots(&dir, || {
        compute_attribution(&pending[0], ts("2026-07-24T11:05:00Z"))
    })
    .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!r.found);
}

/// The TOCTOU half of "one task never mixes channels": the pending set is
/// built, the tick drops the lock to parse the transcript, and the agent's
/// self-report lands via `token.add` in that gap — exactly the flow the
/// `tokens_hint` nudge encourages. The stale `PendingAttribution` still
/// says `self_reported: false`, so the write seam itself must re-check
/// inside its transaction and suppress the log-parse row.
#[test]
fn a_self_report_landing_mid_tick_suppresses_the_log_parse_write() {
    let dir = std::env::temp_dir().join(format!(
        "tasqx-attr-selfreport-race-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let transcript = dir.join("sess-1.jsonl");
    let path = transcript.to_string_lossy().into_owned();

    let engine = Engine::open_in_memory().unwrap();
    let sid = engine.task_add(&json!({ "title": "t" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    engine.task_start(&json!({ "ref": sid })).unwrap();
    // Completed with correlation but WITHOUT done-time token counts.
    engine
        .task_done(&json!({ "ref": sid, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    let id: String = engine
        .conn()
        .query_row("SELECT id FROM tasks WHERE short_id = ?1", [sid], |r| {
            r.get(0)
        })
        .unwrap();
    engine
        .conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'start'",
            (r#"{"interval_started":"2026-07-25T10:00:00Z"}"#, &id),
        )
        .unwrap();
    engine
        .conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'done'",
            (done_payload("2026-07-25T10:30:00Z", &path), &id),
        )
        .unwrap();
    std::fs::write(
        &transcript,
        r#"{"timestamp":"2026-07-25T10:10:00.000Z","message":{"id":"m","usage":{"input_tokens":1000,"output_tokens":2000}}}"#,
    )
    .unwrap();

    // Tick: pending set and result built BEFORE the self-report exists.
    let pending = pending_entries(&engine).unwrap();
    assert_eq!(pending.len(), 1);
    assert!(!pending[0].self_reported, "flag captured before the race");
    let r = compute_attribution(&pending[0], ts("2026-07-25T10:35:00Z")).unwrap();
    assert!(r.found, "log-parse found the spend");

    // The self-report lands while the tick is off parsing the file.
    engine
        .token_add(&json!({
            "ref": sid,
            "source": SOURCE_SELF_REPORT,
            "tool": "claude-code",
            "confidence": "medium",
            "input_tokens": 1000,
            "output_tokens": 2000,
        }))
        .unwrap();

    // The tick resumes with its stale result: the write seam must refuse
    // the second channel — marker written, measurement suppressed.
    assert!(attribute_one(&engine, &pending[0], &r).unwrap());
    assert_eq!(
        count_rows(&engine, "SELECT COUNT(*) FROM token_usage"),
        1,
        "exactly one measurement survives the race"
    );
    let source: String = engine
        .conn()
        .query_row("SELECT source FROM token_usage", [], |r| r.get(0))
        .unwrap();
    assert_eq!(source, SOURCE_SELF_REPORT, "and it is the self-report");
    assert_eq!(
        count_rows(
            &engine,
            "SELECT COUNT(*) FROM events WHERE op = 'tokens.attributed'"
        ),
        1,
        "the task still terminates with its marker"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// D247 (a): a `done` without correlation takes the session ids of the
/// starts since its previous `done`, each once, with the latest start's
/// client; starts without a session id give it nothing; a `done` with its
/// own correlation ignores the starts; the public builders leave fallback
/// entries out; and a fallback session is a shared sample source.
#[test]
fn a_done_without_correlation_falls_back_to_the_session_ids_since_its_previous_done() {
    let engine = Engine::open_in_memory().unwrap();
    let add = |title: &str| {
        engine.task_add(&json!({ "title": title })).unwrap()["short_id"]
            .as_i64()
            .unwrap()
    };
    let start = |id: i64, session: Option<&str>, client: &str| {
        let mut params = json!({ "ref": id, "client": client });
        if let Some(session) = session {
            params["session_id"] = json!(session);
        }
        engine.task_start(&params).unwrap();
        engine.task_stop(&json!({ "ref": id })).unwrap();
    };

    let work = add("work");
    start(work, Some("s1"), "claude");
    engine.task_done(&json!({ "ref": work })).unwrap();
    let (pa, sessions) = pending_for(&engine, work).expect("the plain done is pending");
    assert_eq!(sessions, ["s1"]);
    assert_eq!(pa.client.as_deref(), Some("claude"));
    assert_eq!(pa.session_id, None);

    engine.task_reopen(&json!({ "ref": work })).unwrap();
    start(work, Some("s2"), "codex");
    assert_eq!(
        pending_for(&engine, work).unwrap().1,
        ["s1"],
        "a start after the done is not that done's"
    );
    start(work, Some("s2"), "claude-code");
    engine.task_done(&json!({ "ref": work })).unwrap();
    let (pa, sessions) = pending_for(&engine, work).unwrap();
    assert_eq!(sessions, ["s2"], "only since the previous done, each once");
    assert_eq!(
        pending_sessions_for(&engine, work).unwrap().1[0]
            .client
            .as_deref(),
        Some("claude-code"),
        "a session's client is its latest start's"
    );
    assert_eq!(
        pa.client.as_deref(),
        Some("claude-code"),
        "the latest start's"
    );

    let bare = add("no session");
    start(bare, None, "claude");
    engine.task_done(&json!({ "ref": bare })).unwrap();
    assert!(
        pending_for(&engine, bare).is_none(),
        "no session id, no entry"
    );

    let own = add("own correlation");
    start(own, Some("s3"), "claude");
    engine
        .task_done(&json!({ "ref": own, "client": "claude", "session_id": "s2" }))
        .unwrap();
    let (pa, sessions) = pending_for(&engine, own).unwrap();
    assert!(
        sessions.is_empty(),
        "a done with correlation ignores the starts"
    );
    assert_eq!(pa.session_id.as_deref(), Some("s2"));
    assert_eq!(
        pa.foreign_windows.len(),
        1,
        "`work` read session s2 too, so its window contests this one"
    );
}
