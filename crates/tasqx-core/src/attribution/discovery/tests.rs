use std::collections::HashSet;

use super::*;
use crate::attribution::tests::{compute_attribution, ts, with_isolated_roots, DISCOVERY_ENV};
use crate::attribution::{compute_attribution_sessions, FallbackSession, PendingAttribution};
use crate::tokens::CONFIDENCE_HIGH;

/// The other half of #73's boundary: DISCOVERY finding nothing stays
/// terminal. Only an explicit `transcript_path` earns the retry.
///
/// The flush race is a property of a named file we were told to read: we know
/// which log the tokens will land in, so "not yet" is a real answer. A
/// discovery scan that came back empty has no such anchor — it means no
/// candidate file in the tool's default roots carried anything for this
/// window, and retrying that on every tick would keep every unattributable
/// task in the pending set until the deadline for no gain.
///
/// # The window is in 2020 on purpose
///
/// This is the DISCOVERY branch, so it scans the tool's default roots —
/// which on a developer's machine is their real `~/.claude`, full of live
/// transcripts. The window used to be a recent date, and on any machine that
/// had actually used Claude Code in that hour the scan found real samples
/// and `found` was true: the test failed on the maintainer's box and passed
/// on CI, where no such data exists.
///
/// A test whose result depends on the developer's own history is not a test.
/// 2020 is the fix the sibling `contested_discovery_*` already uses and for
/// the same reason — no real transcript can carry samples there — and it is
/// better than THIS test overriding `CLAUDE_CONFIG_DIR` itself, which would
/// need `unsafe` and mutate process-global state.
///
/// It is not enough on its own, and the next line says why rather than
/// leaving the paragraph reading as though the hazard were designed out.
/// The sibling's override IS live in this binary, and the transcript it
/// plants sits in exactly this window — so the race was serialised with
/// [`DISCOVERY_ENV`], not avoided.
#[test]
fn discovery_finding_nothing_stays_terminal_rather_than_retrying() {
    // Keeps the sibling's `$CLAUDE_CONFIG_DIR` override — whose planted
    // transcript sits in this very window — out of this scan. See
    // [`DISCOVERY_ENV`]. `with_isolated_roots` is not needed here: the
    // 2020 window protects location too, since `contains_task_call` now
    // requires the call's own line timestamp within `LOCATE_SLACK_SECS`
    // of the window it names, and no real transcript carries one there.
    let _guard = DISCOVERY_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let pa = PendingAttribution {
        task_id: "t".into(),
        short_id: 1,
        window_start: "2020-01-01T10:00:00Z".into(),
        window_end: "2020-01-01T11:00:00Z".into(),
        client: Some("claude-code".into()),
        // No explicit path: this is the discovery branch.
        transcript_path: None,
        session_id: None,
        otel_samples: Vec::new(),
        otel_tool: None,
        self_reported: false,
        foreign_windows: vec![],
        consumed_sample_ids: HashSet::new(),
    };
    let r = compute_attribution(&pa, ts("2020-01-01T11:05:00Z"))
        .expect("discovery must terminate, not retry");
    assert!(!r.found);
    assert_eq!(r.samples, 0);
}

/// Discovery doctrine holds even under contest: a DISCOVERY scan whose
/// only in-window samples are contested terminates on the first tick, like
/// every other discovery outcome. The contested-transient retry belongs to
/// the explicit-transcript path alone — without the gate, one contested
/// discovery sample flipped discovery from terminal-on-first-tick to a 24h
/// retry, keeping the task in the pending set for a day against the
/// deliberate one-shot doctrine.
#[test]
fn contested_discovery_samples_stay_terminal_rather_than_retrying() {
    let dir = std::env::temp_dir().join(format!(
        "tasqx-attr-contested-discovery-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    // A transcript under a CLAUDE_CONFIG_DIR override, so discovery finds
    // it. The window is in 2020 — no real transcript can hold samples
    // there, so the planted (contested) sample is the only in-window one.
    let proj = dir.join("projects").join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(
        proj.join("sess-1.jsonl"),
        r#"{"timestamp":"2020-01-01T10:10:00.000Z","message":{"id":"m","usage":{"input_tokens":1000,"output_tokens":2000}}}"#,
    )
    .unwrap();

    let pa = PendingAttribution {
        task_id: "t".into(),
        short_id: 1,
        window_start: "2020-01-01T10:00:00Z".into(),
        window_end: "2020-01-01T11:00:00Z".into(),
        client: Some("claude-code".into()),
        // No explicit path: this is the discovery branch.
        transcript_path: None,
        session_id: None,
        otel_samples: Vec::new(),
        otel_tool: None,
        self_reported: false,
        foreign_windows: vec![(
            "2020-01-01T10:05:00Z".to_string(),
            "2020-01-01T10:15:00Z".to_string(),
        )],
        consumed_sample_ids: HashSet::new(),
    };

    // Held across the whole override, so no other discovery scan in this
    // binary can see the planted root. See [`DISCOVERY_ENV`].
    // `with_isolated_roots` (moving `$HOME` too) is not needed here: the
    // 2020 window protects location the same way it protects blind
    // discovery, since `contains_task_call` requires the call's own line
    // timestamp within `LOCATE_SLACK_SECS` of the window it names.
    let _guard = DISCOVERY_ENV.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: restored below, and `DISCOVERY_ENV` keeps the only other
    // discovery test out for the duration.
    let prev = std::env::var_os("CLAUDE_CONFIG_DIR");
    unsafe { std::env::set_var("CLAUDE_CONFIG_DIR", &dir) };
    // Minutes after completion — where the explicit path would retry.
    let r = compute_attribution(&pa, ts("2020-01-01T11:05:00Z"));
    match prev {
        Some(v) => unsafe { std::env::set_var("CLAUDE_CONFIG_DIR", v) },
        None => unsafe { std::env::remove_var("CLAUDE_CONFIG_DIR") },
    }
    let _ = std::fs::remove_dir_all(&dir);

    let r = r.expect("contested discovery must terminate, not retry");
    assert!(!r.found, "the contested sample banks for no one");
    assert_eq!(r.samples, 0);
}

/// D247 (b): Claude discovery given a session id reads only the transcript
/// named for it, the way Codex discovery already narrows, so a second
/// Claude session running in the same window is not counted too.
#[test]
fn claude_discovery_given_a_session_id_reads_only_that_sessions_transcript() {
    let _guard = DISCOVERY_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!(
        "tasqx-attr-claude-narrow-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let proj = dir.join("projects").join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    for (session, input) in [("sess-a", 100), ("sess-b", 7)] {
        std::fs::write(
            proj.join(format!("{session}.jsonl")),
            format!(
                r#"{{"timestamp":"2020-01-01T10:10:00.000Z","message":{{"id":"{session}-m","usage":{{"input_tokens":{input},"output_tokens":1}}}}}}"#
            ),
        )
        .unwrap();
    }
    let pa = PendingAttribution {
        task_id: "t".into(),
        short_id: 1,
        window_start: "2020-01-01T10:00:00Z".into(),
        window_end: "2020-01-01T11:00:00Z".into(),
        client: Some("claude-code".into()),
        transcript_path: None,
        session_id: Some("sess-a".into()),
        otel_samples: Vec::new(),
        otel_tool: None,
        self_reported: false,
        foreign_windows: vec![],
        consumed_sample_ids: HashSet::new(),
    };
    let r = with_isolated_roots(&dir, || {
        compute_attribution(&pa, ts("2020-01-01T11:05:00Z"))
    });
    let _ = std::fs::remove_dir_all(&dir);
    let r = r.expect("discovery terminates");
    assert_eq!(r.totals.input, 100, "only sess-a's transcript is read");
    assert_eq!(r.samples, 1);
}

/// D247 (b), as amended on review: a Claude Code session id that names no
/// transcript (an MCP client may pass its own id) leaves discovery
/// unscoped, as before; one that names a transcript keeps it scoped even
/// when that transcript has nothing in the window; and a fallback session
/// is never widened, since several of them would each count the window.
#[test]
fn claude_discovery_widens_only_when_no_transcript_matches_a_completions_session() {
    let _guard = DISCOVERY_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!(
        "tasqx-attr-claude-widen-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let proj = dir.join("projects").join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    for (session, ts, input) in [
        ("sess-a", "2020-01-01T10:10:00.000Z", 100),
        ("sess-b", "2020-01-01T10:10:00.000Z", 7),
        ("sess-old", "2019-01-01T10:10:00.000Z", 1),
    ] {
        std::fs::write(
            proj.join(format!("{session}.jsonl")),
            format!(
                r#"{{"timestamp":"{ts}","message":{{"id":"{session}-m","usage":{{"input_tokens":{input},"output_tokens":1}}}}}}"#
            ),
        )
        .unwrap();
    }
    let pa = |session: &str| PendingAttribution {
        task_id: "t".into(),
        short_id: 1,
        window_start: "2020-01-01T10:00:00Z".into(),
        window_end: "2020-01-01T11:00:00Z".into(),
        client: Some("claude-code".into()),
        transcript_path: None,
        session_id: Some(session.into()),
        otel_samples: Vec::new(),
        otel_tool: None,
        self_reported: false,
        foreign_windows: vec![],
        consumed_sample_ids: HashSet::new(),
    };
    let now = ts("2020-01-01T11:05:00Z");
    let (unmatched, empty_match, fallback) = with_isolated_roots(&dir, || {
        (
            compute_attribution(&pa("mcp-own-id"), now).unwrap(),
            compute_attribution(&pa("sess-old"), now).unwrap(),
            compute_attribution_sessions(
                &pa("mcp-own-id"),
                &[],
                &[FallbackSession {
                    session_id: "mcp-own-id".into(),
                    client: Some("claude".into()),
                    foreign_windows: vec![],
                    otel_samples: Vec::new(),
                    otel_tool: None,
                }],
                now,
            )
            .unwrap(),
        )
    });
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        unmatched.totals.input, 107,
        "no transcript matches: the whole window"
    );
    assert_eq!(
        empty_match.totals.input, 0,
        "a matching transcript keeps it scoped"
    );
    assert_eq!(
        fallback.totals.input, 0,
        "a fallback session is never widened"
    );
}

/// Review finding on task #816: the old `discover_candidates`-based
/// selection kept only the newest [`MAX_DISCOVERY_FILES`] files by mtime
/// — and a subagent file counted against that cap before being filtered
/// out, so a few busy days of subagent files could push any older task's
/// session out before it was ever read. Location must reach an older
/// session regardless of how much newer noise (subagent files included)
/// exists, bounded by `mtime >= window_start` instead of by recency rank.
#[test]
fn an_older_session_survives_more_than_max_discovery_files_of_newer_subagent_noise() {
    let dir = std::env::temp_dir().join(format!(
        "tasqx-attr-locate-old-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let proj = dir.join("projects").join("proj");
    std::fs::create_dir_all(&proj).unwrap();

    // An older session, well before "now" — the task it completed is a
    // backlog task the #817 backfill reaches long after the fact.
    let now = crate::clock::now();
    let old_start = now - jiff::SignedDuration::from_secs(7200); // 2h ago
    let old_end = now - jiff::SignedDuration::from_secs(6900); // 1h55m ago
    let old_call_ts = now - jiff::SignedDuration::from_secs(6960); // within slack of old_end
    let old_usage_ts = now - jiff::SignedDuration::from_secs(7080); // inside [old_start, old_end]
    let old_path = proj.join("old-sess.jsonl");
    std::fs::write(
        &old_path,
        [
            format!(
                r#"{{"type":"assistant","timestamp":"{old_usage_ts}","message":{{"id":"m1","usage":{{"input_tokens":55,"output_tokens":66,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}}}}"#
            ),
            format!(
                r#"{{"type":"assistant","timestamp":"{old_call_ts}","message":{{"id":"m2","content":[{{"type":"tool_use","name":"mcp__tasqx__tasqx_complete_task","input":{{"ref":42}}}}]}}}}"#
            ),
        ]
        .join("\n"),
    )
    .unwrap();
    // Explicitly backdate the file's own mtime to match its content: the
    // walk sees mtime, not the timestamps inside the file.
    let old_mtime = std::time::SystemTime::now() - std::time::Duration::from_secs(6960);
    // Opened for write: Windows needs FILE_WRITE_ATTRIBUTES to set a time.
    std::fs::OpenOptions::new()
        .write(true)
        .open(&old_path)
        .unwrap()
        .set_modified(old_mtime)
        .unwrap();

    // Over MAX_DISCOVERY_FILES freshly-written subagent files: noise that
    // ranked ahead of the old session under the removed newest-N cap, and
    // must not even be a candidate now (excluded at selection).
    let subagents = proj.join("noise-sess").join("subagents");
    std::fs::create_dir_all(&subagents).unwrap();
    for i in 0..(MAX_DISCOVERY_FILES + 50) {
        std::fs::write(subagents.join(format!("agent-{i}.jsonl")), "").unwrap();
    }

    let pa = PendingAttribution {
        task_id: "uuid-42".into(),
        short_id: 42,
        window_start: old_start.to_string(),
        window_end: old_end.to_string(),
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
    let r = with_isolated_roots(&dir, || compute_attribution(&pa, crate::clock::now()));
    let _ = std::fs::remove_dir_all(&dir);

    let r = r.expect("the older session must still be located and banked");
    assert_eq!(r.confidence, CONFIDENCE_HIGH);
    assert!(r.found, "the old session's usage must be banked");
    assert_eq!(r.totals.input, 55);
    assert_eq!(r.totals.output, 66);
}

/// Review finding on PR #149: the location walk stopped after
/// `MAX_DISCOVERY_FILES * 8` files and counted EVERY `*.jsonl` — subagent
/// files and files older than the window included — before its filters
/// ran, so a real `~/.claude` with thousands of files dropped arbitrary
/// sessions. Only eligible files may count toward any cap.
#[test]
fn location_is_not_starved_by_thousands_of_ineligible_files() {
    let dir =
        std::env::temp_dir().join(format!("tasqx-attr-locate-cap-{}", crate::clock::uuid_v7()));
    let projects = dir.join("projects");
    let now = crate::clock::now();
    let start = now - jiff::SignedDuration::from_secs(3600);
    let end = now - jiff::SignedDuration::from_secs(60);

    // Over the old cap of ineligible noise, named to sort before the real
    // session: main files written before the window began, plus subagent
    // files (never a session of their own).
    let old = projects.join("aaa-noise");
    let subagents = old.join("noise-sess").join("subagents");
    std::fs::create_dir_all(&subagents).unwrap();
    let before_window = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
    for i in 0..1100 {
        std::fs::File::create(old.join(format!("old-{i}.jsonl")))
            .unwrap()
            .set_modified(before_window)
            .unwrap();
    }
    for i in 0..1000 {
        std::fs::write(subagents.join(format!("agent-{i}.jsonl")), "").unwrap();
    }

    let proj = projects.join("zzz-proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(
        proj.join("sess.jsonl"),
        [
            format!(
                r#"{{"type":"assistant","timestamp":"{}","message":{{"id":"m1","usage":{{"input_tokens":7,"output_tokens":8,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}}}}"#,
                now - jiff::SignedDuration::from_secs(600)
            ),
            format!(
                r#"{{"type":"assistant","timestamp":"{end}","message":{{"id":"m2","content":[{{"type":"tool_use","name":"mcp__tasqx__tasqx_complete_task","input":{{"ref":42}}}}]}}}}"#
            ),
        ]
        .join("\n"),
    )
    .unwrap();

    let pa = PendingAttribution {
        task_id: "uuid-42".into(),
        short_id: 42,
        window_start: start.to_string(),
        window_end: end.to_string(),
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
    let r = with_isolated_roots(&dir, || compute_attribution(&pa, crate::clock::now()));
    let _ = std::fs::remove_dir_all(&dir);

    let r = r.expect("the in-window session must still be located");
    assert_eq!(r.confidence, CONFIDENCE_HIGH);
    assert_eq!((r.totals.input, r.totals.output), (7, 8));
}
