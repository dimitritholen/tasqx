//! `task.get` and `task.brief` as detail reads.

use super::test_fixtures::seeded;
use super::*;

/// `tasqx why --json` (#150): the human form of `why` prints the urgency
/// breakdown, but `--json` is a bare `task.get` result, and `task.get`
/// never carried the terms that add up to `urgency` — only the total.
/// `explain: true` is the additive, D56-safe opt-in: the key is absent by
/// default (every existing `task.get` caller sees no change) and present,
/// summing to the stored `urgency`, only when asked for.
#[test]
fn task_get_with_explain_carries_the_urgency_breakdown() {
    let e = seeded();
    let out = e.task_get(&json!({ "ref": 1 })).unwrap();
    assert!(
        out.get("urgency_breakdown").is_none(),
        "urgency_breakdown must stay absent unless explain:true is asked for"
    );

    let out = e.task_get(&json!({ "ref": 1, "explain": true })).unwrap();
    let b = &out["urgency_breakdown"];
    assert!(b["priority"].is_f64() || b["priority"].is_i64());
    assert!(b["due_proximity"].is_f64() || b["due_proximity"].is_i64());
    assert!(b["age"].is_f64() || b["age"].is_i64());
    let sum = b["priority"].as_f64().unwrap()
        + b["due_proximity"].as_f64().unwrap()
        + b["age"].as_f64().unwrap();
    let rounded = (sum * 10.0).round() / 10.0;
    assert_eq!(rounded, out["urgency"].as_f64().unwrap());
    assert_eq!(
        b["total"].as_f64().unwrap(),
        out["urgency"].as_f64().unwrap()
    );
}

/// The body of the production fn `name`, from whichever file of `engine/task/`
/// holds it, so a guard follows a fn that moves and fails on one that is gone.
/// Read through the shared lexer, test-only items skipped and comments blanked:
/// prose names the constructor a fn does not use, and a scanner that cannot
/// tell code from a comment would read that as the defect it warns about.
fn body_of(name: &str) -> String {
    crate::engine_sources::production_of(crate::engine_sources::read())
        .iter()
        .filter(|(file, _)| file.starts_with("engine/task/"))
        .find_map(|(_, text)| crate::rust_source::fn_body(text, name))
        .unwrap_or_else(|| panic!("{name} exists"))
}

/// `task.get` must read every part of its answer from ONE snapshot.
///
/// The response is assembled from six statements — the task row, tags,
/// dependencies, the annotation page, the count behind it, and the
/// measurements — and in WAL each takes its own snapshot, so a writer
/// committing between two of them ships an answer that never existed. The
/// pagination is what made it observable rather than theoretical:
/// `annotations_total` and the page are separate reads, so a concurrent
/// `annotation.add` yields a total the returned rows disagree with, and an
/// `annotations_next_offset` computed from both.
///
/// Structural, for the same reason `store_export_opens_its_snapshot_before_the_first_read`
/// is: the interleaving point is inside SQLite and rusqlite's `hooks`
/// feature — the only way to drive a write from between two of our reads —
/// is not compiled in.
#[test]
fn every_detail_read_opens_its_snapshot_before_the_first_read() {
    // D136 split the detail read in two: `task_get` opens the snapshot and
    // delegates, `task_brief` opens one and then assembles this answer plus
    // two more sets of reads under it. Both are entry points and both carry
    // the obligation, so both are scanned — a guard that still named only
    // `task_get` would have gone quiet the moment the second one appeared.
    for (entry, first_read) in [
        ("task_get", "self.task_detail_within_snapshot"),
        ("task_brief", "self.resolve_ref(p)"),
    ] {
        let body = body_of(entry);
        let guard = body.find("unchecked_transaction()").unwrap_or_else(|| {
            panic!("{entry} must open a transaction so its reads share one snapshot")
        });
        let read = body
            .find(first_read)
            .unwrap_or_else(|| panic!("{entry} reaches the store via {first_read}"));
        assert!(
            guard < read,
            "{entry}: the snapshot pins at the first read, so the transaction \
             must be opened before it"
        );
        assert!(
            !body.contains("let _ = self.conn.unchecked_transaction"),
            "{entry}: a `_` binding drops the transaction on the spot, making \
             the guard a no-op"
        );
    }

    // The shared body relies on ITS CALLER's snapshot and must not open a
    // second: `unchecked_transaction` is not reentrant, so one here is an
    // `internal` error on every `task.brief` rather than a subtle one.
    assert!(
        !body_of("task_detail_within_snapshot").contains("unchecked_transaction"),
        "the shared detail body takes the caller's snapshot, never its own"
    );

    // DEFERRED, never IMMEDIATE: a reader that takes the write lock blocks
    // every writer for its duration, which §2's "concurrent readers never
    // block" forbids.
    for name in ["task_get", "task_brief", "task_detail_within_snapshot"] {
        let body = body_of(name);
        for forbidden in ["begin_mutation", "Immediate"] {
            assert!(
                !body.contains(forbidden),
                "{name} is a read and must not take the write lock (`{forbidden}`)"
            );
        }
    }
}

/// `task.get`'s `depends_on` names what blocks a task; nothing named the
/// reverse edge — what a task itself blocks — so the question "if I
/// finish this, what starts moving?" had no answer before completion.
/// Reproduces tasqx audit #159.
#[test]
fn task_get_carries_the_reverse_dependency_edge() {
    let e = seeded(); // #2 depends_on #1
    let blocker = e.task_get(&json!({ "ref": 1 })).unwrap();
    assert_eq!(blocker["blocks"], json!([2]));
    let dependent = e.task_get(&json!({ "ref": 2 })).unwrap();
    assert_eq!(dependent["blocks"], json!([]), "a leaf blocks nothing");
}
