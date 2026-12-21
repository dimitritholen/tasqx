use serde_json::json;

use super::*;
use crate::attribution::tests::{
    count_rows, fallback_dir, pending_sessions_for, sample, tick, tick_input,
};
use crate::engine::Engine;
use crate::tokens::SOURCE_OTEL;

/// D247: how two sessions' results combine, field by field.
#[test]
fn merging_two_sessions_results_adds_them_and_keeps_only_what_both_agree_on() {
    let result =
        |tool: &str, input: u64, source, confidence, model: Option<&str>, otel| AttributionResult {
            totals: TokenTotals {
                input,
                output: 1,
                cache_read: 2,
                cache_creation: 3,
                unsplit: 0,
            },
            samples: 1,
            tool: tool.into(),
            source,
            confidence,
            found: true,
            sample_ids: vec![format!("{tool}-{input}")],
            model: model.map(str::to_string),
            otel_disagreement: otel,
        };
    let claude = result("claude", 100, SOURCE_OTEL, CONFIDENCE_HIGH, Some("m"), None);
    let codex = result(
        "codex",
        20,
        SOURCE_LOG_PARSE,
        CONFIDENCE_LOW,
        Some("m"),
        Some(5),
    );
    let empty = AttributionResult::empty("gemini".into());

    assert_eq!(merge_results(claude.clone(), empty.clone()), claude);
    assert_eq!(merge_results(empty, claude.clone()), claude);

    let both = merge_results(claude.clone(), codex.clone());
    assert_eq!(both.totals.input, 120);
    assert_eq!(both.totals.cache_creation, 6);
    assert_eq!(both.samples, 2);
    assert_eq!(both.tool, "claude+codex");
    assert_eq!(both.source, SOURCE_LOG_PARSE, "sources disagree");
    assert_eq!(both.confidence, CONFIDENCE_LOW, "the lower one");
    assert_eq!(both.model.as_deref(), Some("m"), "both said m");
    assert_eq!(both.sample_ids, ["claude-100", "codex-20"]);
    assert_eq!(both.otel_disagreement, Some(5));
    assert_eq!(
        merge_results(codex.clone(), claude.clone()).confidence,
        CONFIDENCE_LOW,
        "the lower one, whichever side"
    );

    let again = merge_results(
        both,
        result("claude", 1, SOURCE_LOG_PARSE, CONFIDENCE_LOW, None, None),
    );
    assert_eq!(
        again.tool, "claude+codex",
        "a tool already named is not repeated"
    );
    assert_eq!(again.model, None, "the models disagree");
    assert_eq!(again.source, SOURCE_LOG_PARSE);
    assert_eq!(
        merge_results(claude.clone(), claude.clone()).source,
        SOURCE_OTEL,
        "an agreed source is kept"
    );
    assert_eq!(
        merge_results(claude.clone(), claude).otel_disagreement,
        None
    );
}

/// D247: each fallback session is read with its own client's parser. A
/// task worked with `--agent claude`, then `--agent codex`, then completed
/// plainly holds both sessions' spend, not only the Codex one.
#[test]
fn each_fallback_session_is_read_with_its_own_clients_parser() {
    let dir = fallback_dir("fallback-clients");
    let engine = Engine::open_in_memory().unwrap();
    let id = engine.task_add(&json!({ "title": "t" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    for (session, client) in [("c-s1", "claude"), ("x-s2", "codex")] {
        engine
            .task_start(&json!({ "ref": id, "session_id": session, "client": client }))
            .unwrap();
        engine.task_stop(&json!({ "ref": id })).unwrap();
    }
    let at = crate::clock::now().to_string();
    std::fs::write(
        dir.join("projects").join("proj").join("c-s1.jsonl"),
        format!(
            r#"{{"timestamp":"{at}","message":{{"id":"c1","usage":{{"input_tokens":100,"output_tokens":1}}}}}}"#
        ),
    )
    .unwrap();
    let codex = dir.join(".codex").join("sessions");
    std::fs::create_dir_all(&codex).unwrap();
    std::fs::write(
        codex.join("rollout-x-s2.jsonl"),
        [
            r#"{"type":"session_meta","payload":{"id":"x-s2"}}"#.to_string(),
            format!(
                r#"{{"timestamp":"{at}","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"input_tokens":20,"cached_input_tokens":0,"output_tokens":1,"reasoning_output_tokens":0,"total_tokens":21}},"last_token_usage":{{"input_tokens":20,"cached_input_tokens":0,"output_tokens":1,"reasoning_output_tokens":0,"total_tokens":21}}}}}}}}"#
            ),
        ]
        .join("\n"),
    )
    .unwrap();
    engine.task_done(&json!({ "ref": id })).unwrap();

    let input = tick_input(&engine, &dir, id);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(input, 120, "the Claude session and the Codex session");
}

/// D256: `tasqx work --agent codex` starts under a launcher id codex
/// never uses, and records codex's own id on a second start after codex
/// exits. The session is measured over the window from the first start,
/// so the spend made before the id was recorded is the task's.
#[test]
fn a_codex_id_recorded_after_the_session_measures_it_from_the_launch() {
    let dir = fallback_dir("codex-late-id");
    let engine = Engine::open_in_memory().unwrap();
    let id = engine.task_add(&json!({ "title": "t" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    engine
        .task_start(&json!({ "ref": id, "session_id": "launcher", "client": "codex" }))
        .unwrap();
    let at = crate::clock::now().to_string();
    engine.task_stop(&json!({ "ref": id })).unwrap();
    engine
        .task_start(&json!({ "ref": id, "session_id": "x-real", "client": "codex", "keep": true }))
        .unwrap();
    engine.task_stop(&json!({ "ref": id })).unwrap();
    let codex = dir.join(".codex").join("sessions");
    std::fs::create_dir_all(&codex).unwrap();
    std::fs::write(
        codex.join("rollout-x-real.jsonl"),
        [
            r#"{"type":"session_meta","payload":{"id":"x-real"}}"#.to_string(),
            format!(
                r#"{{"timestamp":"{at}","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"input_tokens":20,"cached_input_tokens":0,"output_tokens":1,"reasoning_output_tokens":0,"total_tokens":21}},"last_token_usage":{{"input_tokens":20,"cached_input_tokens":0,"output_tokens":1,"reasoning_output_tokens":0,"total_tokens":21}}}}}}}}"#
            ),
        ]
        .join("\n"),
    )
    .unwrap();
    engine.task_done(&json!({ "ref": id })).unwrap();

    let input = tick_input(&engine, &dir, id);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(input, 20, "the codex session, found by its own id");
}

/// D256: a `tasqx done` inside a codex work session whose hook is not
/// trusted carries `client: codex` and no session id. It is correlated
/// by client, and Codex discovery reads the rollouts over its window.
#[test]
fn a_client_only_codex_done_reads_the_rollouts_in_its_window() {
    let dir = fallback_dir("codex-client-only");
    let engine = Engine::open_in_memory().unwrap();
    let id = engine.task_add(&json!({ "title": "t" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    engine
        .task_start(&json!({ "ref": id, "session_id": "launcher", "client": "codex" }))
        .unwrap();
    let at = crate::clock::now().to_string();
    let codex = dir.join(".codex").join("sessions");
    std::fs::create_dir_all(&codex).unwrap();
    std::fs::write(
        codex.join("rollout-x-unknown.jsonl"),
        [
            r#"{"type":"session_meta","payload":{"id":"x-unknown"}}"#.to_string(),
            format!(
                r#"{{"timestamp":"{at}","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"input_tokens":30,"cached_input_tokens":0,"output_tokens":1,"reasoning_output_tokens":0,"total_tokens":31}},"last_token_usage":{{"input_tokens":30,"cached_input_tokens":0,"output_tokens":1,"reasoning_output_tokens":0,"total_tokens":31}}}}}}}}"#
            ),
        ]
        .join("\n"),
    )
    .unwrap();
    engine
        .task_done(&json!({ "ref": id, "client": "codex" }))
        .unwrap();

    let input = tick_input(&engine, &dir, id);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(input, 30, "the rollout in the window, by client alone");
}

/// Codex discovery given a session id never widens, as before D247: a
/// done naming a session no rollout matches reads nothing.
#[test]
fn codex_discovery_given_an_unmatched_session_id_reads_nothing() {
    let dir = fallback_dir("codex-unmatched");
    let engine = Engine::open_in_memory().unwrap();
    let id = engine.task_add(&json!({ "title": "t" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    engine.task_start(&json!({ "ref": id })).unwrap();
    let at = crate::clock::now().to_string();
    let codex = dir.join(".codex").join("sessions");
    std::fs::create_dir_all(&codex).unwrap();
    std::fs::write(
        codex.join("rollout-other.jsonl"),
        [
            r#"{"type":"session_meta","payload":{"id":"other"}}"#.to_string(),
            format!(
                r#"{{"timestamp":"{at}","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"input_tokens":20,"cached_input_tokens":0,"output_tokens":1,"reasoning_output_tokens":0,"total_tokens":21}},"last_token_usage":{{"input_tokens":20,"cached_input_tokens":0,"output_tokens":1,"reasoning_output_tokens":0,"total_tokens":21}}}}}}}}"#
            ),
        ]
        .join("\n"),
    )
    .unwrap();
    engine
        .task_done(&json!({ "ref": id, "client": "codex", "session_id": "nomatch" }))
        .unwrap();

    let input = tick_input(&engine, &dir, id);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(input, 0, "another session's rollout is never read");
}

/// D247: Gemini and Copilot discovery cannot narrow to a session, so two
/// fallback sessions of one of them read the same logs once, not twice.
#[test]
fn unscoped_discovery_runs_once_for_several_fallback_sessions() {
    assert_eq!(
        unscoped_input(None, &[100]),
        (100, None),
        "one log, read once"
    );
    assert_eq!(
        unscoped_input(Some(("g1", 7)), &[100]),
        (100, Some(7)),
        "g1 answered from telemetry without reading the log, so g2 reads it, and the log stands in for g1's telemetry"
    );
}

/// #4191: the logs hold every session's spend, telemetry included, so
/// for one unscoped tool the task gets the logs or the telemetry, never
/// both. g1's 100 reached the buffer and the log; g2 spent 20 more.
#[test]
fn unscoped_logs_replace_the_telemetry_they_also_hold() {
    for session in ["g1", "g2"] {
        assert_eq!(
            unscoped_input(Some((session, 100)), &[100, 20]),
            (120, Some(100)),
            "telemetry on {session}"
        );
    }
    assert_eq!(
        unscoped_input(Some(("g1", 7)), &[]),
        (7, None),
        "an empty log leaves the telemetry standing"
    );
    assert_eq!(
        unscoped_input(Some(("g1", 100)), &[20]),
        (100, None),
        "a log holding less than the telemetry missed it, so the telemetry stands"
    );
    assert_eq!(
        unscoped_input(Some(("g1", 101)), &[100]),
        (100, Some(101)),
        "a log holding exactly the telemetry's total (100 in, 1 out) replaces it"
    );
}

/// Two Gemini fallback sessions over one log of `log` api responses;
/// `telemetry` also buffers that many tokens of telemetry for a session.
/// Returns the stored input tokens and the passed-over telemetry.
fn unscoped_input(telemetry: Option<(&str, u64)>, log: &[u64]) -> (i64, Option<u64>) {
    let dir = fallback_dir("fallback-unscoped");
    let engine = Engine::open_in_memory().unwrap();
    let id = engine.task_add(&json!({ "title": "t" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    for session in ["g1", "g2"] {
        engine
            .task_start(&json!({ "ref": id, "session_id": session, "client": "gemini" }))
            .unwrap();
        engine.task_stop(&json!({ "ref": id })).unwrap();
    }
    let at = crate::clock::now().to_string();
    std::fs::create_dir_all(dir.join(".gemini")).unwrap();
    std::fs::write(
        dir.join(".gemini").join("telemetry.jsonl"),
        log.iter()
            .map(|input| format!(
                r#"{{"attributes":{{"event.name":"gemini_cli.api_response","event.timestamp":"{at}","input_token_count":{input},"output_token_count":1,"thoughts_token_count":0,"cached_content_token_count":0}}}}"#
            ))
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();
    if let Some((session, input)) = telemetry {
        engine
            .otlp_ingest(&[crate::otlp::OtlpSample {
                tool: "gemini".into(),
                session_id: Some(session.into()),
                sample: sample(&at, input, 0),
            }])
            .unwrap();
    }
    engine.task_done(&json!({ "ref": id })).unwrap();

    let results = tick(&engine, &dir);
    let _ = std::fs::remove_dir_all(&dir);
    let input = results.iter().map(|r| r.totals.input as i64).sum();
    (input, results.iter().find_map(|r| r.otel_disagreement))
}

/// D247: a reopened task's fallback window starts at the first session
/// start after its previous `done`, so a second completion in the same
/// session banks only what was spent since. Holds for every client, not
/// only those whose samples carry an id.
#[test]
fn a_reopened_task_falls_back_to_a_window_since_its_previous_done() {
    let dir = fallback_dir("fallback-reopen");
    let engine = Engine::open_in_memory().unwrap();
    let id = engine.task_add(&json!({ "title": "t" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    let transcript = dir.join("projects").join("proj").join("s1.jsonl");
    let line = |msg: &str, input: u64| {
        format!(
            r#"{{"timestamp":"{}","message":{{"id":"{msg}","usage":{{"input_tokens":{input},"output_tokens":1}}}}}}"#,
            crate::clock::now()
        )
    };
    let start = || {
        engine
            .task_start(&json!({ "ref": id, "session_id": "s1", "client": "claude" }))
            .unwrap();
    };

    start();
    std::fs::write(&transcript, line("m1", 100)).unwrap();
    engine.task_done(&json!({ "ref": id })).unwrap();
    assert_eq!(tick_input(&engine, &dir, id), 100);

    engine.task_reopen(&json!({ "ref": id })).unwrap();
    // Spent in the cycle's first interval, which is where its window starts.
    start();
    let both = format!(
        "{}\n{}",
        std::fs::read_to_string(&transcript).unwrap(),
        line("m2", 20)
    );
    std::fs::write(&transcript, both).unwrap();
    engine.task_stop(&json!({ "ref": id })).unwrap();
    start();
    engine.task_done(&json!({ "ref": id })).unwrap();
    assert_eq!(tick_input(&engine, &dir, id), 120, "100, then 20");

    engine
        .token_recompute(&json!({ "dry_run": false }))
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        count_rows(&engine, "SELECT SUM(input_tokens) FROM token_usage"),
        120,
        "recompute keeps it"
    );
}

/// D247: buffered telemetry for any of the fallback sessions is read, as
/// it is for a `done` that names its session.
#[test]
fn a_fallback_entry_reads_the_otel_buffer_of_every_session() {
    let engine = Engine::open_in_memory().unwrap();
    let id = engine.task_add(&json!({ "title": "t" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    for session in ["s1", "s2"] {
        engine
            .task_start(&json!({ "ref": id, "session_id": session, "client": "claude" }))
            .unwrap();
        engine.task_stop(&json!({ "ref": id })).unwrap();
        engine
            .otlp_ingest(&[crate::otlp::OtlpSample {
                tool: "claude-code".into(),
                session_id: Some(session.into()),
                sample: sample("2026-07-24T10:00:00Z", 1, 1),
            }])
            .unwrap();
    }
    engine.task_done(&json!({ "ref": id })).unwrap();
    let (_, sessions) = pending_sessions_for(&engine, id).unwrap();
    assert_eq!(sessions.len(), 2);
    for session in &sessions {
        assert_eq!(session.otel_samples.len(), 1, "{}", session.session_id);
        assert_eq!(session.otel_tool.as_deref(), Some("claude-code"));
    }
}
