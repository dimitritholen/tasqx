//! The snapshot loader: its gates and its clock.

use super::snapshot_parts::SnapshotParts;
use super::test_fixtures::seeded;
use super::*;

/// The loader classifies EVERY row at the caller's one instant. Unwritable
/// while `map_task_row` read the wall clock per row: no test could stand
/// on either side of a wait boundary, let alone both sides of one row.
#[test]
fn the_snapshot_loader_classifies_rows_at_the_callers_instant() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "later", "wait": "2999-01-01" }))
        .unwrap();
    let at = |s: &str| s.parse::<Timestamp>().unwrap();

    let held = e
        .load_task_snapshots_for(SnapshotParts::FILTERS_ONLY, at("2998-12-01T00:00:00Z"))
        .unwrap();
    assert_eq!(held[0].task.status, Status::Backlog);

    let released = e
        .load_task_snapshots_for(SnapshotParts::FILTERS_ONLY, at("2999-06-01T00:00:00Z"))
        .unwrap();
    assert_eq!(released[0].task.status, Status::Pending);
}

#[test]
fn snapshot_parts_gate_the_optional_side_tables() {
    let e = seeded();

    // Filter-only: tasks + tags + blocked, three statements, and the gated
    // collections come back empty rather than half-populated. Three gates
    // exist (`depends_on`, `annotations`, `tokens`); the two seeded here
    // are the two asserted below.
    let (narrow, statements) = e
        .load_task_snapshots_counted_for(SnapshotParts::FILTERS_ONLY, crate::clock::now(), &[])
        .unwrap();
    assert_eq!(statements, SnapshotParts::FILTERS_ONLY.statement_count());
    assert_eq!(statements, 3);

    // #13: without the tag join, one statement fewer and no tags.
    let tagless = SnapshotParts::FILTERS_ONLY.without_tags();
    let (bare, statements) = e
        .load_task_snapshots_counted_for(tagless, crate::clock::now(), &[])
        .unwrap();
    assert_eq!(statements, tagless.statement_count());
    assert_eq!(statements, 2);
    assert!(bare.iter().all(|s| s.tags.is_empty()));
    assert_eq!(bare.iter().filter(|s| s.blocked).count(), 1);
    assert_eq!(narrow.len(), 2);
    assert!(narrow.iter().all(|s| s.depends_on.is_empty()));
    assert!(narrow.iter().all(|s| s.annotations.is_empty()));
    assert!(narrow.iter().all(|s| s.tags == ["shared"]));
    assert_eq!(narrow.iter().filter(|s| s.blocked).count(), 1);

    // Everything: all three gated statements run (hence
    // `SNAPSHOT_QUERY_COUNT`, not `3 + 2`) and the seeded rows arrive.
    let (full, statements) = e.load_task_snapshots_counted().unwrap();
    assert_eq!(statements, SNAPSHOT_QUERY_COUNT);
    assert_eq!(full.iter().filter(|s| !s.depends_on.is_empty()).count(), 1);
    assert_eq!(full.iter().filter(|s| !s.annotations.is_empty()).count(), 1);
    // Same `blocked` answer either way — the narrow load is a smaller read,
    // not a different one.
    assert_eq!(full.iter().filter(|s| s.blocked).count(), 1);
}
