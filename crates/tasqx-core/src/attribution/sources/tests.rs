use std::collections::HashSet;

use super::*;
use crate::attribution::tests::{compute_attribution, sample, ts};

#[test]
fn otel_samples_claimed_by_a_foreign_window_are_refused_too() {
    // Refusal applies to the OTLP path with the same mechanism: OTLP samples
    // are keyed by session, so overlapping windows over one session would
    // double-count identically. The contested 10:15 sample drops; only the
    // uncontested 10:40 one banks.
    let pa = PendingAttribution {
        task_id: "t".into(),
        short_id: 1,
        window_start: "2026-07-24T10:00:00Z".into(),
        window_end: "2026-07-24T11:00:00Z".into(),
        client: Some("claude-code".into()),
        transcript_path: None,
        session_id: Some("sess-1".into()),
        otel_samples: vec![
            sample("2026-07-24T10:15:00Z", 1000, 2000),
            sample("2026-07-24T10:40:00Z", 100, 200),
        ],
        otel_tool: Some("claude-code".into()),
        self_reported: false,
        foreign_windows: vec![(
            "2026-07-24T10:10:00Z".to_string(),
            "2026-07-24T10:20:00Z".to_string(),
        )],
        consumed_sample_ids: HashSet::new(),
    };
    let r = compute_attribution(&pa, ts("2026-07-24T11:05:00Z")).unwrap();
    assert_eq!(r.source, SOURCE_OTEL);
    assert!(r.found);
    assert_eq!(r.samples, 1, "the contested telemetry sample is refused");
    assert_eq!(r.totals.input, 100);
    assert_eq!(r.totals.output, 200);
}

/// D50 symmetry: contested TELEMETRY stays transient like contested
/// transcripts. The OTLP arm used to discard its contested count, so a
/// fully-contested telemetry window fell through to the terminal empty
/// paths — a permanent zero where the transcript path would have retried
/// until the give-up deadline.
#[test]
fn a_fully_contested_otlp_window_retries_then_gives_up_like_a_transcript() {
    // Client with no parser: if the OTLP arm falls through, the result is
    // deterministically the terminal empty marker — which is exactly the
    // wrong outcome this test pins against.
    let pa = PendingAttribution {
        task_id: "t".into(),
        short_id: 1,
        window_start: "2026-07-24T10:00:00Z".into(),
        window_end: "2026-07-24T11:00:00Z".into(),
        client: Some("cursor".into()),
        transcript_path: None,
        session_id: Some("sess-1".into()),
        otel_samples: vec![sample("2026-07-24T10:15:00Z", 1000, 2000)],
        otel_tool: Some("cursor".into()),
        self_reported: false,
        foreign_windows: vec![(
            "2026-07-24T10:10:00Z".to_string(),
            "2026-07-24T10:20:00Z".to_string(),
        )],
        consumed_sample_ids: HashSet::new(),
    };

    // Minutes after completion: transient, with the distinct message.
    let err = compute_attribution(&pa, ts("2026-07-24T11:05:00Z")).unwrap_err();
    assert!(
        err.message.contains("contested"),
        "expected the contested-transient error, got: {}",
        err.message
    );

    // Two days later: give up and terminate with the empty marker.
    let r = compute_attribution(&pa, ts("2026-07-26T11:05:00Z")).unwrap();
    assert!(!r.found);
    assert_eq!(r.samples, 0);
}

#[test]
fn buffered_otel_wins_only_once_log_parse_conclusively_has_nothing() {
    // D111: a non-empty OTLP result no longer wins the instant it is found —
    // it is compared against log-parse. Here log-parse genuinely has nothing
    // (a real, readable transcript with no in-window sample), so once the
    // give-up deadline passes and log-parse terminates empty, OTEL is the
    // only source left and still wins: source `otel`, HIGH confidence, the
    // numbers come from the buffer, and `otel_disagreement` is unset (there
    // was nothing to disagree with).
    let dir = std::env::temp_dir().join(format!(
        "tasqx-attrib-otel-wins-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("sess.jsonl");
    // A real sample, but well OUTSIDE this task's window — log-parse reads
    // the file fine and finds nothing to count.
    let content = r#"{"timestamp":"2026-07-24T02:00:00.000Z","message":{"id":"z","usage":{"input_tokens":1,"output_tokens":1}}}"#;
    std::fs::write(&path, content).unwrap();

    let pa = PendingAttribution {
        task_id: "t".into(),
        short_id: 1,
        window_start: "2026-07-24T10:00:00Z".into(),
        window_end: "2026-07-24T11:00:00Z".into(),
        client: Some("claude-code".into()),
        transcript_path: Some(path.to_string_lossy().into_owned()),
        session_id: Some("sess-1".into()),
        otel_samples: vec![
            sample("2026-07-24T10:15:00Z", 100, 200),
            sample("2026-07-24T12:00:00Z", 9999, 9999), // out of window: excluded
        ],
        otel_tool: Some("claude-code".into()),
        self_reported: false,
        foreign_windows: vec![],
        consumed_sample_ids: HashSet::new(),
    };
    // Past TRANSCRIPT_GIVE_UP_SECS past window_end, so the empty log-parse
    // read terminates instead of retrying transiently.
    let r = compute_attribution(&pa, ts("2026-07-26T12:00:00Z")).unwrap();
    assert!(r.found);
    assert_eq!(
        r.source, SOURCE_OTEL,
        "log-parse conclusively found nothing, so telemetry is the only source"
    );
    assert_eq!(
        r.confidence, CONFIDENCE_HIGH,
        "session-matched buffer is high"
    );
    assert_eq!(r.samples, 1, "only the in-window telemetry sample counts");
    assert_eq!(r.totals.input, 100);
    assert_eq!(r.totals.output, 200);
    assert_eq!(
        r.otel_disagreement, None,
        "log-parse never produced a competing number"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_transcript_not_yet_flushed_is_retried_rather_than_falling_back_to_otel_early() {
    // D111 does not change the transient-retry contract: an explicit
    // transcript that has not appeared yet is unknown, not "conclusively
    // nothing" — a non-empty OTLP buffer does not short-circuit the retry,
    // or the file's eventual (possibly larger, possibly disagreeing) reading
    // would never get the chance to win.
    let pa = PendingAttribution {
        task_id: "t".into(),
        short_id: 1,
        window_start: "2026-07-24T10:00:00Z".into(),
        window_end: "2026-07-24T11:00:00Z".into(),
        client: Some("claude-code".into()),
        transcript_path: Some("/no/such/transcript.jsonl".into()),
        session_id: Some("sess-1".into()),
        otel_samples: vec![sample("2026-07-24T10:15:00Z", 100, 200)],
        otel_tool: Some("claude-code".into()),
        self_reported: false,
        foreign_windows: vec![],
        consumed_sample_ids: HashSet::new(),
    };
    let err = compute_attribution(&pa, ts("2026-07-24T11:05:00Z")).unwrap_err();
    assert!(
        err.message.contains("not available yet"),
        "still retries rather than banking otel early: {}",
        err.message
    );
}

#[test]
fn log_parse_wins_over_a_disagreeing_otel_buffer_and_says_so() {
    // D111's actual defect: both sources have data for the same window. The
    // transcript is the more complete source and wins; the OTLP total it
    // outranked is recorded on the result rather than discarded.
    let dir = std::env::temp_dir().join(format!(
        "tasqx-attrib-disagree-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("sess.jsonl");
    let content = r#"{"timestamp":"2026-07-24T10:15:00.000Z","message":{"id":"a","usage":{"input_tokens":1000,"output_tokens":2000}}}"#;
    std::fs::write(&path, content).unwrap();

    let pa = PendingAttribution {
        task_id: "t".into(),
        short_id: 1,
        window_start: "2026-07-24T10:00:00Z".into(),
        window_end: "2026-07-24T11:00:00Z".into(),
        client: Some("claude-code".into()),
        transcript_path: Some(path.to_string_lossy().into_owned()),
        // Deliberately unverifiable against the transcript, so the win is
        // decided by completeness, not by which source has higher confidence.
        session_id: Some("sess-1".into()),
        // A single stray OTLP sample: far less than the transcript's full
        // record of the same turn.
        otel_samples: vec![sample("2026-07-24T10:16:00Z", 1, 1)],
        otel_tool: Some("claude-code".into()),
        self_reported: false,
        foreign_windows: vec![],
        consumed_sample_ids: HashSet::new(),
    };
    let r = compute_attribution(&pa, ts("2026-07-24T11:05:00Z")).unwrap();
    assert!(r.found);
    assert_eq!(
        r.source, SOURCE_LOG_PARSE,
        "the more complete source wins, not whichever answered first"
    );
    assert_eq!(r.totals.input, 1000);
    assert_eq!(r.totals.output, 2000);
    assert_eq!(
        r.otel_disagreement,
        Some(2),
        "the overridden OTLP total (1 + 1) is surfaced, not discarded"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn otel_buffered_but_out_of_window_falls_back_to_log_parse() {
    // The session has telemetry, but none of it lands in the task's window,
    // so log-parse remains the fallback (here: an absent transcript => the
    // ordinary transient error, proving we fell through rather than using otel).
    let pa = PendingAttribution {
        task_id: "t".into(),
        short_id: 1,
        window_start: "2026-07-24T10:00:00Z".into(),
        window_end: "2026-07-24T11:00:00Z".into(),
        client: Some("claude-code".into()),
        transcript_path: Some("/no/such/transcript.jsonl".into()),
        session_id: Some("sess-1".into()),
        otel_samples: vec![sample("2026-07-24T12:30:00Z", 100, 200)],
        otel_tool: Some("claude-code".into()),
        self_reported: false,
        foreign_windows: vec![],
        consumed_sample_ids: HashSet::new(),
    };
    let err = compute_attribution(&pa, ts("2026-07-24T11:05:00Z")).unwrap_err();
    assert!(
        err.message.contains("not available yet"),
        "fell back to the log-parse path: {}",
        err.message
    );
}
