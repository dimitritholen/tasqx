//! The watermark, and what the attribution rebuild gate reads.

use super::*;
use crate::daemon::tests::shared;

#[test]
fn pump_decode_failure_does_not_advance_the_watermark() {
    let engine = Engine::open_in_memory().unwrap();
    engine
        .task_add(&json!({ "title": "bad event join" }))
        .unwrap();
    engine
        .conn()
        .execute("UPDATE tasks SET rev = 'not-an-integer'", [])
        .unwrap();
    let sh = shared(engine);

    let err = pump(&sh).expect_err("the malformed joined row must be surfaced");
    assert!(err.message.contains("storage error"), "{err:?}");
    assert_eq!(
        *lock_recover(&sh.watermark),
        0,
        "no failed batch may advance the watermark"
    );
}

/// D276: the gate's cost must follow the appended rows. Planned through
/// `idx_events_op` it walks every `done` and `import` in the store instead.
#[test]
fn the_rebuild_gate_reads_the_rowid_range_not_the_op_index() {
    let sh = shared(Engine::open_in_memory().unwrap());
    let g = lock_recover(&sh.engine);
    let sql = "SELECT EXISTS(SELECT 1 FROM events WHERE rowid > ?1 AND +op IN ('done', 'import'))";
    let src = include_str!("../events.rs");
    assert!(src.contains(&format!("\"{sql}\"")), "the gate's SQL moved");
    let plan: Vec<String> = g
        .conn()
        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
        .unwrap()
        .query_map([0], |r| r.get::<_, String>(3))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(
        plan.iter()
            .any(|d| d.contains("INTEGER PRIMARY KEY (rowid>?)")),
        "{plan:?}"
    );
    assert!(
        rebuild_due_after(&g, 0).is_ok_and(|b| !b),
        "an empty log has nothing to rebuild for"
    );
}
