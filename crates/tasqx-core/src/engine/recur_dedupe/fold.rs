//! Folding one pair into the copy that stays, until no pair is left.

use super::copies::{copy_log, next_pair, read_copy, Copy};
use super::moved_rows::{
    ids_owned_by, move_annotations, move_checks, rekey_row, repoint_link_ends,
};
use super::*;

/// Fold every recurrence group in the store into its lowest id, one report
/// row per task removed, until no group is left. Re-pointing a dropped
/// copy's successors onto the survivor can form a new group one generation
/// down, so the loop reads the groups afresh after every fold.
///
/// `payload_events` is the document's task events by task id, as the event
/// pass read them.
pub(in crate::engine) fn fold_duplicate_occurrences(
    tx: &Transaction,
    payload_events: &HashMap<String, Vec<field_merge::LoggedEvent>>,
) -> Result<Vec<Value>, ApiError> {
    let mut report = Vec::new();
    while let Some((kept, dropped)) = next_pair(tx)? {
        report.push(fold(tx, &kept, &dropped, payload_events)?);
        // D375: the dropped copy can bring a count that was corrected on the
        // one that stays.
        tokens::Corrections::read(tx, &kept)?.apply(tx, &kept)?;
    }
    Ok(report)
}

/// Move everything `dropped` owns onto `kept`, merge the scalars, delete
/// `dropped`, and report it.
fn fold(
    tx: &Transaction,
    kept: &str,
    dropped: &str,
    payload_events: &HashMap<String, Vec<field_merge::LoggedEvent>>,
) -> Result<Value, ApiError> {
    let k = read_copy(tx, kept)?;
    let d = read_copy(tx, dropped)?;
    let parent_short: Option<i64> = tx
        .query_row(
            "SELECT short_id FROM tasks WHERE id = ?1",
            params![k.parent],
            |r| r.get(0),
        )
        .optional()?;
    let mut changed = false;

    let notes = move_annotations(tx, kept, dropped, &mut changed)?;
    move_checks(tx, kept, dropped, &mut changed)?;
    for old in ids_owned_by(tx, "token_usage", dropped)? {
        rekey_row(tx, "token_usage", &old, dropped, kept, &mut changed)?;
    }
    changed |= tx.execute(
        "INSERT OR IGNORE INTO task_tags (task_id, tag_id) \
         SELECT ?1, tag_id FROM task_tags WHERE task_id = ?2",
        params![kept, dropped],
    )? > 0;
    tx.execute("DELETE FROM task_tags WHERE task_id = ?1", params![dropped])?;

    for col in ["task_id", "depends_on_id"] {
        changed |= tx.execute(
            &format!("UPDATE OR IGNORE dependencies SET {col} = ?1 WHERE {col} = ?2"),
            params![kept, dropped],
        )? > 0;
        tx.execute(
            &format!("DELETE FROM dependencies WHERE {col} = ?1"),
            params![dropped],
        )?;
    }
    let (edge_ids, edges) = break_cycles(tx, kept)?;
    changed |= !edges.is_empty();

    changed |= repoint_link_ends(tx, NodeType::Task, dropped, kept)?;
    tx.execute(
        "DELETE FROM links WHERE from_type = ?1 AND to_type = ?1 AND from_id = ?2 AND to_id = ?2",
        params![NodeType::Task.as_str(), kept],
    )?;

    // Both copies' logs, read before the dropped copy's events move.
    let kept_log = copy_log(tx, kept, payload_events)?;
    let dropped_log = copy_log(tx, dropped, payload_events)?;

    // The status group follows the latest status event in either log, D189's
    // rule, with its tie-break; a fixed rank would let a copy that was
    // started once stay running after a later stop on the other.
    let group = |c: &Copy| {
        [
            json!(c.status),
            json!(c.completed),
            json!(c.active_since),
            json!(c.delivered),
        ]
    };
    let (kv, dv) = (group(&k), group(&d));
    let tie = field_merge::tie_side(
        &k.modified,
        &d.modified,
        &kv.iter().collect::<Vec<_>>(),
        &dv.iter().collect::<Vec<_>>(),
    );
    let dropped_wins = field_merge::group_winner(&kept_log, &dropped_log, "status", tie)
        == field_merge::Side::Payload;
    let (status, completed, active_since, delivered) = if dropped_wins {
        let pin = d.delivered.as_ref().and_then(|p| notes.get(p)).cloned();
        (
            d.status.clone(),
            d.completed.clone(),
            d.active_since.clone(),
            pin,
        )
    } else {
        (
            k.status.clone(),
            k.completed.clone(),
            k.active_since.clone(),
            k.delivered.clone(),
        )
    };
    changed |= (&status, &completed, &active_since, &delivered)
        != (&k.status, &k.completed, &k.active_since, &k.delivered);

    // Time, D189's way: both copies are one task, so their two logs are its
    // history. The total is what the union of the logs counts plus the
    // larger unexplained residual, a symmetric function of the two copies,
    // and an event arriving twice (the other store folded first) is one
    // event, so nothing is counted twice and later work on either copy is.
    let running = |c: &Copy| {
        (c.status == "active")
            .then(|| c.active_since.as_deref().and_then(parse_ts))
            .flatten()
    };
    let (tracked, adjustment) = field_merge::merged_tracked(
        (k.tracked, k.adjustment),
        (d.tracked, d.adjustment),
        &kept_log,
        &dropped_log,
        &field_merge::Running {
            stored: running(&k),
            payload: running(&d),
            merged: (status == "active")
                .then(|| active_since.as_deref().and_then(parse_ts))
                .flatten(),
        },
    );
    changed |= (tracked, adjustment) != (k.tracked, k.adjustment);

    tx.execute(
        "UPDATE events SET entity_id = ?1 WHERE entity = ?2 AND entity_id = ?3",
        params![kept, Entity::Task.as_str(), dropped],
    )?;
    tx.execute(
        "UPDATE tasks SET spawned_from = ?1 WHERE spawned_from = ?2",
        params![kept, dropped],
    )?;
    tx.execute("DELETE FROM tasks WHERE id = ?1", params![dropped])?;
    // `rev` moves when the survivor did, so an export taken before the fold
    // is stale to the #177 guard; `modified` stays, since nobody edited it.
    tx.execute(
        "UPDATE tasks SET status = ?1, completed = ?2, active_since = ?3, \
         delivered_annotation_id = ?4, tracked_seconds = ?5, \
         tracked_adjustment_seconds = ?6, \
         rev = rev + ?7 WHERE id = ?8",
        params![
            status,
            completed,
            active_since,
            delivered,
            tracked,
            adjustment,
            i64::from(changed),
            kept
        ],
    )?;

    Ok(json!({
        "kept": k.short_id,
        "dropped": d.short_id,
        "spawned_from": parent_short,
        "kept_id": kept,
        "dropped_id": dropped,
        "dropped_status": d.status,
        "status": status,
        "dropped_dependencies": edges,
        "dropped_dependency_ids": edge_ids,
    }))
}

/// Two copies wired into opposite ends of one chain close a cycle once they
/// are one task. Each of the survivor's own edges that now closes one is
/// dropped, lowest id first, and its target's id and short id returned, so the
/// import still lands and the two stores can go on syncing. An edge between the
/// two copies is one onto the task itself now, and goes without a word.
fn break_cycles(tx: &Transaction, kept: &str) -> Result<(Vec<String>, Vec<i64>), ApiError> {
    tx.execute(
        "DELETE FROM dependencies WHERE task_id = ?1 AND depends_on_id = ?1",
        params![kept],
    )?;
    let blockers: Vec<(String, i64)> = {
        let mut stmt = tx.prepare(
            "SELECT d.depends_on_id, t.short_id FROM dependencies d \
             JOIN tasks t ON t.id = d.depends_on_id WHERE d.task_id = ?1 ORDER BY d.depends_on_id",
        )?;
        let rows = stmt.query_map(params![kept], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<Result<_, _>>()?
    };
    let mut dropped = Vec::new();
    for (b, short) in blockers {
        if reaches(tx, &b, kept)? {
            tx.execute(
                "DELETE FROM dependencies WHERE task_id = ?1 AND depends_on_id = ?2",
                params![kept, b],
            )?;
            dropped.push((b, short));
        }
    }
    Ok(dropped.into_iter().unzip())
}
