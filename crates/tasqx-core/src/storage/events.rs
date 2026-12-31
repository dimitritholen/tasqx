//! The append-only event log: writing a row, who it is attributed to, and the
//! reads that depend on how it is keyed.

use std::collections::HashSet;

use jiff::Timestamp;
use rusqlite::{params, Connection, Transaction};

use super::steps;
use crate::error::ApiError;
use crate::types::Entity;

/// Append one event row. THE invariant: this runs inside the same `tx` as the
/// state change it records, so state and history can never diverge.
///
/// `entity` is the typed [`Entity`], not a `&str`, so the only spellings the
/// column may ever hold are the enum's variants — `task`, `project`,
/// `doc` (D41), `link` (D160) and `note` (D241) — rather than a literal hand-typed at each call site. That is what
/// lets `event.list` state its accepted set from [`Entity::ALL`] instead of
/// keeping a second list in sync with these writers.
pub fn insert_event(
    tx: &Transaction,
    entity: Entity,
    entity_id: &str,
    op: &str,
    payload: &serde_json::Value,
) -> Result<(), ApiError> {
    // One clock reading for `id` and `ts` (D338), so a clock that moves
    // between two reads cannot put the row outside its own `from` window.
    let (id, at) = crate::clock::uuid_v7_and_now();
    // A brief is read, so the record of it is no step (D390).
    let step = if op == "briefed" {
        None
    } else {
        steps::current(tx, op)?
    };
    tx.execute(
        "INSERT INTO events (id, entity, entity_id, op, payload, ts, actor, step) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            id.to_string(),
            entity.as_str(),
            entity_id,
            op,
            payload.to_string(),
            at.to_string(),
            current_actor().as_deref().unwrap_or(steps::PERSON),
            step,
        ],
    )?;
    Ok(())
}

thread_local! {
    /// The envelope's `actor` (#638) for the call running on this thread.
    // ponytail: a thread-local rather than an `actor` argument on every
    // `insert_event` caller; it holds because a call dispatches on the thread
    // that received it (stdio, and the daemon's per-connection reader under
    // the engine lock). Thread it through `MutationContext` if a write ever
    // moves to another thread.
    static ACTOR: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn current_actor() -> Option<String> {
    ACTOR.with_borrow(|a| a.clone())
}

/// Run `f` with every event it writes on this thread attributed to `actor`
/// (`None` is `user`), restoring the previous actor afterwards.
pub(crate) fn as_actor<T>(actor: Option<String>, f: impl FnOnce() -> T) -> T {
    let prev = ACTOR.with_borrow_mut(|a| std::mem::replace(a, actor));
    // Restored on unwind too: the daemon catches a panicking dispatch and
    // keeps the thread.
    struct Restore(Option<String>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let prev = self.0.take();
            ACTOR.with_borrow_mut(|a| *a = prev);
        }
    }
    let _restore = Restore(prev);
    f()
}

/// The lowest `events.id` that can sort at or below any event written at or
/// after `ts` — the bound `event.list {from}` filters on (D59).
///
/// **The `ts` column cannot do this job, and that is why this exists.** `ts` is
/// `TEXT` with no `COLLATE`, written by [`crate::datetime::now`] as
/// `Timestamp::to_string()`, and jiff prints a *variable-length* fractional
/// second — omitted entirely when it is zero. Under SQLite's BINARY collation
/// `'.'` (0x2E) sorts below `'Z'` (0x5A), so:
///
/// ```text
/// sqlite> SELECT '2026-07-15T11:06:10.5Z' >= '2026-07-15T11:06:10Z';
/// 0
/// ```
///
/// A `WHERE ts >= ?` bound therefore *drops* every event in the boundary second
/// that carries a fraction — and the caller this parameter was built for passes
/// a midnight instant, so that is not a rare edge but every event on the first
/// day of the window. An index on `ts` would only make the wrong answer fast.
/// `id` is UUIDv7, time-ordered, and already the PRIMARY KEY, so the range is
/// index-served with no second index to write on every insert.
///
/// **The one-second margin is not slack, it is the contract.** [`insert_event`]
/// takes `id` and `ts` from one clock reading, `crate::clock::uuid_v7_and_now`
/// (D338). It read the clock twice before, so a row whose write straddled a
/// millisecond tick had `ts` one millisecond ahead of the instant inside its
/// own `id`, and a clock that stepped back and forward between the two reads
/// put the row below a floor derived from its own `ts`. Flooring exactly would
/// exclude such a row: an under-inclusion, the direction that loses data.
///
/// Both must come off the same clock. They did not, once: `id` was minted by
/// `Uuid::now_v7()` from the wall clock while `ts` followed `TASQX_NOW`, so a
/// pin ahead of today put every freshly written `id` a pin's distance BELOW a
/// floor derived from its own `ts`, and a bounded `event.list` dropped rows the
/// same command had just written (D149). A clock that steps back by up to a
/// second leaves `id` up to a second ahead of `ts` (D338). That only
/// over-includes, but over-inclusion is not free on a limited page: a held row
/// can take a place a newer row in the window would have had.
///
/// So `from` is a **lower bound, not a filter**: it promises no events older
/// than roughly that instant, not exactly the events at or after it. Callers
/// that need exactness do not exist, and the store cannot offer it while an
/// `id` may be held ahead of its `ts`.
///
/// The low bytes are all zero deliberately — any non-zero counter or random
/// suffix would sort above part of the boundary millisecond and drop it.
/// Not an id of a row, so not minted by `clock::uuid_v7`: a fixed boundary,
/// which is why it may build a v7 itself (D338).
#[allow(clippy::disallowed_methods)]
pub fn event_id_floor(ts: Timestamp) -> String {
    let millis = ts
        .as_millisecond()
        .saturating_sub(1_000)
        .max(0)
        .unsigned_abs();
    uuid::Builder::from_unix_timestamp_millis(millis, &[0u8; 10])
        .into_uuid()
        .to_string()
}

/// True when a `reminded` event already exists for this exact (task, instant).
///
/// The dedupe check (§9). Keyed on the *instant* as well as the task so that
/// moving `due` — which moves a relative reminder to a new instant — is a new
/// reminder rather than a suppressed one. Takes `&Connection` so it runs on
/// either the engine connection or an open `Transaction` (which derefs to
/// `Connection`), letting `reminder.fire` re-check inside its own write lock.
pub fn already_reminded(conn: &Connection, task_id: &str, at: &str) -> Result<bool, ApiError> {
    let mut stmt =
        conn.prepare("SELECT payload FROM events WHERE entity_id = ?1 AND op = 'reminded'")?;
    let rows = stmt.query_map(params![task_id], |r| r.get::<_, Option<String>>(0))?;
    for r in rows {
        let Some(payload) = r? else { continue };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&payload) else {
            continue; // a malformed payload must never wedge the check
        };
        if v.get("at").and_then(serde_json::Value::as_str) == Some(at) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Every already-reminded `(task_id, instant)` pair, in one query. The bulk form
/// of [`already_reminded`], so a scheduler rebuild stays O(1) queries instead of
/// one per task.
pub fn reminded_keys(conn: &Connection) -> Result<HashSet<(String, String)>, ApiError> {
    let mut stmt = conn.prepare("SELECT entity_id, payload FROM events WHERE op = 'reminded'")?;
    let rows = stmt.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
    })?;
    let mut out = HashSet::new();
    for r in rows {
        let (task_id, payload) = r?;
        let Some(payload) = payload else { continue };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&payload) else {
            continue;
        };
        if let Some(at) = v.get("at").and_then(serde_json::Value::as_str) {
            out.insert((task_id, at.to_string()));
        }
    }
    Ok(out)
}

/// The condition for an event that no `undo` took back. What a report counts as
/// work, a start or the end of an interval, has to stand. A payload that will not
/// parse undoes nothing, rather than failing the whole report, and neither does
/// an `undo` that names an event of another task.
///
/// The set of undone ids is made once, from each `undo` to its event by primary
/// key (`CROSS JOIN` keeps that order), so a log of many undos stays quick. The
/// join leaves out a NULL, which would make every `NOT IN` false.
pub(crate) const NOT_UNDONE: &str = "id NOT IN \
     (SELECT o.id FROM events u CROSS JOIN events o \
     ON o.id = CASE WHEN json_valid(u.payload) THEN u.payload ->> 'reverted' END \
     AND o.entity = u.entity AND o.entity_id = u.entity_id WHERE u.op = 'undo')";
