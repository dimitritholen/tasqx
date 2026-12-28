//! The one event `undo` reverses, and whether it would refuse it now.

use super::*;
use crate::engine::mutation::MutationContext;

/// The event `undo` reverses, as its inverse reads it.
pub(super) struct Newest {
    pub(super) id: String,
    pub(super) entity_id: String,
    pub(super) op: String,
    pub(super) payload: Value,
    pub(super) ts: String,
    /// `None` for what an import, a sync or an older tasqx wrote (D390).
    pub(super) step: Option<i64>,
    /// The next occurrence that this `done` made.
    pub(super) spawn: Option<String>,
}

impl Newest {
    /// The newest event of the log, looking past what is no change (D390).
    pub(super) fn read(tx: &Transaction) -> Result<Option<Newest>, ApiError> {
        // Newest means appended last, which is `rowid` and nothing else (#422).
        // The two columns that read like better keys both lose:
        //
        //  * `id` is what this used to order by, reasoning that the engine mints
        //    UUIDv7 and UUIDv7 sorts by time. Both halves are true and the
        //    conclusion is still false, because the engine is not the only
        //    writer: `store.import` replays an event under the id its document
        //    carried, verbatim, since a re-import of a shared history has to be
        //    a no-op rather than a duplicate. One imported id above `f` — the
        //    top digit a UUID prints — therefore outranks every write made
        //    afterwards for the life of the store, not for a window.
        //  * `ts` cannot order this table at all. It is TEXT with no COLLATE,
        //    written by `Timestamp::to_string()`, and jiff prints a
        //    variable-length fractional second that it omits when zero, so
        //    SQLite answers `'…:10.5Z' >= '…:10Z'` with 0. D59 records that same
        //    trap costing `event.list`'s `from` bound every fractional event in
        //    its boundary second, and an index on `ts` would only have made the
        //    wrong answer fast.
        //
        // `rowid` is SQLite's own record of the order the rows arrived. It is
        // already what the daemon's watermark, the attribution cursor and the
        // token window mean by "since", it cannot be written by a document, and
        // it needs no migration to be right about a store that has been carrying
        // a foreign id since before this was fixed. It is deliberately NOT the
        // ordering `event.list` publishes, which is still by id — see the
        // module header.
        let mut two = tx
            .prepare(
                "SELECT id, entity_id, op, payload, ts, step FROM events \
                 WHERE op NOT IN ('briefed', 'git.ref') ORDER BY rowid DESC LIMIT 2",
            )?
            .query_map([], Newest::from_row)?
            .collect::<Result<Vec<_>, _>>()?
            .into_iter();
        let Some(newest) = two.next() else {
            return Ok(None);
        };
        // D215: completing a recurring task writes `done` and then the next
        // instance's `add`, so the newest event is that `add`. When the event
        // before it is the `done` of the task it was spawned from, the pair is
        // one completion and undo takes it back as one.
        let from = newest.payload["spawned_from"].as_str();
        let done = two.next().filter(|before| {
            newest.op == "add" && before.op == "done" && Some(before.entity_id.as_str()) == from
        });
        Ok(Some(match done {
            Some(done) => Newest {
                spawn: Some(newest.entity_id),
                ..done
            },
            None => newest,
        }))
    }

    fn from_row(r: &rusqlite::Row) -> rusqlite::Result<Newest> {
        // A payload that will not parse cannot be inverted from. `Value::Null`
        // rather than an error here so the per-op arms below each say what they
        // needed and did not find, naming the key — a bare "malformed payload"
        // tells the operator nothing about which undo failed or why.
        let payload: Option<String> = r.get(3)?;
        let payload = payload.and_then(|s| serde_json::from_str(&s).ok());
        Ok(Newest {
            id: r.get(0)?,
            entity_id: r.get(1)?,
            op: r.get(2)?,
            payload: payload.unwrap_or(Value::Null),
            ts: r.get(4)?,
            step: r.get(5)?,
            spawn: None,
        })
    }

    /// Why `undo` would refuse this event now, or `None` when it would not.
    ///
    /// It runs the whole undo and never commits it, so the answer cannot differ
    /// from what `undo` does. It takes the transaction, which rolls back when
    /// it is dropped: also on an error or a panic, and nobody can commit it.
    pub(super) fn refusal(&self, engine: &Engine, tx: MutationContext) -> Option<String> {
        self.undo_on(engine, &tx).err().map(|e| e.message)
    }
}
