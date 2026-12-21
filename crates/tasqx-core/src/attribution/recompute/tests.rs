use std::collections::HashMap;

use serde_json::json;

use super::*;
use crate::attribution::correlation::DoneInfo;
use crate::attribution::tests::{count_rows, with_isolated_roots, DISCOVERY_ENV};
use crate::attribution::{attribute_one, compute_attribution_sessions, pending_with_sessions};
use crate::engine::Engine;

fn scan_info(canon: &Path, client: &str, completed: &str) -> DoneInfo {
    DoneInfo {
        completed: completed.to_string(),
        client: Some(client.to_string()),
        transcript_path: Some(canon.to_string_lossy().into_owned()),
        session_id: None,
        fallback_sessions: Vec::new(),
        fallback_start: None,
        self_reported: false,
        attributed: true,
        canon_path: Some(canon.to_path_buf()),
        open: false,
    }
}

#[test]
fn own_claims_scope_the_out_of_window_contest_count() {
    let dir = std::env::temp_dir().join(format!("tasqx-attr-own-{}", crate::clock::uuid_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.jsonl");
    let line = |ts: &str, id: &str| {
        format!(
            r#"{{"timestamp":"{ts}","message":{{"id":"{id}","model":"m","usage":{{"input_tokens":1,"output_tokens":1}}}}}}"#
        )
    };
    // `mine` is in task A's window. `taken` sits after it, inside B's
    // window. `stray` sits there too but was never A's evidence.
    let content = [
        line("2026-07-24T10:30:00Z", "mine"),
        line("2026-07-24T12:10:00Z", "taken"),
        line("2026-07-24T12:20:00Z", "stray"),
    ]
    .join("\n");
    std::fs::write(&path, content).unwrap();

    let mut correlated = HashMap::new();
    correlated.insert(
        "a".to_string(),
        scan_info(&path, "claude-code", "2026-07-24T11:00:00Z"),
    );
    correlated.insert(
        "b".to_string(),
        scan_info(&path, "claude-code", "2026-07-24T13:00:00Z"),
    );
    let scan = WindowScan {
        correlated,
        starts: HashMap::new(),
        meta: HashMap::new(),
        windows: vec![
            (
                "a".into(),
                "2026-07-24T10:00:00Z".into(),
                "2026-07-24T11:00:00Z".into(),
            ),
            (
                "b".into(),
                "2026-07-24T12:00:00Z".into(),
                "2026-07-24T13:00:00Z".into(),
            ),
        ],
    };
    let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<HashSet<_>>();
    let contested = |own: &HashSet<String>| {
        recompute_measurement(&scan, "a", &HashSet::new(), own)
            .unwrap()
            .contested
    };

    // A pre-upgrade bank (no recorded ids) gets the broad reading.
    assert_eq!(contested(&HashSet::new()), 2);
    // Only the ids the bank recorded can testify to a taking.
    assert_eq!(contested(&ids(&["mine", "taken"])), 1);
    assert_eq!(
        contested(&ids(&["mine"])),
        0,
        "a never-banked sample is not contested"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// D247: `tokens.recompute` does not locate a fallback task either, even
/// when the tick found nothing in its sessions.
#[test]
fn recompute_does_not_locate_a_fallback_task() {
    let dir = std::env::temp_dir().join(format!(
        "tasqx-attr-fallback-recompute-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let proj = dir.join("projects").join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let engine = Engine::open_in_memory().unwrap();
    let id = engine.task_add(&json!({ "title": "t" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    engine
        .task_start(&json!({ "ref": id, "session_id": "gone", "client": "claude" }))
        .unwrap();
    let at = crate::clock::now().to_string();
    std::fs::write(
        proj.join("orchestrator.jsonl"),
        [
            format!(
                r#"{{"type":"assistant","timestamp":"{at}","message":{{"id":"m1","usage":{{"input_tokens":7,"output_tokens":9}}}}}}"#
            ),
            format!(
                r#"{{"type":"assistant","timestamp":"{at}","message":{{"id":"m2","content":[{{"type":"tool_use","name":"Bash","input":{{"command":"tasqx done {id}"}}}}]}}}}"#
            ),
        ]
        .join("\n"),
    )
    .unwrap();
    engine.task_done(&json!({ "ref": id })).unwrap();

    let _guard = DISCOVERY_ENV.lock().unwrap_or_else(|e| e.into_inner());
    with_isolated_roots(&dir, || {
        for (pa, neighbours, sessions) in &pending_with_sessions(&engine).unwrap() {
            let r = compute_attribution_sessions(pa, neighbours, sessions, crate::clock::now())
                .unwrap();
            assert!(!r.found, "session `gone` has no transcript");
            attribute_one(&engine, pa, &r).unwrap();
        }
        engine
            .token_recompute(&json!({ "dry_run": false }))
            .unwrap();
    });
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(count_rows(&engine, "SELECT COUNT(*) FROM token_usage"), 0);
}
