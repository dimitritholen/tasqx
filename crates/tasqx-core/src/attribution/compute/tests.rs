use std::collections::HashSet;

use super::*;
use crate::attribution::tests::{compute_attribution, ts};
use crate::tokens::{CONFIDENCE_HIGH, CONFIDENCE_MEDIUM};

#[test]
fn a_client_with_no_parser_terminates_with_a_zero_sample_result() {
    let pa = PendingAttribution {
        task_id: "t".into(),
        short_id: 1,
        window_start: "2026-07-24T10:00:00Z".into(),
        window_end: "2026-07-24T11:00:00Z".into(),
        client: Some("cursor".into()),
        transcript_path: None,
        session_id: None,
        otel_samples: Vec::new(),
        otel_tool: None,
        self_reported: false,
        foreign_windows: vec![],
        consumed_sample_ids: HashSet::new(),
    };
    let r = compute_attribution(&pa, ts("2026-07-24T11:05:00Z")).unwrap();
    assert!(!r.found);
    assert_eq!(r.samples, 0);
    assert_eq!(r.tool, "cursor");
}

/// Every client-version patch used to mint a new `token_usage.tool` value
/// (`"claude-code"`, `"claude-code 2.1"`, `"claude-code 2.1.263"` all named
/// the same client), which made a `GROUP BY tool` never stabilise across a
/// version bump — the one axis the field exists to support. The version is
/// still real information (`parser_for` below still needs the raw
/// `pa.client` to pick a parser), so this only asserts what lands in the
/// stored `tool` field.
#[test]
fn compute_attribution_strips_the_version_off_a_versioned_client_string() {
    let pa = PendingAttribution {
        task_id: "t".into(),
        short_id: 1,
        window_start: "2026-07-24T10:00:00Z".into(),
        window_end: "2026-07-24T11:00:00Z".into(),
        // No parser for "cursor", so this terminates through the same
        // early zero-sample marker `a_client_with_no_parser_terminates_
        // with_a_zero_sample_result` uses above — no transcript I/O, just
        // enough of the function to see what `tool` the client string
        // produced. `parser_for` itself still sees the untouched
        // `pa.client`, so this is not testing parser selection.
        client: Some("cursor 2.1.263".into()),
        transcript_path: None,
        session_id: None,
        otel_samples: Vec::new(),
        otel_tool: None,
        self_reported: false,
        foreign_windows: vec![],
        consumed_sample_ids: HashSet::new(),
    };
    let r = compute_attribution(&pa, ts("2026-07-24T11:05:00Z")).unwrap();
    assert_eq!(
        r.tool, "cursor",
        "the stored tool must not carry the client's version suffix"
    );
}

#[test]
fn a_missing_transcript_path_is_a_transient_error() {
    let pa = PendingAttribution {
        task_id: "t".into(),
        short_id: 1,
        window_start: "2026-07-24T10:00:00Z".into(),
        window_end: "2026-07-24T11:00:00Z".into(),
        client: Some("claude-code".into()),
        transcript_path: Some("/no/such/transcript.jsonl".into()),
        session_id: None,
        otel_samples: Vec::new(),
        otel_tool: None,
        self_reported: false,
        foreign_windows: vec![],
        consumed_sample_ids: HashSet::new(),
    };
    // Minutes after completion: still transient (the file may yet be flushed).
    let err = compute_attribution(&pa, ts("2026-07-24T11:05:00Z")).unwrap_err();
    assert!(err.message.contains("not available yet"), "{}", err.message);
}

#[test]
fn a_long_absent_transcript_path_gives_up_and_terminates() {
    let pa = PendingAttribution {
        task_id: "t".into(),
        short_id: 1,
        window_start: "2026-07-24T10:00:00Z".into(),
        window_end: "2026-07-24T11:00:00Z".into(),
        client: Some("claude-code".into()),
        transcript_path: Some("/no/such/transcript.jsonl".into()),
        session_id: None,
        otel_samples: Vec::new(),
        otel_tool: None,
        self_reported: false,
        foreign_windows: vec![],
        consumed_sample_ids: HashSet::new(),
    };
    // Two days later the file is never coming: terminate with an empty marker
    // (found == false) rather than retrying — and forcing a rebuild — forever.
    let r = compute_attribution(&pa, ts("2026-07-26T11:05:00Z")).unwrap();
    assert!(!r.found);
    assert_eq!(r.samples, 0);
    assert_eq!(r.tool, "claude-code");
}

#[test]
fn an_unparseable_window_end_gives_up_like_an_expired_one() {
    let pa = PendingAttribution {
        task_id: "t".into(),
        short_id: 1,
        window_start: "2026-07-24T10:00:00Z".into(),
        window_end: "not a timestamp".into(),
        client: Some("claude-code".into()),
        transcript_path: Some("/no/such/transcript.jsonl".into()),
        session_id: None,
        otel_samples: Vec::new(),
        otel_tool: None,
        self_reported: false,
        foreign_windows: vec![],
        consumed_sample_ids: HashSet::new(),
    };
    let r = compute_attribution(&pa, ts("2026-07-24T11:05:00Z")).unwrap();
    assert!(!r.found);
    assert_eq!(r.samples, 0);
}

#[test]
fn an_unreadable_transcript_retries_then_gives_up_on_the_same_deadline() {
    // A directory at the transcript path: `exists()` is true (so the absent
    // branch never fires) but every `std::fs::read` fails with EISDIR, exactly
    // like a root-owned session file or a `--transcript-path` typo pointing at
    // a folder. Before this test the unreadable case had NO cutoff at all: it
    // errored on every tick forever, and each error made `attribution_tick`
    // return -1, which rebuilt the whole pending set twice a second for the
    // life of the daemon and never terminates the task.
    let dir = std::env::temp_dir().join(format!(
        "tasqx-attr-unreadable-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let pa = PendingAttribution {
        task_id: "t".into(),
        short_id: 1,
        window_start: "2026-07-24T10:00:00Z".into(),
        window_end: "2026-07-24T11:00:00Z".into(),
        client: Some("claude-code".into()),
        transcript_path: Some(dir.to_string_lossy().into_owned()),
        session_id: None,
        otel_samples: Vec::new(),
        otel_tool: None,
        self_reported: false,
        foreign_windows: vec![],
        consumed_sample_ids: HashSet::new(),
    };

    // Minutes after completion: still transient. A file being written right
    // now can fail one read and succeed the next, so retry rather than burn
    // the task's only chance on a zero-sample marker.
    let err = compute_attribution(&pa, ts("2026-07-24T11:05:00Z")).unwrap_err();
    assert!(err.message.contains("failed to read"), "{}", err.message);

    // Two days later it is never becoming readable: terminate with an empty
    // marker, the same deadline the absent case already honoured.
    let r = compute_attribution(&pa, ts("2026-07-26T11:05:00Z")).unwrap();
    assert!(!r.found);
    assert_eq!(r.samples, 0);
    assert_eq!(r.tool, "claude-code");

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_explicit_transcript_is_parsed_and_bucketed_to_the_window() {
    let dir = std::env::temp_dir().join(format!(
        "tasqx-attr-compute-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    // Claude Code names each transcript `<session-id>.jsonl`, so a file named
    // for the completion's session id is a *verified* correlation => HIGH.
    let path = dir.join("sess-1.jsonl");
    // Two in-window assistant lines and one after the window.
    let content = [
        r#"{"timestamp":"2026-07-24T10:10:00.000Z","message":{"id":"a","model":"claude-opus-4-8","usage":{"input_tokens":10,"output_tokens":20,"cache_read_input_tokens":3,"cache_creation_input_tokens":4}}}"#,
        r#"{"timestamp":"2026-07-24T10:20:00.000Z","message":{"id":"b","model":"claude-opus-4-8","usage":{"input_tokens":100,"output_tokens":200,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}"#,
        r#"{"timestamp":"2026-07-24T12:00:00.000Z","message":{"id":"c","usage":{"input_tokens":9999,"output_tokens":9999}}}"#,
    ]
    .join("\n");
    std::fs::write(&path, content).unwrap();

    let pa = PendingAttribution {
        task_id: "t".into(),
        short_id: 1,
        window_start: "2026-07-24T10:00:00Z".into(),
        window_end: "2026-07-24T11:00:00Z".into(),
        client: Some("claude-code".into()),
        transcript_path: Some(path.to_string_lossy().into_owned()),
        session_id: Some("sess-1".into()),
        otel_samples: Vec::new(),
        otel_tool: None,
        self_reported: false,
        foreign_windows: vec![],
        consumed_sample_ids: HashSet::new(),
    };
    let r = compute_attribution(&pa, ts("2026-07-24T11:05:00Z")).unwrap();
    assert!(r.found);
    assert_eq!(r.samples, 2, "the out-of-window line is excluded");
    assert_eq!(r.totals.input, 110);
    assert_eq!(r.totals.output, 220);
    assert_eq!(r.totals.cache_read, 3);
    assert_eq!(r.totals.cache_creation, 4);
    assert_eq!(
        r.confidence, CONFIDENCE_HIGH,
        "explicit path + verified session id => high"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// #73: a transcript that parses fine but holds nothing in the window yet is
/// TRANSIENT, on the same deadline as absent and unreadable.
///
/// This is the case task #38 left open, and it is the common one rather than
/// the exotic one. `tasqx done` runs *inside* the agent turn whose usage it
/// wants to count, and that turn's usage line is not written until the turn
/// ends — so for any task that lives entirely inside one turn, the transcript
/// exists, parses, and is simply empty in the window at the only moment the
/// old code looked. It then wrote `found: false`, and `has_attributed_event`
/// made that marker terminal, so the real numbers could never replace it.
/// Observed in the field: two of five tasks got `samples: 0` within one tick.
#[test]
fn a_transcript_with_nothing_in_the_window_yet_retries_then_gives_up() {
    let dir = std::env::temp_dir().join(format!(
        "tasqx-attr-empty-window-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("sess-1.jsonl");
    // A readable, parseable transcript whose only usage line predates the
    // window — exactly the shape of a log the current turn has not flushed to
    // yet. Not empty and not malformed: the parser succeeds and returns a
    // sample, `totals_in_window` just excludes it.
    std::fs::write(
        &path,
        r#"{"timestamp":"2026-07-24T09:00:00.000Z","message":{"id":"old","usage":{"input_tokens":10,"output_tokens":20}}}"#,
    )
    .unwrap();

    let pa = PendingAttribution {
        task_id: "t".into(),
        short_id: 1,
        window_start: "2026-07-24T10:00:00Z".into(),
        window_end: "2026-07-24T11:00:00Z".into(),
        client: Some("claude-code".into()),
        transcript_path: Some(path.to_string_lossy().into_owned()),
        session_id: Some("sess-1".into()),
        otel_samples: Vec::new(),
        otel_tool: None,
        self_reported: false,
        foreign_windows: vec![],
        consumed_sample_ids: HashSet::new(),
    };

    // Minutes after completion: the turn may still be writing. Retry rather
    // than burn the task's only chance on a zero that cannot be revised.
    let err = compute_attribution(&pa, ts("2026-07-24T11:05:00Z")).unwrap_err();
    assert!(
        err.message.contains("no usage in window"),
        "expected a transient empty-window error, got: {}",
        err.message
    );

    // Two days later nothing is coming: terminate with the empty marker, the
    // same deadline the other two unusable-transcript cases honour. Without
    // this the task never leaves the pending set and every tick rebuilds it.
    let r = compute_attribution(&pa, ts("2026-07-26T11:05:00Z")).unwrap();
    assert!(!r.found);
    assert_eq!(r.samples, 0);
    assert_eq!(r.tool, "claude-code");

    let _ = std::fs::remove_dir_all(&dir);
}

/// D50: in-window samples exist, but every one is also claimed by another
/// task's window — banked for no one, TRANSIENT on the same give-up
/// deadline as the empty-window case. A distinct message ("contested", not
/// "no usage") so daemon stderr tells the two apart.
#[test]
fn a_fully_contested_window_retries_then_gives_up_like_an_empty_one() {
    let dir = std::env::temp_dir().join(format!(
        "tasqx-attr-contested-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("sess-1.jsonl");
    // One usage line inside pa's window — and inside the foreign window too.
    std::fs::write(
        &path,
        r#"{"timestamp":"2026-07-24T10:10:00.000Z","message":{"id":"a","usage":{"input_tokens":1000,"output_tokens":2000}}}"#,
    )
    .unwrap();

    let pa = PendingAttribution {
        task_id: "t".into(),
        short_id: 1,
        window_start: "2026-07-24T10:00:00Z".into(),
        window_end: "2026-07-24T11:00:00Z".into(),
        client: Some("claude-code".into()),
        transcript_path: Some(path.to_string_lossy().into_owned()),
        session_id: Some("sess-1".into()),
        otel_samples: Vec::new(),
        otel_tool: None,
        self_reported: false,
        foreign_windows: vec![(
            "2026-07-24T09:50:00Z".to_string(),
            "2026-07-24T11:30:00Z".to_string(),
        )],
        consumed_sample_ids: HashSet::new(),
    };

    // Minutes after completion: transient — the contest may look different
    // once late-arriving lines land (mid-write timestamps are not monotonic).
    let err = compute_attribution(&pa, ts("2026-07-24T11:05:00Z")).unwrap_err();
    assert!(
        err.message.contains("contested"),
        "expected the distinct contested message, got: {}",
        err.message
    );

    // Two days later: give up exactly like the empty-window case — an empty
    // marker, never a measurement built from contested samples.
    let r = compute_attribution(&pa, ts("2026-07-26T11:05:00Z")).unwrap();
    assert!(!r.found);
    assert_eq!(r.samples, 0);
    assert_eq!(r.tool, "claude-code");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn uncontested_samples_still_bank_when_a_neighbour_contests_others() {
    let dir = std::env::temp_dir().join(format!(
        "tasqx-attr-partial-contest-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("sess-1.jsonl");
    // Two in-window lines: the 10:10 one is also inside the foreign window
    // (dropped), the 10:40 one is only in pa's window (banks).
    let content = [
        r#"{"timestamp":"2026-07-24T10:10:00.000Z","message":{"id":"a","usage":{"input_tokens":1000,"output_tokens":2000}}}"#,
        r#"{"timestamp":"2026-07-24T10:40:00.000Z","message":{"id":"b","usage":{"input_tokens":100,"output_tokens":200}}}"#,
    ]
    .join("\n");
    std::fs::write(&path, content).unwrap();

    let pa = PendingAttribution {
        task_id: "t".into(),
        short_id: 1,
        window_start: "2026-07-24T10:00:00Z".into(),
        window_end: "2026-07-24T11:00:00Z".into(),
        client: Some("claude-code".into()),
        transcript_path: Some(path.to_string_lossy().into_owned()),
        session_id: Some("sess-1".into()),
        otel_samples: Vec::new(),
        otel_tool: None,
        self_reported: false,
        foreign_windows: vec![(
            "2026-07-24T10:05:00Z".to_string(),
            "2026-07-24T10:15:00Z".to_string(),
        )],
        consumed_sample_ids: HashSet::new(),
    };
    let r = compute_attribution(&pa, ts("2026-07-24T11:05:00Z")).unwrap();
    assert!(r.found, "the uncontested remainder still banks");
    assert_eq!(r.samples, 1, "the contested line is never counted");
    assert_eq!(r.totals.input, 100);
    assert_eq!(r.totals.output, 200);
    assert_eq!(
        r.confidence, CONFIDENCE_HIGH,
        "an uncontested remainder keeps its earned confidence"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_uncorrelated_session_id_is_medium_not_high() {
    let dir = std::env::temp_dir().join(format!(
        "tasqx-attr-uncorr-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    // The transcript neither is named for the session id nor carries it on a
    // line, so the supplied id is a stale/wrong hook argument that cannot be
    // verified — the parse still happened, so MEDIUM, never HIGH.
    let path = dir.join("some-other-file.jsonl");
    let content = r#"{"timestamp":"2026-07-24T10:10:00.000Z","message":{"id":"a","model":"claude-opus-4-8","usage":{"input_tokens":10,"output_tokens":20}}}"#;
    std::fs::write(&path, content).unwrap();

    let pa = PendingAttribution {
        task_id: "t".into(),
        short_id: 1,
        window_start: "2026-07-24T10:00:00Z".into(),
        window_end: "2026-07-24T11:00:00Z".into(),
        client: Some("claude-code".into()),
        transcript_path: Some(path.to_string_lossy().into_owned()),
        session_id: Some("wrong-or-stale-id".into()),
        otel_samples: Vec::new(),
        otel_tool: None,
        self_reported: false,
        foreign_windows: vec![],
        consumed_sample_ids: HashSet::new(),
    };
    let r = compute_attribution(&pa, ts("2026-07-24T11:05:00Z")).unwrap();
    assert!(r.found, "the transcript was parsed and had in-window spend");
    assert_eq!(
        r.confidence, CONFIDENCE_MEDIUM,
        "an unverifiable session id downgrades to medium"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
