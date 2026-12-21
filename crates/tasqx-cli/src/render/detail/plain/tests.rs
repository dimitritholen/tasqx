//! The plain layout.

use super::*;
use serde_json::json;

use crate::theme;
use crate::theme::{Caps, Ctx};

#[test]
fn task_detail_shows_remind_when_set() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let base = json!({
        "short_id": 1, "title": "probe", "status": "pending", "urgency": 8.2,
        "project": "work", "due": "2026-07-20T17:00:00Z", "remind": "-1h",
        "estimate": "PT4H"
    });
    let out = task_detail(&ctx, &base, crate::clock::now());
    assert!(out.contains("remind"), "remind row missing: {out:?}");
    assert!(out.contains("-1h"), "remind value missing: {out:?}");
    // `estimate` is settable via `est:` sugar and totalled by `report`, so the
    // detail view must show it too — an invisible field is how the dependency
    // bug stayed hidden.
    assert!(out.contains("estimate"), "estimate row missing: {out:?}");
    assert!(out.contains("4h"), "estimate value missing: {out:?}");

    // Absent remind must stay absent — the row is conditional, like `due`.
    let mut bare = base.clone();
    bare["remind"] = json!("");
    assert!(!task_detail(&ctx, &bare, crate::clock::now()).contains("remind"));
}

/// audit #188: `tasqx show` was strictly poorer than the MCP
/// `tasqx_get_task` detail view for the exact same `task.get` result —
/// `created`/`modified`/`_rev` are in `--json show`'s payload and the human
/// renderer simply had no row for any of them, so `--expected-rev` (whose
/// own `--help` text points at `--json show` for the value) could not be
/// read without dropping to JSON.
#[test]
fn task_detail_includes_created_modified_and_rev() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let t = json!({
        "short_id": 169, "title": "raw shape probe", "status": "pending",
        "urgency": 11.5, "project": "dates",
        "created": "2026-09-09T10:38:04Z",
        "modified": "2026-09-09T11:02:00Z",
        "_rev": 3
    });
    let out = task_detail(&ctx, &t, crate::clock::now());
    assert!(
        out.lines().any(|l| l.trim_start().starts_with("created")),
        "created row missing: {out:?}"
    );
    assert!(
        out.lines().any(|l| l.trim_start().starts_with("modified")),
        "modified row missing: {out:?}"
    );
    assert!(
        out.lines()
            .any(|l| l.trim_start().starts_with("rev") && l.contains('3')),
        "rev row missing or wrong value — this is the value `--expected-rev` \
             needs: {out:?}"
    );
}

/// Same defect, the byte-stable plain path: a stray `\n` in an annotation
/// body must survive to stdout rather than being neutralised to a space
/// by `san` (that treatment is right for a one-line field like a title,
/// wrong for a body that is legitimately more than one line — #195 made
/// the same call for `memory show`).
#[test]
fn the_plain_detail_keeps_annotation_line_breaks() {
    let t = json!({
        "short_id": 1, "title": "multi-line note", "status": "pending",
        "annotations": [{"body": "line one\nline two"}],
    });
    let out = task_detail(
        &Ctx::new(theme::default_theme(), Caps::PLAIN),
        &t,
        crate::clock::now(),
    );
    assert!(
        out.contains("line one\nline two"),
        "the annotation's line break did not survive to the plain layout: {out:?}"
    );
}

/// #217: `task.get`'s `tokens` array carries `confidence` per measurement
/// (the field MCP's markdown table already renders), but `tasqx show`
/// summed the four buckets and printed nothing else — a task whose only
/// measurement was a low-confidence discovery-pass guess read exactly
/// like one a verified `otel` correlation produced. The worst confidence
/// across the task's measurements must show on this line.
#[test]
fn show_marks_a_low_confidence_token_measurement() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let t = json!({
        "short_id": 109, "title": "t", "status": "pending", "urgency": 1.0,
        "tokens": [{"input_tokens": 10, "output_tokens": 0,
                    "cache_read_tokens": 0, "cache_creation_tokens": 0,
                    "confidence": "low"}],
    });
    let out = task_detail(&ctx, &t, crate::clock::now());
    let line = out
        .lines()
        .find(|l| l.contains("tokens"))
        .expect("tokens row");
    assert!(
        line.contains("low"),
        "the low confidence never reached the tokens line: {line:?}"
    );
}

/// #92: with several measurements the tokens line carries the WORST
/// confidence, whatever order they arrive in. The earlier tests only ever
/// saw one measurement, which no fold direction can get wrong.
#[test]
fn show_marks_the_worst_of_several_token_measurements_in_either_order() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let measure = |confidence: &str| {
        json!({"input_tokens": 10, "output_tokens": 0,
               "cache_read_tokens": 0, "cache_creation_tokens": 0,
               "confidence": confidence})
    };
    for (grades, want) in [
        (["high", "medium"], "[medium confidence]"),
        (["medium", "high"], "[medium confidence]"),
        (["low", "high"], "[low confidence]"),
        (["high", "low"], "[low confidence]"),
        (["medium", "low"], "[low confidence]"),
        (["low", "medium"], "[low confidence]"),
    ] {
        let t = json!({
            "short_id": 1, "title": "t", "status": "pending", "urgency": 1.0,
            "tokens": [measure(grades[0]), measure(grades[1])],
        });
        let out = task_detail(&ctx, &t, crate::clock::now());
        let line = out
            .lines()
            .find(|l| l.contains("tokens"))
            .expect("tokens row");
        assert!(line.contains(want), "{grades:?}: want {want}: {line:?}");
    }
}

/// A high-confidence-only task must NOT get a confidence marker at all —
/// the whole point is that the flag distinguishes the two.
#[test]
fn show_does_not_mark_a_fully_high_confidence_measurement() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let t = json!({
        "short_id": 1, "title": "t", "status": "pending", "urgency": 1.0,
        "tokens": [{"input_tokens": 10, "output_tokens": 0,
                    "cache_read_tokens": 0, "cache_creation_tokens": 0,
                    "confidence": "high"}],
    });
    let out = task_detail(&ctx, &t, crate::clock::now());
    let line = out
        .lines()
        .find(|l| l.contains("tokens"))
        .expect("tokens row");
    assert!(
        !line.contains("high") && !line.contains("low") && !line.contains("medium"),
        "an unwarranted confidence marker appeared: {line:?}"
    );
}

/// D138: the state is the marker, and the evidence sits under the claim it
/// supports.
#[test]
fn a_check_renders_with_its_state_as_a_marker_and_its_evidence_under_it() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let t = json!({
        "short_id": 1, "title": "t", "status": "pending",
        "checks": [
            { "body": "passed one", "state": "passed", "evidence": "the proof" },
            { "body": "failed one", "state": "failed", "evidence": null },
            { "body": "open one", "state": "open", "evidence": null },
        ],
    });
    let out = task_detail(&ctx, &t, crate::clock::now());
    assert!(out.contains("[x] passed one"), "{out}");
    assert!(out.contains("[!] failed one"), "{out}");
    assert!(out.contains("[ ] open one"), "{out}");
    let lines: Vec<&str> = out.lines().collect();
    let at = lines.iter().position(|l| l.contains("passed one")).unwrap();
    assert!(
        lines[at + 1].contains("the proof"),
        "the citation sits under its claim: {out}"
    );
}
