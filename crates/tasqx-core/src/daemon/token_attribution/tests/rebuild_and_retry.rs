//! When a tick builds the pending set again, and when it tries a waiting task again.

use std::sync::atomic::AtomicUsize;

use super::*;

#[test]
fn a_missing_transcript_is_transient_and_retried_not_fatal() {
    let sh = shared(Engine::open_in_memory().unwrap());
    let dir = attr_test_dir("missing");
    let path = dir.join("late.jsonl");
    let id = add_task(&sh, "ship it");
    // Capture the in-window instant BEFORE completing — the window closes at
    // completion, so the eventual sample must predate it.
    let in_window = crate::clock::now().to_string();
    complete(
        &sh,
        json!({ "ref": id, "client": "claude-code", "transcript_path": path.to_string_lossy() }),
    );

    let mut errors = ErrorTransition::default();
    let mut retries = HashMap::new();
    let now = crate::clock::now();
    // Tick 1: the transcript has not been flushed yet. This is transient —
    // no marker, no fatal (fatal is None here; the tick must still return Ok),
    // and the task is scheduled for a retry.
    let seen = attribution_tick(
        &sh,
        -1,
        now,
        &attribution::attribute_one,
        &mut errors,
        &mut retries,
    )
    .unwrap();
    assert_eq!(
        retries.len(),
        1,
        "a not-yet-available transcript is retried"
    );
    assert_eq!(count(&sh, N_ATTRIBUTED), 0, "no premature marker");
    assert_eq!(count(&sh, N_MEASUREMENTS), 0);

    // The transcript appears; the retry attributes it.
    std::fs::write(&path, transcript(&in_window)).unwrap();
    attribution_tick(
        &sh,
        seen,
        now + jiff::SignedDuration::from_secs(ATTRIBUTION_RETRY_FIRST_SECS),
        &attribution::attribute_one,
        &mut errors,
        &mut retries,
    )
    .unwrap();
    assert_eq!(
        count(&sh, N_MEASUREMENTS),
        1,
        "the retry lands the measurement"
    );
    assert_eq!(count(&sh, N_ATTRIBUTED), 1);

    let _ = std::fs::remove_dir_all(&dir);
}

/// #55: a task waiting on its transcript is retried on its own backoff, so
/// another completion's tick does not re-parse it, and once it is due it
/// lands the same measurement it always would have.
#[test]
fn a_waiting_task_is_retried_on_its_own_backoff_not_on_every_tick() {
    let sh = shared(Engine::open_in_memory().unwrap());
    let dir = attr_test_dir("backoff");
    let late = dir.join("late.jsonl");
    let a = add_task(&sh, "waiting");
    let in_window = crate::clock::now().to_string();
    complete(
        &sh,
        json!({ "ref": a, "client": "claude-code", "transcript_path": late.to_string_lossy() }),
    );

    let mut errors = ErrorTransition::default();
    let mut retries = HashMap::new();
    let t0 = crate::clock::now();
    let seen = attribution_tick(
        &sh,
        -1,
        t0,
        &attribution::attribute_one,
        &mut errors,
        &mut retries,
    )
    .unwrap();
    assert_eq!(
        count(&sh, N_ATTRIBUTED),
        0,
        "the transcript is not there yet"
    );

    let late_lines = transcript(&in_window).replace(r#""id":""#, r#""id":"late-"#);
    std::fs::write(&late, late_lines).unwrap();
    let b = add_task(&sh, "other");
    let other = dir.join("other.jsonl");
    std::fs::write(&other, transcript(&crate::clock::now().to_string())).unwrap();
    complete(
        &sh,
        json!({ "ref": b, "client": "claude-code", "transcript_path": other.to_string_lossy() }),
    );

    let soon = t0 + jiff::SignedDuration::from_millis(500);
    let seen = attribution_tick(
        &sh,
        seen,
        soon,
        &attribution::attribute_one,
        &mut errors,
        &mut retries,
    )
    .unwrap();
    assert_eq!(
        count(&sh, N_ATTRIBUTED),
        1,
        "the new completion is attributed, the waiting one is not re-parsed yet"
    );
    assert!(
        errors.current.contains_key(&a),
        "a task waiting out its retry keeps its log line throttled"
    );

    let due = t0 + jiff::SignedDuration::from_secs(2);
    attribution_tick(
        &sh,
        seen,
        due,
        &attribution::attribute_one,
        &mut errors,
        &mut retries,
    )
    .unwrap();
    assert_eq!(
        count(&sh, N_ATTRIBUTED),
        2,
        "the waiting task is retried once due"
    );
    assert_eq!(
        count(&sh, "SELECT SUM(input_tokens) FROM token_usage"),
        220,
        "both measured in full"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Run one tick from `seen` at the wall clock, returning the new watermark.
fn tick(
    sh: &Shared,
    seen: i64,
    retries: &mut HashMap<(String, String), (jiff::Timestamp, i64)>,
) -> i64 {
    attribution_tick(
        sh,
        seen,
        crate::clock::now(),
        &attribution::attribute_one,
        &mut ErrorTransition::default(),
        retries,
    )
    .unwrap()
}

/// D276: a task-only import can make a `done` the log already held
/// eligible, by bringing in the task row it names. The import appends
/// `import` rows and no `done`, and the next tick must still rebuild.
#[test]
fn a_task_only_import_makes_an_already_logged_done_attributable() {
    let src = Engine::open_in_memory().unwrap();
    src.task_add(&json!({ "title": "elsewhere" })).unwrap();
    src.task_done(&json!({ "ref": 1, "client": "cursor" }))
        .unwrap();
    let doc = src.store_export(&json!({})).unwrap();

    let sh = shared(Engine::open_in_memory().unwrap());
    let mut events_only = doc.clone();
    events_only["tasks"] = json!([]);
    {
        let g = lock_recover(&sh.engine);
        g.store_import(&events_only).unwrap();
    }
    let mut retries = HashMap::new();
    let seen = tick(&sh, -1, &mut retries);
    assert_eq!(count(&sh, N_ATTRIBUTED), 0, "no task row, no candidate yet");

    let mut tasks_only = doc;
    tasks_only["events"] = json!([]);
    {
        let g = lock_recover(&sh.engine);
        g.store_import(&tasks_only).unwrap();
    }
    tick(&sh, seen, &mut retries);
    assert_eq!(
        count(&sh, N_ATTRIBUTED),
        1,
        "the imported task's logged done is attributed without a restart"
    );
}

/// D276: a recurrence fold (D191) moves the dropped copy's events under the
/// kept one, which can give a `done` already in the log a session start to
/// fall back on (D247). It rewrites rows in place, inside an import, so the
/// next tick must still rebuild.
#[test]
fn a_recurrence_fold_that_gives_a_logged_done_a_session_is_attributed() {
    let sh = shared(Engine::open_in_memory().unwrap());
    let (kept, twin) = {
        let g = lock_recover(&sh.engine);
        let r = g
            .task_add(&json!({ "title": "R", "recurrence": "every 3 days", "due": "2026-09-25T00:00:00Z" }))
            .unwrap();
        let r_id = r["id"].as_str().unwrap().to_string();
        g.task_done(&json!({ "ref": r_id })).unwrap();
        let kept: String = g
            .conn()
            .query_row(
                "SELECT id FROM tasks WHERE spawned_from = ?1",
                [&r_id],
                |row| row.get(0),
            )
            .unwrap();
        // A legacy same-slot twin, the pair the next import folds.
        let twin = crate::clock::uuid_v7().to_string();
        g.conn()
            .execute_batch(&format!(
                "CREATE TEMP TABLE twin AS SELECT * FROM tasks WHERE id = '{kept}'; \
                 UPDATE twin SET id = '{twin}', short_id = 1000; \
                 INSERT INTO tasks SELECT * FROM twin; DROP TABLE twin;"
            ))
            .unwrap();
        (kept, twin)
    };
    {
        let g = lock_recover(&sh.engine);
        // The session lands on the twin; the plain `done` on the kept copy.
        g.task_start(&json!({ "ref": twin, "session_id": "s-fold", "client": "cursor" }))
            .unwrap();
        g.task_stop(&json!({ "ref": twin })).unwrap();
        g.task_done(&json!({ "ref": kept })).unwrap();
    }
    let mut retries = HashMap::new();
    let seen = tick(&sh, -1, &mut retries);
    let banked_for_kept = |sh: &Shared| {
        let g = lock_recover(&sh.engine);
        g.conn()
            .query_row(
                "SELECT COUNT(*) FROM events WHERE op = 'tokens.attributed' AND entity_id = ?1",
                [&kept],
                |r| r.get::<_, i64>(0),
            )
            .unwrap()
    };
    assert_eq!(banked_for_kept(&sh), 0, "a plain done with no session");

    let other = Engine::open_in_memory().unwrap();
    other.task_add(&json!({ "title": "unrelated" })).unwrap();
    let folded = {
        let g = lock_recover(&sh.engine);
        g.store_import(&other.store_export(&json!({})).unwrap())
            .unwrap()
    };
    assert_eq!(
        folded["deduplicated"].as_array().map(Vec::len),
        Some(1),
        "{folded}"
    );
    tick(&sh, seen, &mut retries);
    assert_eq!(
        banked_for_kept(&sh),
        1,
        "the fold's session is attributed without a restart"
    );
}

/// D276: a write that appends no `done` or `import` cannot create a
/// candidate, so the tick after it adopts the new watermark without
/// rebuilding the pending set. A rebuild would prune `retries` down to what
/// is still pending; the entry for the task another writer just banked
/// surviving is the proof that none ran. The next `done` still rebuilds,
/// and the waiting entry is pruned then.
#[test]
fn a_write_that_appends_no_done_does_not_rebuild_the_pending_set() {
    let sh = shared(Engine::open_in_memory().unwrap());
    let dir = attr_test_dir("no-done");
    let late = dir.join("late.jsonl");
    let a = add_task(&sh, "waiting");
    complete(
        &sh,
        json!({ "ref": a, "client": "claude-code", "transcript_path": late.to_string_lossy() }),
    );

    let mut errors = ErrorTransition::default();
    let mut retries = HashMap::new();
    let t0 = crate::clock::now();
    let seen = attribution_tick(
        &sh,
        -1,
        t0,
        &attribution::attribute_one,
        &mut errors,
        &mut retries,
    )
    .unwrap();
    assert_eq!(retries.len(), 1, "the transcript is not there yet");

    // Another writer banks the waiting task: no `done` in it.
    {
        let low =
            json!({ "ref": a, "source": "log-parse", "tool": "claude-code", "confidence": "low" });
        lock_recover(&sh.engine).token_attribute(&low).unwrap();
    }
    let cur = {
        let g = lock_recover(&sh.engine);
        max_event_rowid(&g).unwrap()
    };
    assert_ne!(cur, seen, "the log moved");

    let soon = t0 + jiff::SignedDuration::from_millis(500);
    let seen = attribution_tick(
        &sh,
        seen,
        soon,
        &attribution::attribute_one,
        &mut errors,
        &mut retries,
    )
    .unwrap();
    assert_eq!(seen, cur, "the watermark moves past rows with no done");
    assert_eq!(
        retries.len(),
        1,
        "no rebuild ran: one would have pruned the banked task's retry"
    );

    // A `done` after the skip is still seen.
    let b = add_task(&sh, "cursor work");
    complete(&sh, json!({ "ref": b, "client": "cursor" }));
    attribution_tick(
        &sh,
        seen,
        soon,
        &attribution::attribute_one,
        &mut errors,
        &mut retries,
    )
    .unwrap();
    assert_eq!(count(&sh, N_ATTRIBUTED), 2, "the new completion is banked");
    assert!(retries.is_empty(), "the rebuild pruned the banked task");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_write_is_retried_once_due() {
    let sh = shared(Engine::open_in_memory().unwrap());
    let dir = attr_test_dir("flaky");
    let path = dir.join("session.jsonl");
    let id = add_task(&sh, "ship it");
    let in_window = crate::clock::now().to_string();
    std::fs::write(&path, transcript(&in_window)).unwrap();
    complete(
        &sh,
        json!({ "ref": id, "client": "claude-code", "transcript_path": path.to_string_lossy() }),
    );

    // The parse succeeds; only the store write fails the first time, the way
    // a busy-timeout would. The measurement must not be lost.
    let calls = AtomicUsize::new(0);
    let flaky = move |e: &Engine,
                      pa: &attribution::PendingAttribution,
                      res: &attribution::AttributionResult|
          -> Result<bool, ApiError> {
        if calls.fetch_add(1, Ordering::Relaxed) == 0 {
            return Err(ApiError::internal("db busy"));
        }
        attribution::attribute_one(e, pa, res)
    };

    let mut errors = ErrorTransition::default();
    let mut retries = HashMap::new();
    let now = crate::clock::now();
    let seen = attribution_tick(&sh, -1, now, &flaky, &mut errors, &mut retries).unwrap();
    assert_eq!(retries.len(), 1, "a failed write is retried");
    assert_eq!(count(&sh, N_ATTRIBUTED), 0, "nothing recorded yet");

    let due = now + jiff::SignedDuration::from_secs(ATTRIBUTION_RETRY_FIRST_SECS);
    attribution_tick(&sh, seen, due, &flaky, &mut errors, &mut retries).unwrap();
    assert_eq!(
        count(&sh, N_MEASUREMENTS),
        1,
        "the retry lands the measurement"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
