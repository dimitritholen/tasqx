use serde_json::json;

use super::*;
use crate::attribution::tests::{
    compute_attribution, fallback_dir, tick_input, ts, with_isolated_roots, DISCOVERY_ENV,
};
use crate::attribution::{compute_attribution_sessions, FallbackSession, PendingAttribution};
use crate::engine::Engine;
use crate::tokens::{CONFIDENCE_HIGH, SOURCE_LOG_PARSE};

/// D188 (a): a self-reported task is superseded by a transcript located
/// by its OWN `tasqx_complete_task` call — the stored measurement is the
/// parsed one, at HIGH confidence, with the transcript's own four buckets
/// in the window.
#[test]
fn a_self_report_is_superseded_by_a_transcript_that_records_its_own_complete_call() {
    let dir = std::env::temp_dir().join(format!(
        "tasqx-attr-located-complete-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let proj = dir.join("projects").join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(
        proj.join("sess-1.jsonl"),
        [
            r#"{"type":"assistant","timestamp":"2026-07-24T10:05:00Z","message":{"id":"m1","usage":{"input_tokens":400,"output_tokens":105000,"cache_read_input_tokens":43000000,"cache_creation_input_tokens":0}}}"#.to_string(),
            r#"{"type":"assistant","timestamp":"2026-07-24T10:06:00Z","message":{"id":"m2","content":[{"type":"tool_use","name":"mcp__tasqx__tasqx_complete_task","input":{"ref":42}}]}}"#.to_string(),
        ]
        .join("\n"),
    )
    .unwrap();

    let pa = PendingAttribution {
        task_id: "uuid-42".into(),
        short_id: 42,
        window_start: "2026-07-24T10:00:00Z".into(),
        window_end: "2026-07-24T10:10:00Z".into(),
        client: Some("claude-code".into()),
        transcript_path: None,
        session_id: None,
        otel_samples: Vec::new(),
        otel_tool: None,
        self_reported: true,
        foreign_windows: vec![],
        consumed_sample_ids: HashSet::new(),
    };

    let _guard = DISCOVERY_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let r = with_isolated_roots(&dir, || {
        compute_attribution(&pa, ts("2026-07-24T11:05:00Z"))
    });
    let _ = std::fs::remove_dir_all(&dir);

    let r = r.expect("a located transcript must supersede the self-report, not error");
    assert!(r.found, "the located transcript's usage must be banked");
    assert_eq!(r.source, SOURCE_LOG_PARSE);
    assert_eq!(r.confidence, CONFIDENCE_HIGH);
    assert_eq!(r.totals.input, 400);
    assert_eq!(r.totals.output, 105_000);
    assert_eq!(r.totals.cache_read, 43_000_000);
}

/// D188 (b): a session's subagent transcripts are part of ONE session and
/// counted exactly once — not zero (missed) and not twice (also picked up
/// as an independent top-level candidate by the discovery walk).
#[test]
fn a_located_sessions_subagent_transcript_is_counted_exactly_once() {
    let dir = std::env::temp_dir().join(format!(
        "tasqx-attr-located-subagent-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let proj = dir.join("projects").join("proj");
    let subagents = proj.join("sess-1").join("subagents");
    std::fs::create_dir_all(&subagents).unwrap();
    std::fs::write(
        proj.join("sess-1.jsonl"),
        [
            r#"{"type":"assistant","timestamp":"2026-07-24T10:05:00Z","message":{"id":"m1","usage":{"input_tokens":100,"output_tokens":200,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}"#.to_string(),
            r#"{"type":"assistant","timestamp":"2026-07-24T10:06:00Z","message":{"id":"m2","content":[{"type":"tool_use","name":"mcp__tasqx__tasqx_complete_task","input":{"ref":42}}]}}"#.to_string(),
        ]
        .join("\n"),
    )
    .unwrap();
    std::fs::write(
        subagents.join("agent-1.jsonl"),
        r#"{"type":"assistant","timestamp":"2026-07-24T10:07:00Z","message":{"id":"a1","usage":{"input_tokens":10,"output_tokens":20,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}"#,
    )
    .unwrap();

    let pa = PendingAttribution {
        task_id: "uuid-42".into(),
        short_id: 42,
        window_start: "2026-07-24T10:00:00Z".into(),
        window_end: "2026-07-24T10:10:00Z".into(),
        client: Some("claude-code".into()),
        transcript_path: None,
        session_id: None,
        otel_samples: Vec::new(),
        otel_tool: None,
        self_reported: false,
        foreign_windows: vec![],
        consumed_sample_ids: HashSet::new(),
    };

    let _guard = DISCOVERY_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let r = with_isolated_roots(&dir, || {
        compute_attribution(&pa, ts("2026-07-24T11:05:00Z"))
    });
    let _ = std::fs::remove_dir_all(&dir);

    let r = r.expect("a located session with a subagent file must not error");
    assert_eq!(r.confidence, CONFIDENCE_HIGH);
    assert_eq!(
        r.samples, 2,
        "main file's usage line plus the subagent's, once each"
    );
    assert_eq!(
        r.totals.input, 110,
        "100 (main) + 10 (subagent), not doubled"
    );
    assert_eq!(r.totals.output, 220);
}

/// D188 (e): a `Bash` `tool_use` running `tasqx done <id>` locates the
/// transcript exactly like an MCP `tasqx_complete_task` call would.
#[test]
fn a_bash_tasqx_done_call_locates_the_transcript() {
    let dir = std::env::temp_dir().join(format!(
        "tasqx-attr-located-bash-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let proj = dir.join("projects").join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(
        proj.join("sess-1.jsonl"),
        [
            r#"{"type":"assistant","timestamp":"2026-07-24T10:05:00Z","message":{"id":"m1","usage":{"input_tokens":7,"output_tokens":9,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}"#.to_string(),
            r#"{"type":"assistant","timestamp":"2026-07-24T10:06:00Z","message":{"id":"m2","content":[{"type":"tool_use","name":"Bash","input":{"command":"tasqx done 42"}}]}}"#.to_string(),
        ]
        .join("\n"),
    )
    .unwrap();

    let pa = PendingAttribution {
        task_id: "uuid-42".into(),
        short_id: 42,
        window_start: "2026-07-24T10:00:00Z".into(),
        window_end: "2026-07-24T10:10:00Z".into(),
        client: Some("claude-code".into()),
        transcript_path: None,
        session_id: None,
        otel_samples: Vec::new(),
        otel_tool: None,
        self_reported: false,
        foreign_windows: vec![],
        consumed_sample_ids: HashSet::new(),
    };

    let _guard = DISCOVERY_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let r = with_isolated_roots(&dir, || {
        compute_attribution(&pa, ts("2026-07-24T11:05:00Z"))
    });
    let _ = std::fs::remove_dir_all(&dir);

    let r = r.expect("a Bash `tasqx done` call must locate the transcript");
    assert_eq!(r.confidence, CONFIDENCE_HIGH);
    assert_eq!(r.totals.input, 7);
    assert_eq!(r.totals.output, 9);
}

/// Review finding on task #816: a false match was reachable through
/// `locate_transcripts_by_task_call` itself, not only through
/// `contains_task_call`'s own unit tests — a real `tasqx_complete_task`
/// call for this ref, hours outside the task's actual window, must not
/// locate this file.
#[test]
fn locate_by_call_ignores_a_ref_match_outside_the_window() {
    let dir = std::env::temp_dir().join(format!(
        "tasqx-attr-locate-far-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let proj = dir.join("projects").join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(
        proj.join("sess-1.jsonl"),
        r#"{"type":"assistant","timestamp":"2026-07-24T10:00:00Z","message":{"id":"m","content":[{"type":"tool_use","name":"mcp__tasqx__tasqx_complete_task","input":{"ref":42}}]}}"#,
    )
    .unwrap();

    let _guard = DISCOVERY_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let files = with_isolated_roots(&dir, || {
        locate_transcripts_by_task_call(
            Parser::ClaudeCode,
            "42",
            "uuid-x",
            "2026-07-24T06:00:00Z",
            "2026-07-24T06:05:00Z",
        )
    });
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        files.is_empty(),
        "a call hours outside the window must not locate: {files:?}"
    );
}

/// Review finding on task #816: a Bash run against a scratch `TASQX_DB`
/// (the dev-build shape `CONTRIBUTING.md` requires) must not locate a
/// file as though it were the real daemon completing this task.
#[test]
fn locate_by_call_ignores_a_bash_run_against_a_scratch_db() {
    let dir = std::env::temp_dir().join(format!(
        "tasqx-attr-locate-scratch-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let proj = dir.join("projects").join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(
        proj.join("sess-1.jsonl"),
        r#"{"type":"assistant","timestamp":"2026-07-24T10:06:00Z","message":{"id":"m","content":[{"type":"tool_use","name":"Bash","input":{"command":"TASQX_DB=/tmp/x tasqx --no-daemon done 42"}}]}}"#,
    )
    .unwrap();

    let _guard = DISCOVERY_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let files = with_isolated_roots(&dir, || {
        locate_transcripts_by_task_call(
            Parser::ClaudeCode,
            "42",
            "uuid-x",
            "2026-07-24T10:00:00Z",
            "2026-07-24T10:10:00Z",
        )
    });
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        files.is_empty(),
        "a scratch-store run must not locate: {files:?}"
    );
}

/// D247: a fallback task is never a located neighbour. Agent A, working
/// on task A in its own session, runs a plain `tasqx done B` for work done
/// in session s2; that call in A's transcript is no evidence that B read
/// A's samples, so A's usage stays A's.
#[test]
fn a_plain_done_called_from_another_agents_session_does_not_contest_its_usage() {
    let dir = fallback_dir("fallback-not-located");
    let engine = Engine::open_in_memory().unwrap();
    let add = |title: &str| {
        engine.task_add(&json!({ "title": title })).unwrap()["short_id"]
            .as_i64()
            .unwrap()
    };
    let a = add("A");
    let b = add("B");
    engine.task_start(&json!({ "ref": a })).unwrap();
    engine
        .task_start(&json!({ "ref": b, "session_id": "s2", "client": "claude", "keep": true }))
        .unwrap();
    let at = crate::clock::now().to_string();
    let call = |msg: &str, command: String| {
        format!(
            r#"{{"type":"assistant","timestamp":"{at}","message":{{"id":"{msg}","content":[{{"type":"tool_use","name":"Bash","input":{{"command":"{command}"}}}}]}}}}"#
        )
    };
    std::fs::write(
        dir.join("projects").join("proj").join("agent-a.jsonl"),
        [
            format!(
                r#"{{"type":"assistant","timestamp":"{at}","message":{{"id":"u1","usage":{{"input_tokens":100,"output_tokens":1}}}}}}"#
            ),
            call("c1", format!("tasqx done {b}")),
            call("c2", format!("tasqx done {a}")),
        ]
        .join("\n"),
    )
    .unwrap();
    engine.task_done(&json!({ "ref": b })).unwrap();
    engine
        .task_done(&json!({ "ref": a, "client": "claude-code" }))
        .unwrap();

    let input = tick_input(&engine, &dir, a);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(input, 100, "A's usage, located by its own call, stays A's");
}

/// D247: a fallback entry is measured from its sessions, never located by
/// call. Here a plain `tasqx done 42` sits in another agent's transcript;
/// locating it would bill that agent's spend to the work.
#[test]
fn a_fallback_entry_is_not_located_by_call() {
    let dir = std::env::temp_dir().join(format!(
        "tasqx-attr-fallback-no-locate-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let proj = dir.join("projects").join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(
        proj.join("orchestrator.jsonl"),
        [
            r#"{"type":"assistant","timestamp":"2026-07-24T10:05:00Z","message":{"id":"m1","usage":{"input_tokens":7,"output_tokens":9}}}"#,
            r#"{"type":"assistant","timestamp":"2026-07-24T10:06:00Z","message":{"id":"m2","content":[{"type":"tool_use","name":"Bash","input":{"command":"tasqx done 42"}}]}}"#,
        ]
        .join("\n"),
    )
    .unwrap();
    std::fs::write(
        proj.join("work-s1.jsonl"),
        r#"{"type":"assistant","timestamp":"2026-07-24T10:04:00Z","message":{"id":"w1","usage":{"input_tokens":100,"output_tokens":1}}}"#,
    )
    .unwrap();
    let pa = PendingAttribution {
        task_id: "uuid-42".into(),
        short_id: 42,
        window_start: "2026-07-24T10:00:00Z".into(),
        window_end: "2026-07-24T10:10:00Z".into(),
        client: Some("claude".into()),
        transcript_path: None,
        session_id: None,
        otel_samples: Vec::new(),
        otel_tool: None,
        self_reported: false,
        foreign_windows: vec![],
        consumed_sample_ids: HashSet::new(),
    };

    let _guard = DISCOVERY_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let r = with_isolated_roots(&dir, || {
        compute_attribution_sessions(
            &pa,
            &[],
            &[FallbackSession {
                session_id: "work-s1".into(),
                client: Some("claude".into()),
                foreign_windows: vec![],
                otel_samples: Vec::new(),
                otel_tool: None,
            }],
            ts("2026-07-24T11:05:00Z"),
        )
    });
    let _ = std::fs::remove_dir_all(&dir);
    let r = r.expect("discovery terminates");
    assert_eq!(
        r.totals.input, 100,
        "the work session, not the orchestrator"
    );
}
