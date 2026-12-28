use serde_json::json;

use super::*;
use crate::attribution::tests::{
    compute_attribution, count_rows, done_payload, fallback_dir, pending_entries, tick_input, ts,
    with_isolated_roots, DISCOVERY_ENV,
};
use crate::attribution::{attribute_one, compute_attribution_sessions, pending_with_sessions};
use crate::tokens::{CONFIDENCE_HIGH, SOURCE_LOG_PARSE};

#[test]
fn a_pending_task_carries_the_windows_of_attributed_neighbours_on_the_same_transcript() {
    // Task A: started 09:46:53, done 10:01:44, transcript /tmp/t.jsonl,
    // ALREADY attributed (its `tokens.attributed` marker landed on an
    // earlier tick, so it has left the queue). Task B: started 09:46:53,
    // done 09:49:37, same transcript, unattributed. B must still see A's
    // window as foreign — co-pending entries alone are race-dependent.
    let engine = Engine::open_in_memory().unwrap();
    let a = engine.task_add(&json!({ "title": "a" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    let b = engine.task_add(&json!({ "title": "b" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    engine.task_start(&json!({ "ref": a })).unwrap();
    engine
        .task_done(&json!({
            "ref": a, "client": "claude-code", "transcript_path": "/tmp/t.jsonl"
        }))
        .unwrap();
    engine.task_start(&json!({ "ref": b })).unwrap();
    engine
        .task_done(&json!({
            "ref": b, "client": "claude-code", "transcript_path": "/tmp/t.jsonl"
        }))
        .unwrap();
    engine
        .token_attribute(&json!({
            "ref": a, "source": SOURCE_LOG_PARSE, "tool": "claude-code", "confidence": "low"
        }))
        .unwrap();

    // Pin the windows to the field-observed instants so the assertion is
    // exact rather than clock-dependent.
    let a_id: String = engine
        .conn()
        .query_row("SELECT id FROM tasks WHERE short_id = ?1", [a], |r| {
            r.get(0)
        })
        .unwrap();
    let b_id: String = engine
        .conn()
        .query_row("SELECT id FROM tasks WHERE short_id = ?1", [b], |r| {
            r.get(0)
        })
        .unwrap();
    for (id, started, done_payload) in [
        (
            &a_id,
            "2026-07-25T09:46:53Z",
            r#"{"completed":"2026-07-25T10:01:44Z","client":"claude-code","transcript_path":"/tmp/t.jsonl"}"#,
        ),
        (
            &b_id,
            "2026-07-25T09:46:53Z",
            r#"{"completed":"2026-07-25T09:49:37Z","client":"claude-code","transcript_path":"/tmp/t.jsonl"}"#,
        ),
    ] {
        engine
            .conn()
            .execute(
                "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'start'",
                (format!(r#"{{"interval_started":"{started}"}}"#), id),
            )
            .unwrap();
        engine
            .conn()
            .execute(
                "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'done'",
                (done_payload, id),
            )
            .unwrap();
    }

    let pending = pending_entries(&engine).unwrap();
    assert_eq!(pending.len(), 1, "A is attributed; only B is pending");
    let pa = &pending[0];
    assert_eq!(pa.short_id, b);
    assert_eq!(
        pa.foreign_windows,
        vec![(
            "2026-07-25T09:46:53Z".to_string(),
            "2026-07-25T10:01:44Z".to_string()
        )],
        "B carries A's window even though A already left the queue"
    );
}

/// D50 for located transcripts (PR #149 review): two concurrently active
/// tasks in ONE Claude Code session carry no `transcript_path` or
/// `session_id`, so the done-payload join never saw them share a source.
/// Once each is located to the same file, that file IS their shared
/// source: samples inside both windows bank for neither, the rest bank
/// normally.
#[test]
fn two_tasks_located_to_one_session_contest_their_overlap() {
    let engine = Engine::open_in_memory().unwrap();
    let mut ids = Vec::new();
    for title in ["a", "b"] {
        let sid = engine.task_add(&json!({ "title": title })).unwrap()["short_id"]
            .as_i64()
            .unwrap();
        engine.task_start(&json!({ "ref": sid })).unwrap();
        engine
            .task_done(&json!({ "ref": sid, "client": "claude-code" }))
            .unwrap();
        let id: String = engine
            .conn()
            .query_row("SELECT id FROM tasks WHERE short_id = ?1", [sid], |r| {
                r.get(0)
            })
            .unwrap();
        ids.push((sid, id));
    }
    // A: 10:00-10:30, B: 10:20-10:50 — they overlap on 10:20-10:30.
    for ((_, id), (started, completed)) in ids.iter().zip([
        ("2026-07-24T10:00:00Z", "2026-07-24T10:30:00Z"),
        ("2026-07-24T10:20:00Z", "2026-07-24T10:50:00Z"),
    ]) {
        engine
            .conn()
            .execute(
                "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'start'",
                (json!({ "interval_started": started }).to_string(), id),
            )
            .unwrap();
        engine
            .conn()
            .execute(
                "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'done'",
                (
                    json!({ "completed": completed, "client": "claude-code" }).to_string(),
                    id,
                ),
            )
            .unwrap();
    }
    let (a, b) = (ids[0].0, ids[1].0);

    let dir = std::env::temp_dir().join(format!(
        "tasqx-attr-located-contest-{}",
        crate::clock::uuid_v7()
    ));
    let proj = dir.join("projects").join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let usage = |ts: &str, id: &str, input: u64| {
        json!({"type": "assistant", "timestamp": ts, "message": {"id": id, "usage": {
            "input_tokens": input, "output_tokens": 0,
            "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0}}})
        .to_string()
    };
    let complete = |ts: &str, id: &str, r: i64| {
        json!({"type": "assistant", "timestamp": ts, "message": {"id": id, "content": [
            {"type": "tool_use", "name": "mcp__tasqx__tasqx_complete_task",
             "input": {"ref": r}}]}})
        .to_string()
    };
    std::fs::write(
        proj.join("sess.jsonl"),
        [
            usage("2026-07-24T10:10:00Z", "m-a", 1),
            usage("2026-07-24T10:25:00Z", "m-both", 100),
            complete("2026-07-24T10:30:00Z", "c-a", a),
            usage("2026-07-24T10:40:00Z", "m-b", 10),
            complete("2026-07-24T10:50:00Z", "c-b", b),
        ]
        .join("\n"),
    )
    .unwrap();

    let pending = pending_with_sessions(&engine).unwrap();
    assert_eq!(pending.len(), 2);
    let _guard = DISCOVERY_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let results: Vec<_> = with_isolated_roots(&dir, || {
        pending
            .iter()
            .map(|(pa, neighbours, sessions)| {
                compute_attribution_sessions(pa, neighbours, sessions, ts("2026-07-24T11:30:00Z"))
            })
            .collect()
    });
    let _ = std::fs::remove_dir_all(&dir);

    let got: Vec<(u64, &str)> = results
        .iter()
        .map(|r| {
            let r = r
                .as_ref()
                .expect("both tasks bank their uncontested samples");
            (r.totals.input, r.confidence)
        })
        .collect();
    assert_eq!(
        got,
        vec![(1, CONFIDENCE_HIGH), (10, CONFIDENCE_HIGH)],
        "the 10:25 sample inside both windows banks for neither"
    );
}

#[test]
fn tasks_on_different_transcripts_and_sessions_do_not_contest_each_other() {
    let engine = Engine::open_in_memory().unwrap();
    let a = engine.task_add(&json!({ "title": "a" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    let b = engine.task_add(&json!({ "title": "b" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    engine
        .task_done(&json!({
            "ref": a,
            "client": "claude-code",
            "transcript_path": "/tmp/a.jsonl",
            "session_id": "sess-a",
        }))
        .unwrap();
    engine
        .task_done(&json!({
            "ref": b,
            "client": "claude-code",
            "transcript_path": "/tmp/b.jsonl",
            "session_id": "sess-b",
        }))
        .unwrap();
    engine
        .token_attribute(&json!({
            "ref": a, "source": SOURCE_LOG_PARSE, "tool": "claude-code", "confidence": "low"
        }))
        .unwrap();

    let pending = pending_entries(&engine).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].short_id, b);
    assert!(
        pending[0].foreign_windows.is_empty(),
        "no shared transcript or session: nothing contests"
    );
}

/// Two spellings of one file — `dir/t.jsonl` and `dir/./t.jsonl` — parse
/// the same bytes, but a string comparison of `transcript_path` said they
/// shared nothing, so fully overlapping windows banked the same spend
/// twice in one tick. Paths must be compared by identity, not spelling.
#[test]
fn an_aliased_transcript_path_still_contests_the_same_file() {
    let dir = std::env::temp_dir().join(format!(
        "tasqx-attr-alias-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let transcript = dir.join("sess-1.jsonl");
    let canonical = transcript.to_string_lossy().into_owned();
    let aliased = format!("{}/./sess-1.jsonl", dir.to_string_lossy());
    std::fs::write(
        &transcript,
        r#"{"timestamp":"2026-07-25T10:10:00.000Z","message":{"id":"m","usage":{"input_tokens":1000,"output_tokens":2000}}}"#,
    )
    .unwrap();

    let engine = Engine::open_in_memory().unwrap();
    let a = engine.task_add(&json!({ "title": "A" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    let b = engine.task_add(&json!({ "title": "B" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    for (sid, p) in [(a, &canonical), (b, &aliased)] {
        engine.task_start(&json!({ "ref": sid })).unwrap();
        engine
            .task_done(&json!({ "ref": sid, "client": "claude-code", "transcript_path": p }))
            .unwrap();
    }
    let task_id = |sid: i64| -> String {
        engine
            .conn()
            .query_row("SELECT id FROM tasks WHERE short_id = ?1", [sid], |r| {
                r.get(0)
            })
            .unwrap()
    };
    // Fully overlapping windows [10:00, 10:30] on both tasks.
    for (id, p) in [(task_id(a), &canonical), (task_id(b), &aliased)] {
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
                (done_payload("2026-07-25T10:30:00Z", p), &id),
            )
            .unwrap();
    }

    let now = ts("2026-07-25T10:35:00Z");
    // BOUND AND COUNTED before anything is asserted about its members.
    //
    // Every real assertion below is either inside the loop or satisfied by
    // zero, so an empty set makes the whole test pass while measuring
    // nothing — and that was not a worry, it was the state this test shipped
    // in. Its `done` payloads used to be built with `format!` around an OS
    // path, which is malformed JSON on Windows (`C:\Users\…`), so on that
    // platform `pending_attributions_located` returned nothing, the loop ran zero
    // times and the test reported green. The payload is fixed now; this is
    // what stops the vacuity from coming back through some other door.
    let pending = pending_entries(&engine).unwrap();
    assert_eq!(
        pending.len(),
        2,
        "both completions must parse into pending attributions — a payload \
         that stops parsing makes every assertion below run zero times and \
         this test certify the double-billing it exists to catch"
    );
    for pa in &pending {
        assert_eq!(
            pa.foreign_windows.len(),
            1,
            "task #{} must see its alias-spelled neighbour as foreign",
            pa.short_id
        );
        if let Ok(r) = compute_attribution(pa, now) {
            attribute_one(&engine, pa, &r).unwrap();
        }
    }
    let tasks_billed = count_rows(
        &engine,
        "SELECT COUNT(DISTINCT task_id) FROM token_usage WHERE source='log-parse'",
    );
    // Exactly ZERO, and the exactness is the point rather than the number.
    //
    // The two windows fully overlap and both name the same file, so the
    // sample is CONTESTED — and a contested sample is banked by nobody, per
    // the rule this whole module is built on. Before paths were compared by
    // identity the two spellings looked like different files, nothing
    // contested, and both tasks banked the same spend: `tasks_billed` was 2.
    //
    // `< 2` was the loose way of writing that, and loose is what let the
    // vacuity hide: it is also satisfied by a test that measured nothing at
    // all. The count is pinned exactly; "nothing was measured" is now caught
    // by the `pending.len()` assertion above, where it belongs, rather than
    // by a bound here that cannot tell the two apart.
    assert_eq!(
        tasks_billed, 0,
        "the spend is contested by two windows naming one file, so nobody \
         may bank it; {tasks_billed} means the alias spelling was read as a \
         different file and the same spend was billed twice"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// #4191: a neighbour naming a fallback session's transcript by path,
/// with no session id, reads the same samples, so the fallback task
/// refuses its window and the spend is banked once, also when F's
/// latest start is a Codex session.
#[test]
fn a_neighbour_naming_a_fallback_sessions_transcript_by_path_contests_it() {
    for then_codex in [false, true] {
        assert_eq!(path_neighbour_total(then_codex), 100, "codex: {then_codex}");
    }
}

/// The tokens banked over F and N: F falls back to session s1, and N
/// names s1's transcript by path.
fn path_neighbour_total(then_codex: bool) -> i64 {
    let dir = fallback_dir("fallback-path-neighbour");
    let engine = Engine::open_in_memory().unwrap();
    let add = |title: &str| {
        engine.task_add(&json!({ "title": title })).unwrap()["short_id"]
            .as_i64()
            .unwrap()
    };
    let f = add("F");
    let n = add("N");
    engine
        .task_start(&json!({ "ref": f, "session_id": "s1", "client": "claude" }))
        .unwrap();
    if then_codex {
        engine.task_stop(&json!({ "ref": f })).unwrap();
        engine
            .task_start(&json!({ "ref": f, "session_id": "x1", "client": "codex" }))
            .unwrap();
    }
    engine
        .task_start(&json!({ "ref": n, "keep": true }))
        .unwrap();
    let transcript = dir.join("projects").join("proj").join("s1.jsonl");
    std::fs::write(
        &transcript,
        format!(
            r#"{{"timestamp":"{}","message":{{"id":"s1-m","usage":{{"input_tokens":100,"output_tokens":1}}}}}}"#,
            crate::clock::now()
        ),
    )
    .unwrap();
    engine
        .task_done(&json!({
            "ref": n,
            "client": "claude",
            "transcript_path": transcript.to_string_lossy(),
        }))
        .unwrap();
    engine.task_done(&json!({ "ref": f })).unwrap();

    tick_input(&engine, &dir, f);
    let _ = std::fs::remove_dir_all(&dir);
    count_rows(&engine, "SELECT SUM(input_tokens) FROM token_usage")
}

/// D247: a neighbour that shares one fallback session contests only that
/// session's samples. B reads session s1 and overlaps A's window; A's s2
/// spend in the overlap is A's alone. B names s1 on its own `done`, or
/// falls back to it from its start.
#[test]
fn a_neighbour_sharing_one_fallback_session_contests_only_that_session() {
    for b_falls_back in [false, true] {
        neighbour_contests_one_session(b_falls_back);
    }
}

fn neighbour_contests_one_session(b_falls_back: bool) {
    let dir = fallback_dir("fallback-contest");
    let engine = Engine::open_in_memory().unwrap();
    let add = |title: &str| {
        engine.task_add(&json!({ "title": title })).unwrap()["short_id"]
            .as_i64()
            .unwrap()
    };
    let a = add("A");
    let b = add("B");
    for session in ["s1", "s2"] {
        engine
            .task_start(&json!({ "ref": a, "session_id": session, "client": "claude" }))
            .unwrap();
        engine.task_stop(&json!({ "ref": a })).unwrap();
    }
    engine
        .task_start(&json!({ "ref": b, "session_id": "s1", "client": "claude" }))
        .unwrap();
    let at = crate::clock::now().to_string();
    let proj = dir.join("projects").join("proj");
    for (session, input) in [("s1", 100), ("s2", 20)] {
        std::fs::write(
            proj.join(format!("{session}.jsonl")),
            format!(
                r#"{{"timestamp":"{at}","message":{{"id":"{session}-m","usage":{{"input_tokens":{input},"output_tokens":1}}}}}}"#
            ),
        )
        .unwrap();
    }
    if b_falls_back {
        engine.task_done(&json!({ "ref": b })).unwrap();
    } else {
        engine
            .task_done(&json!({ "ref": b, "client": "claude", "session_id": "s1" }))
            .unwrap();
    }
    engine.task_done(&json!({ "ref": a })).unwrap();

    let input = tick_input(&engine, &dir, a);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        input, 20,
        "s2 is A's alone; s1 in the overlap is contested (B falls back: {b_falls_back})"
    );
}

fn ask(engine: &Engine, method: &str, params: serde_json::Value) {
    let call = json!({ "tasqx": "1", "method": method, "params": params });
    let answer = crate::handle_envelope(engine, &call.to_string());
    assert_eq!(answer["ok"], true, "{method}: {answer}");
}

fn scan(engine: &Engine) -> WindowScan {
    WindowScan::build(engine).unwrap()
}

/// An undone completion closed nothing: the task runs again, and its window is
/// open.
#[test]
fn an_undone_done_leaves_the_window_of_a_running_task_open() {
    let engine = Engine::open_in_memory().unwrap();
    let by = json!({ "ref": 1, "client": "claude-code", "transcript_path": "/tmp/t.jsonl" });
    ask(&engine, "task.add", json!({ "title": "a" }));
    ask(&engine, "task.start", by.clone());
    ask(&engine, "task.done", by.clone());
    ask(&engine, "event.revert", json!({}));
    let open = |scan: &WindowScan| scan.correlated.values().map(|d| d.open).collect::<Vec<_>>();
    assert_eq!(open(&scan(&engine)), [true]);
    ask(&engine, "task.done", by);
    assert_eq!(open(&scan(&engine)), [false]);
}

/// One start that another tool wrote wrongly, and an `undo` that names an event
/// of another task, change nothing for the tasks beside them.
#[test]
fn a_start_with_a_number_for_its_time_and_a_foreign_undo_break_nothing() {
    let engine = Engine::open_in_memory().unwrap();
    for n in [1, 2] {
        let by = json!({ "ref": n, "keep": true, "client": "claude-code", "transcript_path": "/tmp/t.jsonl" });
        ask(&engine, "task.add", json!({ "title": "t" }));
        ask(&engine, "task.start", by);
    }
    let sql = "UPDATE events SET payload = json_set(payload, '$.interval_started', 5) \
               WHERE op = 'start' AND entity_id = (SELECT id FROM tasks WHERE short_id = 1)";
    assert_eq!(engine.conn().execute(sql, []).unwrap(), 1);
    assert_eq!(scan(&engine).starts.len(), 2, "the number");
    let sql = "INSERT INTO events (id, entity, entity_id, op, payload, ts) \
               SELECT 'foreign', 'task', (SELECT id FROM tasks WHERE short_id = 2), 'undo', \
               json_object('reverted', id), ts FROM events \
               WHERE op = 'start' AND entity_id = (SELECT id FROM tasks WHERE short_id = 1)";
    assert_eq!(engine.conn().execute(sql, []).unwrap(), 1);
    assert_eq!(scan(&engine).starts.len(), 2, "the undo");
}
