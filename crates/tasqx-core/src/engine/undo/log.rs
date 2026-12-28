//! The log as `undo` reads it: from its end back, with what is undone already.

use std::collections::HashSet;

use super::change::Change;
use super::touched::{collide, goes_with};
use super::*;

/// What reads past in every walk: these two change nothing.
pub(super) const CHANGES: &str =
    "SELECT e.id, e.entity_id, e.op, e.payload, e.ts, e.step, s.actor, \
     (SELECT r.step FROM events r WHERE e.op = 'undo' \
      AND r.id = json_extract(e.payload, '$.reverted')), s.redoes \
     FROM events e LEFT JOIN steps s ON s.id = e.step \
     WHERE e.op NOT IN ('briefed', 'git.ref') AND e.rowid >= ?1 ORDER BY e.rowid DESC";

/// Which events and steps an `undo` took back. An undo is written after what it
/// takes back, so a walk from the end sees it first.
#[derive(Default)]
pub(super) struct Undone {
    events: HashSet<String>,
    steps: HashSet<i64>,
    /// The undos themselves, with what one writes beside its `undo` events.
    pub(super) undos: HashSet<i64>,
}

impl Undone {
    pub(super) fn see(&mut self, change: &Change) {
        if change.op == "undo" {
            let id = change.payload["reverted"].as_str().unwrap_or("");
            self.events.insert(id.to_string());
            self.undos.extend(change.step);
            // The whole step, with the `add` of a next occurrence, which no
            // `undo` names.
            self.steps.extend(change.undid);
        }
    }

    /// An undo and what it took back cancel each other out.
    fn stands(&self, change: &Change) -> bool {
        let of_an_undo = change.op == "undo"
            || !change.payload["undoes"].is_null()
            || change.step.is_some_and(|step| self.undos.contains(&step));
        let undone = self.events.contains(&change.id)
            || change.step.is_some_and(|step| self.steps.contains(&step));
        !of_an_undo && !undone
    }
}

/// Where a step stands before anybody tries to take it back.
#[derive(PartialEq)]
pub(super) enum Stands {
    Yes,
    Undone,
    IsAnUndo,
}

/// Every change from one step to the end of the log, newest first.
pub(super) struct Log {
    changes: Vec<Change>,
    undone: Undone,
}

impl Log {
    pub(super) fn since(tx: &Transaction, step: i64) -> Result<Log, ApiError> {
        let sql = "SELECT MIN(rowid) FROM events WHERE step = ?1";
        let from: Option<i64> = tx.query_row(sql, [step], |r| r.get(0))?;
        let from = from.ok_or_else(|| {
            ApiError::not_found(format!("there is no step {step} in this store"), None)
        })?;
        let mut undone = Undone::default();
        let mut changes = Vec::new();
        for change in tx.prepare(CHANGES)?.query_map([from], Change::from_row)? {
            let change = change?;
            undone.see(&change);
            changes.push(change);
        }
        Ok(Log { changes, undone })
    }

    pub(super) fn stands(&self, step: i64) -> Stands {
        if self.undone.undos.contains(&step) {
            return Stands::IsAnUndo;
        }
        match self.undone.steps.contains(&step) {
            true => Stands::Undone,
            false => Stands::Yes,
        }
    }

    /// The changes of a step, newest first. A completion and the next occurrence
    /// it made are one change (D215), and so are an `add` and what the same call
    /// wrote with it (D392).
    pub(super) fn of(&self, step: i64) -> Vec<Change> {
        let mut out: Vec<Change> = Vec::new();
        for change in self.changes.iter().filter(|c| c.step == Some(step)) {
            let made = out.last().filter(|next| {
                let from = next.payload["spawned_from"].as_str();
                change.op == "done" && next.op == "add" && from == Some(&change.entity_id)
            });
            let spawn = made.map(|next| next.entity_id.clone());
            if spawn.is_some() {
                out.pop();
            }
            out.push(Change {
                spawn,
                ..change.clone()
            });
        }
        let adds = out.iter().filter(|change| change.op == "add");
        let added: HashSet<String> = adds.map(|add| add.entity_id.clone()).collect();
        out.retain(|change| !change.is_part_of_an_add(&added));
        out
    }

    /// The newest later change that wrote what taking `change` back would write.
    pub(super) fn in_the_way(&self, change: &Change) -> Option<&Change> {
        let later = self.changes.iter().take_while(|c| c.id != change.id);
        later
            .filter(|c| c.step.is_none() || c.step != change.step)
            .find(|c| self.undone.stands(c) && goes_with(change, c))
    }

    /// The newest change after the step `undo` that somebody else than `caller`
    /// made to what `change` wrote.
    pub(super) fn changed_since(
        &self,
        undo: i64,
        change: &Change,
        caller: &str,
    ) -> Option<&Change> {
        let later = self.changes.iter().take_while(|c| c.step != Some(undo));
        later
            .filter(|c| c.actor.as_deref() != Some(caller))
            .find(|c| self.undone.stands(c) && collide(change, c))
    }

    /// How many changes without a step came after this step (D391).
    pub(super) fn passed_over(&self, step: i64) -> usize {
        let later = self.changes.iter().take_while(|c| c.step != Some(step));
        let by_itself = ["reminded", "tokens.attributed"];
        later
            .filter(|c| c.step.is_none() && !by_itself.contains(&c.op.as_str()))
            .count()
    }
}

/// The step that `undo` takes when nobody names one: the newest of `actor` that
/// is no undo and not undone. `skip` asks for the one before that.
pub(super) fn newest_own(
    conn: &Connection,
    actor: &str,
    skip: Option<i64>,
) -> Result<Option<i64>, ApiError> {
    let Some(first) = first_step(conn)? else {
        return Ok(None);
    };
    let mut undone = Undone::default();
    for change in conn
        .prepare(CHANGES)?
        .query_map([first], Change::from_row)?
    {
        let change = change?;
        undone.see(&change);
        let step = change.step.filter(|step| Some(*step) != skip);
        let taken = |step: &i64| undone.steps.contains(step) || undone.undos.contains(step);
        if let Some(step) = step.filter(|step| !taken(step)) {
            if change.actor.as_deref() == Some(actor) {
                return Ok(Some(step));
            }
        }
    }
    Ok(None)
}

/// The event that wrote the first step, by `rowid`. The log before it has no
/// numbers, and can be long. Steps take their numbers in the order they write.
pub(super) fn first_step(conn: &Connection) -> Result<Option<i64>, ApiError> {
    let sql = "SELECT rowid FROM events WHERE step IS NOT NULL ORDER BY step, rowid LIMIT 1";
    Ok(conn.query_row(sql, [], |r| r.get(0)).optional()?)
}
