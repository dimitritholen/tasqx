//! The next instance of a recurring task.

use super::*;
use crate::datetime::local_day::{date_marker, local_date};

/// When the next instance of a recurring task is, field by field.
pub(in crate::engine) struct NextDates {
    pub(in crate::engine) due: Option<String>,
    pub(in crate::engine) scheduled: Option<String>,
    pub(in crate::engine) wait: Option<String>,
    pub(in crate::engine) remind: Option<String>,
}

impl NextDates {
    /// The dates of `template`, moved by `rule` past its completion at `now_ts`.
    pub(in crate::engine) fn of(
        template: &Task,
        rule: &str,
        now_ts: Timestamp,
    ) -> Result<NextDates, ApiError> {
        let rule = recur::parse_rule(rule)?;
        // Anchor on the current due, else the scheduled, else the date of the
        // completion here, spelled as a date without a time (D377). NOT the raw `now_ts`: every other date this tool
        // stores is a clean midnight or clock minute, and anchoring on the
        // unrounded completion instant carried its nanoseconds into the spawned
        // due forever, drifting a little further each cycle (audit #231.2).
        let anchor = template
            .due
            .as_deref()
            .or(template.scheduled.as_deref())
            .and_then(parse_ts)
            .unwrap_or_else(|| date_marker(local_date(now_ts)));
        let next = recur::next_after(&rule, anchor, now_ts)?;
        let delta = next.as_second() - anchor.as_second();

        // Shift every present date field by the same delta so their relative
        // offsets are preserved; the anchor field lands exactly on `next`.
        let mut due = shift_ts(template.due.as_deref(), delta);
        let scheduled = shift_ts(template.scheduled.as_deref(), delta);
        if due.is_none() && scheduled.is_none() {
            due = Some(next.to_string());
        }
        // Carry the reminder onto the new instance (§9). A `due`-anchored offset
        // is symbolic, so it rides along unchanged and re-anchors on the new due
        // for free. An *absolute* remind is a date field like scheduled/wait, so
        // it shifts by the same delta — carrying it verbatim would hand the fresh
        // instance an already-past instant that fires the moment it spawns.
        let remind = match template.remind.as_deref().and_then(remind::parse_spec) {
            Some(remind::Remind::At(_)) => shift_ts(template.remind.as_deref(), delta),
            _ => template.remind.clone(),
        };
        Ok(NextDates {
            due,
            scheduled,
            wait: shift_ts(template.wait.as_deref(), delta),
            remind,
        })
    }
}

impl Engine {
    /// If `template` carries a recurrence rule, create the next instance inside
    /// `tx` with its dates advanced per the rule (missed slots collapse to one,
    /// D2). Returns the spawned instance's summary, or `None` when there is no
    /// rule. `ts` is the completion instant (RFC3339); it is the reference `now`
    /// the collapse logic advances past.
    pub(super) fn spawn_next(
        &self,
        tx: &Transaction,
        template: &Task,
        template_tags: &[String],
        ts: &str,
    ) -> Result<Option<Value>, ApiError> {
        let Some(rule_str) = template.recurrence.as_deref() else {
            return Ok(None);
        };
        let now_ts =
            parse_ts(ts).ok_or_else(|| ApiError::internal("completion timestamp unparseable"))?;
        let dates = NextDates::of(template, rule_str, now_ts)?;
        // D191: `(spawned_from, due, scheduled)` is what one occurrence IS.
        // A completion after a reopen lands on the slot the first completion
        // already filled, and a second row there would be a duplicate the
        // next import folds away; so the slot spawns once.
        let slot_taken: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM tasks WHERE spawned_from = ?1 \
             AND due IS ?2 AND scheduled IS ?3)",
            params![template.id, dates.due, dates.scheduled],
            |r| r.get(0),
        )?;
        if slot_taken {
            return Ok(None);
        }

        // Same rule as `task_add`, on the shifted timestamps, against this
        // completion's instant rather than a second reading of the clock.
        let status = effective_status(
            Status::Backlog,
            dates.wait.as_deref(),
            dates.scheduled.as_deref(),
            now_ts,
        );
        let urg = urgency::score(template.priority, dates.due.as_deref(), ts);

        let new_id = crate::clock::uuid_v7().to_string();
        let new_short = alloc_short_id(tx)?;
        tx.execute(
            &format!(
                "INSERT INTO tasks ({TASK_COLS}, spawned_from) VALUES \
                 (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23)"
            ),
            params![
                new_id,
                new_short,
                template.title,
                status.as_str(),
                template.priority.map(|x| x.as_str()),
                template.project,
                dates.due,
                dates.scheduled,
                dates.wait,
                template.estimate,
                template.recurrence, // carry the rule forward
                urg,
                Option::<String>::None, // active_since
                0i64,                   // tracked_seconds
                1i64,                   // rev
                ts,
                ts,
                Option::<String>::None, // completed
                dates.remind,
                // A recurring template's budget carries to each occurrence, as
                // `estimate` and `recurrence` do: the next instance is the same
                // work again and is the same size.
                template.budget_tokens,
                Option::<String>::None, // delivered_annotation_id
                0i64, // tracked_adjustment_seconds: the next occurrence has no time yet
                template.id,            // D170: spawned_from
            ],
        )?;
        for tag in template_tags {
            ensure_tag_link(tx, &new_id, tag)?;
        }
        // D170 (finding #628): the next occurrence is the same work again, so
        // it carries what describes the work — the OLDEST live note, verbatim,
        // as a new note of its own — and what would prove it done: every
        // check, reset to open with no evidence. Later notes are the history
        // of the occurrence that just closed and stay with it. No events of
        // their own: the spawn's `add` is the one event this spawn writes, so
        // `undo` (which refuses `add`) cannot peel the copies off it.
        tx.execute(
            "INSERT INTO annotations (id, task_id, body, created) \
             SELECT ?1, ?2, body, ?3 FROM annotations \
             WHERE task_id = ?4 AND removed IS NULL ORDER BY id LIMIT 1",
            params![crate::clock::uuid_v7().to_string(), new_id, ts, template.id],
        )?;
        let check_bodies: Vec<(String, i64)> = {
            let mut stmt = tx.prepare(
                "SELECT body, position FROM checks WHERE task_id = ?1 ORDER BY position",
            )?;
            let rows = stmt.query_map(params![template.id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<Result<_, _>>()?
        };
        for (body, position) in check_bodies {
            tx.execute(
                "INSERT INTO checks (id, task_id, body, state, evidence, position, created, \
                 modified) VALUES (?1, ?2, ?3, 'open', NULL, ?4, ?5, ?5)",
                params![
                    crate::clock::uuid_v7().to_string(),
                    new_id,
                    body,
                    position,
                    ts
                ],
            )?;
        }
        insert_event(
            tx,
            Entity::Task,
            &new_id,
            "add",
            &json!({
                "title": template.title,
                "status": status.as_str(),
                "recurrence": template.recurrence,
                "spawned_from": template.id,
            }),
        )?;

        Ok(Some(json!({
            "short_id": new_short,
            "id": new_id,
            "status": status.as_str(),
            "due": dates.due,
            "scheduled": dates.scheduled,
        })))
    }
}
