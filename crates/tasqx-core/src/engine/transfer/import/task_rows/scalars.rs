//! Merging a task's own columns with the stored copy's, per field (D189).

use super::*;

/// Which side a merged task's differing fields came from, and how far its
/// tracked total moved: `(took, from_payload, from_store, tracked_delta)`.
pub(super) type MergeOutcome = (&'static str, Vec<&'static str>, Vec<&'static str>, i64);

impl ImportState {
    pub(super) fn merge_task_scalars(
        &self,
        tx: &rusqlite::Transaction,
        id: &str,
        take_payload: bool,
        now_ts: Timestamp,
        payload: (&str, Option<i64>, Option<i64>),
        tw: &mut TaskWrite,
    ) -> Result<MergeOutcome, ApiError> {
        let (modified, tracked_seconds, tracked_adjustment_seconds) = payload;
        let TaskWrite {
            w,
            tracked: w_tracked,
            adjustment: w_adjustment,
            created: w_created,
            modified: w_modified,
            urgency: w_urgency,
            write,
        } = tw;
        let held = Engine::stored_scalars(tx, id)?;
        let store_events = Engine::stored_task_events(tx, id, &self.fresh_events)?;
        let payload_events: &[field_merge::LoggedEvent] = self
            .payload_task_events
            .get(id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        // Only two logs that both hold the task's `add` are its
        // history. A legacy export, a hand-written document, or a
        // store the task reached through one (whose log is a lone
        // `import`) has nothing to read a field's last writer from,
        // so D185's whole-row rule stands.
        let per_field = field_merge::both_hold_the_add(&store_events, payload_events);
        let fallback = if take_payload {
            field_merge::Side::Payload
        } else {
            field_merge::Side::Store
        };
        let mut chosen = held.scalars.clone();
        let (mut from_payload, mut from_store) = (Vec::new(), Vec::new());
        for (group, fields) in field_merge::GROUPS {
            let side = if per_field {
                let tie = field_merge::tie_side(
                    &held.modified,
                    modified,
                    &fields
                        .iter()
                        .map(|f| held.scalars.get(f))
                        .collect::<Vec<_>>(),
                    &fields.iter().map(|f| w.get(f)).collect::<Vec<_>>(),
                );
                field_merge::group_winner(&store_events, payload_events, group, tie)
            } else {
                fallback
            };
            for f in *fields {
                if held.scalars.get(f) != w.get(f) {
                    match side {
                        field_merge::Side::Payload => from_payload.push(*f),
                        field_merge::Side::Store => from_store.push(*f),
                    }
                }
                if side == field_merge::Side::Payload {
                    chosen.0.insert(f, w.get(f).clone());
                }
            }
        }
        let payload_pair = (
            tracked_seconds.unwrap_or(0),
            tracked_adjustment_seconds.unwrap_or(0),
        );
        let (tracked_to, adjustment_to) = if per_field {
            // The timer each copy, and the merged row, keeps running:
            // an interval nobody closed is not banked when it is
            // that timer.
            let running = |row: &field_merge::Scalars| {
                (row.get("status") == "active")
                    .then(|| row.text("active_since"))
                    .flatten()
                    .and_then(|s| parse_ts(&s))
            };
            field_merge::merged_tracked(
                (held.tracked, held.adjustment),
                payload_pair,
                &store_events,
                payload_events,
                &field_merge::Running {
                    stored: running(&held.scalars),
                    payload: running(w),
                    merged: running(&chosen),
                },
            )
        } else if take_payload {
            // The upsert's own COALESCE rule, spelled out so the
            // report can say what moved.
            (
                tracked_seconds.unwrap_or(held.tracked),
                tracked_adjustment_seconds.unwrap_or(if tracked_seconds.is_none() {
                    held.adjustment
                } else {
                    0
                }),
            )
        } else {
            (held.tracked, held.adjustment)
        };
        if per_field {
            // `modified` is merged too — the later of the two — so
            // both directions leave the same stamp; a copy already
            // holding it and every merged value writes nothing.
            let later_stamp = parse_ts(modified) > parse_ts(&held.modified);
            *write = chosen != held.scalars
                || tracked_to != held.tracked
                || adjustment_to != held.adjustment
                || later_stamp;
            *w_urgency = urgency::score_at(
                chosen.text("priority").as_deref().and_then(Priority::parse),
                chosen.text("due").as_deref(),
                &held.created,
                now_ts,
            );
            *w = chosen;
            (*w_tracked, *w_adjustment) = (Some(tracked_to), Some(adjustment_to));
            *w_created = held.created;
            if !later_stamp {
                *w_modified = held.modified;
            }
        }
        // Which copy supplied the fields that differed: both is
        // `mixed`, and nothing differing names D185's side.
        let took = match (from_payload.is_empty(), from_store.is_empty()) {
            (false, true) => "payload",
            (true, false) => "store",
            (false, false) => "mixed",
            (true, true) if take_payload => "payload",
            (true, true) => "store",
        };
        Ok((
            took,
            from_payload,
            from_store,
            tracked_to.saturating_sub(held.tracked),
        ))
    }
}

/// D189: the stored copy of a known task, in the shape [`field_merge`]
/// compares against the payload's.
struct HeldRow {
    scalars: field_merge::Scalars,
    tracked: i64,
    adjustment: i64,
    created: String,
    modified: String,
}

impl Engine {
    /// The row `store.import` is about to merge onto, read inside its own
    /// transaction.
    fn stored_scalars(tx: &rusqlite::Transaction, id: &str) -> Result<HeldRow, ApiError> {
        const COLS: [&str; 17] = [
            "title",
            "status",
            "priority",
            "project",
            "due",
            "scheduled",
            "wait",
            "estimate",
            "recurrence",
            "remind",
            "completed",
            "active_since",
            "budget_tokens",
            "delivered_annotation_id",
            "spawned_from",
            "claimed_by",
            "claim_expires",
        ];
        let sql = format!(
            "SELECT {}, tracked_seconds, tracked_adjustment_seconds, created, modified \
             FROM tasks WHERE id = ?1",
            COLS.join(", ")
        );
        Ok(tx.query_row(&sql, params![id], |r| {
            let mut scalars = HashMap::new();
            for (i, col) in COLS.iter().enumerate() {
                let v = match r.get::<_, SqlValue>(i)? {
                    SqlValue::Integer(n) => json!(n),
                    SqlValue::Text(s) => json!(s),
                    _ => Value::Null,
                };
                scalars.insert(*col, v);
            }
            Ok(HeldRow {
                scalars: field_merge::Scalars(scalars),
                tracked: r.get(COLS.len())?,
                adjustment: r.get(COLS.len() + 1)?,
                created: r.get(COLS.len() + 2)?,
                modified: r.get(COLS.len() + 3)?,
            })
        })?)
    }
}
