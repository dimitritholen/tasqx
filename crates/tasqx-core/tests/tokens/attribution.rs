//! Which task a spend is billed to: one spend is never on two tasks (D50, #79), and
//! the `sample_ids` that hold that are checked.

use crate::common::{count, engine};
use crate::support::{
    compute_attribution, done_payload, pending_entries, pin_done_session, scratch_dir, task_uuid,
    with_isolated_home, LOCATE_ENV,
};
use serde_json::json;
use tasqx_core::test_support::otlp_ingest;
use tasqx_core::ErrorCode;

/// The #79 mechanism, driven through the real store and the real attribution
/// pipeline (`pending_attributions_located` → `compute_attribution` → `attribute_one`),
/// in the exact shape of `attack78.sh` ATTACK 3: task X is completed WITHOUT
/// ever being started (its window falls back to `tasks.created`), task Y is
/// started and completed entirely inside X's span, both name the same
/// transcript, and that transcript holds ONE 1000/2000 usage line inside Y's
/// window. Before D50 both windows summed the same line at full confidence —
/// ~1.5M tokens were double-counted in the live store this way. Under the
/// refusal rule the sample is contested and banked for NO ONE while both tasks
/// are unresolved: the store must never end with the same spend on two tasks.
#[test]
fn one_spend_is_never_billed_to_two_tasks() {
    use tasqx_core::test_support::attribute_one;

    let dir = std::env::temp_dir().join(format!(
        "tasqx-attack3-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let transcript = dir.join("sess-1.jsonl");
    // The one spend: a single usage line inside Y's window (and therefore
    // inside X's superset window too).
    std::fs::write(
        &transcript,
        r#"{"timestamp":"2026-07-25T09:47:00.000Z","message":{"id":"a","usage":{"input_tokens":1000,"output_tokens":2000}}}"#,
    )
    .unwrap();
    let path = transcript.to_string_lossy().into_owned();

    let e = engine();
    let x = e.task_add(&json!({ "title": "X" })).unwrap()["short_id"].clone();
    let y = e.task_add(&json!({ "title": "Y" })).unwrap()["short_id"].clone();
    // Y is started; X never is — X's window_start falls back to `created`.
    e.task_start(&json!({ "ref": y })).unwrap();
    e.task_done(&json!({ "ref": y, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    e.task_done(&json!({ "ref": x, "client": "claude-code", "transcript_path": path }))
        .unwrap();

    // Pin the field-observed instants (engine timestamps are wall-clock):
    // X spans [09:40:00, 10:01:44], Y spans [09:46:53, 09:49:37] ⊂ X.
    let task_id = |sid: &serde_json::Value| -> String {
        e.conn()
            .query_row(
                "SELECT id FROM tasks WHERE short_id = ?1",
                [sid.as_i64().unwrap()],
                |r| r.get(0),
            )
            .unwrap()
    };
    let (x_id, y_id) = (task_id(&x), task_id(&y));
    e.conn()
        .execute(
            "UPDATE tasks SET created = '2026-07-25T09:40:00Z' WHERE id = ?1",
            [&x_id],
        )
        .unwrap();
    e.conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'start'",
            (r#"{"interval_started":"2026-07-25T09:46:53Z"}"#, &y_id),
        )
        .unwrap();
    for (id, completed) in [
        (&x_id, "2026-07-25T10:01:44Z"),
        (&y_id, "2026-07-25T09:49:37Z"),
    ] {
        e.conn()
            .execute(
                "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'done'",
                (
                    // Built by the serializer, not by `format!`. A hand-written
                    // JSON string with an OS path interpolated into it is
                    // well-formed on Linux and NOT on Windows, where the path is
                    // `C:\Users\…` and `\U`/`\A`/`\T` are invalid escapes: the
                    // payload then fails to parse, the completion never becomes
                    // a pending attribution, and the assertion reports "0"
                    // against a test that looks entirely correct. That is what
                    // held `test (windows-latest)` red across twelve tests.
                    done_payload(completed, &path),
                    id,
                ),
            )
            .unwrap();
    }

    // One attribution pass, minutes after the completions (well inside the
    // give-up deadline), exactly as the daemon's tick drives it.
    let pending = pending_entries(&e);
    assert_eq!(pending.len(), 2, "both completions are pending");
    let now: jiff::Timestamp = "2026-07-25T10:05:00Z".parse().unwrap();
    for pa in &pending {
        match compute_attribution(pa, now) {
            Ok(r) => {
                attribute_one(&e, pa, &r).unwrap();
            }
            // The refusal: while both windows claim the sample, the task stays
            // transient with the distinct contested message.
            Err(err) => assert!(
                err.message.contains("contested"),
                "expected the contested transient, got: {}",
                err.message
            ),
        }
    }

    // The invariant #79 violated: the same spend must never sit on two tasks.
    let log_parse_rows = count(
        &e,
        "SELECT COUNT(*) FROM token_usage WHERE source='log-parse'",
    );
    assert!(
        log_parse_rows <= 1,
        "one usage line produced {log_parse_rows} log-parse measurements"
    );
    let distinct_tasks = count(
        &e,
        "SELECT COUNT(DISTINCT task_id) FROM token_usage WHERE source='log-parse'",
    );
    assert_eq!(
        distinct_tasks, log_parse_rows,
        "a banked spend belongs to exactly one task"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// #207: `foreign_windows` was built only from CLOSED `done` events, so a
/// still-ACTIVE neighbour over the same session was invisible to the contest
/// check. `start parent / start child --keep / done child` (the ordinary shape
/// of agent work on a ticket with sub-tasks) let the child bank the whole
/// contested spend at `confidence: high` while the parent was still running —
/// exactly the double-attribution class D50 exists to end, just reached from
/// the other side: the parent has not left the pending queue, but its window
/// still contests, because a window with no end yet is not a window that
/// cannot contest.
#[test]
fn a_still_active_neighbour_contests_a_shared_session_window() {
    use tasqx_core::test_support::OtlpSample;
    use tasqx_core::tokens::UsageSample;

    // Session-keyed with no `transcript_path`: should the OTLP sample ever
    // miss the window, `compute_attribution` falls through to a root scan, so
    // it runs under an isolated, empty HOME — never the developer's real one.
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = scratch_dir("still-active-neighbour");

    let e = engine();
    let parent = e.task_add(&json!({ "title": "parent" })).unwrap()["short_id"].clone();
    let child = e.task_add(&json!({ "title": "child" })).unwrap()["short_id"].clone();

    // Nested intervals over ONE session — parent never stops.
    e.task_start(&json!({ "ref": parent, "session_id": "sess-ov", "keep": true }))
        .unwrap();
    e.task_start(&json!({ "ref": child, "session_id": "sess-ov", "keep": true }))
        .unwrap();

    // One OTLP sample landing inside both windows: the parent's window has no
    // end yet, because it is still active.
    otlp_ingest(
        &e,
        &[OtlpSample {
            tool: "claude-code".into(),
            session_id: Some("sess-ov".into()),
            sample: UsageSample {
                id: None,
                ts: "2026-07-25T10:15:00Z".into(),
                model: None,
                input_tokens: 5000,
                output_tokens: 9000,
                cache_read_tokens: 222_222,
                cache_creation_tokens: 0,
            },
        }],
    )
    .unwrap();

    // Only the child finishes; the parent is still active.
    e.task_done(&json!({ "ref": child, "client": "claude-code", "session_id": "sess-ov" }))
        .unwrap();

    // Pin the field-observed instants (engine timestamps are wall-clock): the
    // parent opened at 09:50, the child spans [10:00, 10:30], the sample sits
    // at 10:15. The parent's open window still ends at the engine's `now`,
    // which every clock this test can run under is past 2026-07-25.
    let (parent_id, child_id) = (task_uuid(&e, &parent), task_uuid(&e, &child));
    e.conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'start'",
            (
                json!({ "interval_started": "2026-07-25T09:50:00Z", "session_id": "sess-ov" })
                    .to_string(),
                &parent_id,
            ),
        )
        .unwrap();
    e.conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'start'",
            (r#"{"interval_started":"2026-07-25T10:00:00Z"}"#, &child_id),
        )
        .unwrap();
    pin_done_session(&e, &child_id, "2026-07-25T10:30:00Z", "sess-ov");

    let pending = pending_entries(&e);
    let pa = pending
        .iter()
        .find(|p| p.short_id == child.as_i64().unwrap())
        .expect("the completed child is pending attribution");

    // The parent shares the session and is still running: its window must
    // show up as foreign even though it never emitted a `done`.
    assert!(
        !pa.foreign_windows.is_empty(),
        "an active neighbour over the same session must contest, but foreign_windows is empty"
    );

    // End to end: the child must NOT bank the contested spend while the
    // parent is still active — it must stay transient, exactly like two
    // completed overlapping windows do.
    let now: jiff::Timestamp = "2026-07-25T10:35:00Z".parse().unwrap();
    match with_isolated_home(&dir, || compute_attribution(pa, now)) {
        Ok(r) => panic!(
            "child banked a contested spend while its still-active parent shares \
             the session: {r:?}"
        ),
        Err(err) => assert!(
            err.message.contains("contested"),
            "expected the contested transient, got: {}",
            err.message
        ),
    }

    let _ = std::fs::remove_dir_all(&dir);
}

/// A wrong-typed `sample_ids` is a caller error, not an absent value.
///
/// It read through `p.get("sample_ids").and_then(Value::as_array)`, which
/// answers `None` for both, and the array branch then dropped non-string
/// entries with `filter_map(as_str)`. So `"msg-1"` instead of `["msg-1"]`, or
/// one stray number in the array, banked the measurement with fewer ids than
/// the caller sent — at `ok: true`. The ids exist precisely so a later tick can
/// refuse a re-emitted sample by identity; ids lost on the way in take that
/// refusal with them, and no reader can tell "the parser had none" from "the
/// caller sent them wrong". D32: present + wrong type is `bad_request`, absent
/// keeps the default.
#[test]
fn token_attribute_refuses_a_wrong_typed_sample_ids() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();

    let attribute = |ids: serde_json::Value| {
        e.token_attribute(&json!({
            "ref": sid, "source": "log-parse", "tool": "claude-code",
            "confidence": "medium", "input_tokens": 10, "sample_ids": ids,
        }))
    };

    for (shape, ids) in [
        ("a bare string where an array belongs", json!("msg-1")),
        ("a number among the ids", json!(["msg-1", 7])),
    ] {
        let err = attribute(ids).unwrap_err();
        assert_eq!(err.code, ErrorCode::BadRequest, "{shape}");
        assert!(
            err.message.contains("sample_ids"),
            "{shape}: the refusal must name the param the caller got wrong, \
             not leave them guessing: {}",
            err.message
        );
    }

    // A refusal writes nothing — the measurement must not land with the ids
    // quietly missing, which is the outcome this replaces.
    assert_eq!(count(&e, "SELECT COUNT(*) FROM token_usage"), 0);

    // Absent is still absent: the parsers that have no ids must keep working.
    assert!(e
        .token_attribute(&json!({
            "ref": sid, "source": "log-parse", "tool": "codex",
            "confidence": "medium", "input_tokens": 10,
        }))
        .is_ok());
}

/// The `sample_ids` array lands verbatim in the event log and is re-parsed on
/// every pending build, so an unbounded one is a permanent per-tick tax. No
/// real transcript window approaches thousands of samples (the store's biggest
/// banked window held 41), so more than 4096 ids is a caller error, refused
/// before anything is written.
#[test]
fn token_attribute_refuses_an_oversized_sample_ids_array() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    let ids: Vec<String> = (0..4097).map(|i| format!("msg-{i}")).collect();

    let err = e
        .token_attribute(&json!({
            "ref": sid, "source": "log-parse", "tool": "claude-code",
            "confidence": "medium", "input_tokens": 10, "sample_ids": ids,
        }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("sample_ids"), "{}", err.message);
    assert!(err.message.contains("4096"), "{}", err.message);

    // A refusal writes nothing: no measurement, no marker.
    assert_eq!(count(&e, "SELECT COUNT(*) FROM token_usage"), 0);
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM events WHERE op='tokens.attributed'"
        ),
        0
    );

    // Exactly the cap is accepted — the bound refuses, it does not truncate.
    let ids: Vec<String> = (0..4096).map(|i| format!("msg-{i}")).collect();
    assert!(e
        .token_attribute(&json!({
            "ref": sid, "source": "log-parse", "tool": "claude-code",
            "confidence": "medium", "input_tokens": 10, "sample_ids": ids,
        }))
        .unwrap());
}
