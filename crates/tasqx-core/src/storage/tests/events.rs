//! The bound `event.list {from}` filters on, and the indexes the event reads use.

use jiff::Timestamp;

use super::*;

fn query_plan(conn: &Connection, sql: &str) -> String {
    conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
        .unwrap()
        .query_map([], |r| r.get::<_, String>(3))
        .unwrap()
        .map(Result::unwrap)
        .collect::<Vec<_>>()
        .join(" | ")
}

/// The reason `event_id_floor` exists at all, stated as an executable fact
/// rather than a comment: the `ts` column's text order is **not** its time
/// order, so the obvious `WHERE ts >= ?` bound is wrong.
///
/// jiff omits the fractional second when it is zero, and `'.'` sorts below
/// `'Z'`, so a bound written as a whole second excludes every event in that
/// second that carries a fraction. The caller `from` was built for passes
/// exactly such a bound (midnight), which makes this every event on the
/// first day of the window rather than an unlucky few.
#[test]
fn a_ts_text_bound_would_drop_the_fractional_seconds_an_id_bound_keeps() {
    let conn = open_in_memory().unwrap();
    let bare = "2026-07-15T11:06:10Z";
    for frac in ["2026-07-15T11:06:10.5Z", "2026-07-15T11:06:10.123456Z"] {
        let ge: bool = conn
            .query_row("SELECT ?1 >= ?2", params![frac, bare], |r| r.get(0))
            .unwrap();
        assert!(
            !ge,
            "{frac:?} >= {bare:?} is expected to be FALSE under BINARY collation — \
             if this ever becomes true the `ts` column grew a fixed width or a \
             collation, and `event_id_floor`'s whole reason to exist should be \
             re-read before it is kept"
        );
    }
}

/// The `from` bound must be *served by* the primary key, not merely correct
/// against it — that is the whole reason D59 chose an id range over a second
/// index. The unscoped arm is the one that matters: it is what the chart
/// callers use, over a log that is append-only and never pruned.
///
/// Only the unscoped plan is asserted. The scoped arms legitimately prefer
/// their own scope index and take `id >=` as a residual, and demanding the
/// PK there would pin a planner choice that is not this decision's business.
#[test]
fn the_event_from_bound_seeks_the_primary_key_rather_than_scanning() {
    let conn = open_in_memory().unwrap();
    // Literals rather than `?1`/`?2`: the `query_plan` helper binds nothing,
    // and the plan is a property of the statement's shape, which literals
    // preserve.
    let sql = "SELECT id, entity, entity_id, op, payload, ts, actor FROM events \
               WHERE id >= '019f0000-0000-7000-8000-000000000000' \
               ORDER BY id DESC LIMIT 50";
    let plan = query_plan(&conn, sql);
    assert!(
        !plan.contains("SCAN events"),
        "the bounded read must not walk the whole log, got: {plan}"
    );
    assert!(
        plan.contains("sqlite_autoindex_events_1"),
        "the bound must be served by the `id` primary key — if this ever fails \
         because someone reached for `WHERE ts >= ?` and an idx_events_ts, read \
         `event_id_floor` first: that column's text order is not its time order. \
         Got: {plan}"
    );
}

/// The floor sorts below every id that instant can mint, which is the
/// property the bound depends on.
///
/// A fixed instant and a constructed id, not `clock::now()` and a real
/// mint: this is a property of the derivation, and a test that reads a
/// clock at all can only be as stable as the environment it runs in — with
/// `TASQX_NOW` set it would compare a pinned floor against a pinned mint
/// and prove nothing it did not already assume. `from_unix_timestamp_millis`
/// with zero bytes is the SMALLEST id that millisecond can produce, so
/// beating it beats every real one. That a real write lands inside its own
/// window is asserted end to end instead, in the CLI's
/// `an_event_written_under_a_future_pin_is_inside_its_own_window`.
///
/// It builds reference ids at fixed instants, which is not minting (D338).
#[allow(clippy::disallowed_methods)]
#[test]
fn the_event_id_floor_sorts_below_an_id_minted_at_that_instant() {
    let ms: u64 = 1_800_000_000_000;
    let floor = event_id_floor(Timestamp::from_millisecond(ms as i64).unwrap());
    let smallest = uuid::Builder::from_unix_timestamp_millis(ms, &[0u8; 10])
        .into_uuid()
        .to_string();
    assert!(
        floor < smallest,
        "floor {floor} must sort below the smallest id that instant can mint \
         ({smallest})"
    );
    assert!(
        floor.ends_with("-8000-000000000000"),
        "the low bytes must be zero or the boundary millisecond is partly \
         excluded, got {floor}"
    );
}

/// The margin is deliberate: `insert_event` reads the clock twice, so an
/// id can trail its own row's `ts` across a millisecond tick. Flooring
/// exactly would exclude that row.
/// It builds reference ids at fixed instants, which is not minting (D338).
#[allow(clippy::disallowed_methods)]
#[test]
fn the_event_id_floor_leaves_a_margin_below_the_instant_it_is_given() {
    let ts = Timestamp::from_millisecond(1_800_000_000_000).unwrap();
    let floor = event_id_floor(ts);
    let exact = uuid::Builder::from_unix_timestamp_millis(1_800_000_000_000, &[0u8; 10])
        .into_uuid()
        .to_string();
    assert!(
        floor < exact,
        "the floor {floor} must sort strictly below an exact floor {exact} — \
         without the margin a row whose id trails its ts across a tick is dropped"
    );
}

/// The pre-epoch guard: a `from` before 1970 must not wrap the unsigned
/// millisecond conversion into an enormous timestamp, which would floor
/// *above* every real event and return an empty page at `ok: true`.
/// It builds reference ids at fixed instants, which is not minting (D338).
#[allow(clippy::disallowed_methods)]
#[test]
fn an_instant_before_the_epoch_floors_to_the_bottom_rather_than_wrapping() {
    let ts = Timestamp::from_millisecond(-10_000).unwrap();
    let floor = event_id_floor(ts);
    // The lowest id any clock can mint: the epoch itself, with zero bytes.
    // Constructed rather than read from the clock, for the reason above.
    let lowest = uuid::Builder::from_unix_timestamp_millis(0, &[0u8; 10])
        .into_uuid()
        .to_string();
    assert!(
        floor <= lowest,
        "a pre-epoch bound must still sort below every real event, got {floor}"
    );
}

/// `events` is append-only and never pruned, so a query that filters it by
/// `op` alone must reach an index rather than walk the whole log. The one
/// that exists today is [`reminded_keys`], on the scheduler's hot path under
/// the engine mutex; the schema used to index only `entity`/`entity_id`, so
/// it scanned. The literal `reminded_keys` SQL is asserted, not a paraphrase,
/// because the plan is a property of that exact statement.
#[test]
fn events_op_filter_uses_an_index() {
    let conn = open_in_memory().unwrap();
    let sql = "SELECT entity_id, payload FROM events WHERE op = 'reminded'";
    let plan = query_plan(&conn, sql);
    assert!(
        plan.contains("USING INDEX idx_events_op"),
        "the {sql:?} filter must reach idx_events_op, got: {plan}"
    );
}

/// Adding an `op` index must not *cost* the single-task lookup beside it.
/// [`already_reminded`] filters `entity_id AND op`, and a bare `events(op)`
/// index makes the planner abandon `idx_events_entity_id` for it — trading a
/// seek on the handful of events for one task for a seek on every `reminded`
/// event ever written, which is the unbounded set. Leading `op` with
/// `entity_id` serves both: the rebuild seeks on the prefix, this one seeks
/// on the whole key.
#[test]
fn the_op_index_does_not_widen_the_single_task_dedupe_check() {
    let conn = open_in_memory().unwrap();
    let plan = query_plan(
        &conn,
        "SELECT payload FROM events WHERE entity_id = 'x' AND op = 'reminded'",
    );
    assert!(
        plan.contains("entity_id=?"),
        "the dedupe check must still narrow by entity_id, got: {plan}"
    );
}
