//! The rows that move from the dropped copy to the one that stays.

use super::folded_ids::{folded_id, original_id};
use super::*;

/// The ids of the rows in `table` that `task` owns, oldest first. `table` is
/// always a literal from this module.
pub(super) fn ids_owned_by(
    tx: &Transaction,
    table: &str,
    task: &str,
) -> Result<Vec<String>, ApiError> {
    let mut stmt = tx.prepare(&format!(
        "SELECT id FROM {table} WHERE task_id = ?1 ORDER BY id"
    ))?;
    let rows = stmt.query_map(params![task], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Move the dropped copy's notes, returning old id to the id each now lives
/// under. A live note the survivor already holds word for word is the D170
/// copy of the description: it goes, and a link to it follows to the
/// survivor's.
pub(super) fn move_annotations(
    tx: &Transaction,
    kept: &str,
    dropped: &str,
    changed: &mut bool,
) -> Result<HashMap<String, String>, ApiError> {
    let mut moved = HashMap::new();
    for old in ids_owned_by(tx, "annotations", dropped)? {
        let twin: Option<String> = tx
            .query_row(
                "SELECT k.id FROM annotations k JOIN annotations d ON d.body = k.body \
                 WHERE d.id = ?1 AND d.removed IS NULL AND k.task_id = ?2 \
                 AND k.removed IS NULL ORDER BY k.id LIMIT 1",
                params![old, kept],
                |r| r.get(0),
            )
            .optional()?;
        let to = match twin {
            Some(twin) => {
                tx.execute("DELETE FROM annotations WHERE id = ?1", params![old])?;
                twin
            }
            None => rekey_row(tx, "annotations", &old, dropped, kept, changed)?,
        };
        *changed |= repoint_link_ends(tx, NodeType::Annotation, &old, &to)?;
        moved.insert(old, to);
    }
    Ok(moved)
}

/// A check the survivor already holds with the same body, state and evidence
/// is the D170 copy of the criterion and goes; every other check moves.
pub(super) fn move_checks(
    tx: &Transaction,
    kept: &str,
    dropped: &str,
    changed: &mut bool,
) -> Result<(), ApiError> {
    for old in ids_owned_by(tx, "checks", dropped)? {
        let twin: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM checks k JOIN checks d ON d.body = k.body \
             AND d.state = k.state AND d.evidence IS k.evidence \
             WHERE d.id = ?1 AND k.task_id = ?2)",
            params![old, kept],
            |r| r.get(0),
        )?;
        if twin {
            tx.execute("DELETE FROM checks WHERE id = ?1", params![old])?;
        } else {
            rekey_row(tx, "checks", &old, dropped, kept, changed)?;
        }
    }
    Ok(())
}

/// Hand row `old` of `table`, owned by `owner`, to `kept` under its folded
/// id. When that id is already there, this fold ran before, here or where the
/// row came from, and the arriving copy is deleted instead. Returns the id the
/// row now lives under.
pub(super) fn rekey_row(
    tx: &Transaction,
    table: &str,
    old: &str,
    owner: &str,
    kept: &str,
    changed: &mut bool,
) -> Result<String, ApiError> {
    let new = folded_id(&original_id(old, owner), kept);
    let held: bool = tx.query_row(
        &format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE id = ?1)"),
        params![new],
        |r| r.get(0),
    )?;
    if held {
        tx.execute(&format!("DELETE FROM {table} WHERE id = ?1"), params![old])?;
    } else {
        tx.execute(
            &format!("UPDATE {table} SET id = ?1, task_id = ?2 WHERE id = ?3"),
            params![new, kept, old],
        )?;
        *changed = true;
    }
    Ok(new)
}

/// Re-point every link end naming `(kind, from)` at `(kind, to)`, reporting
/// whether any moved. A link that would duplicate one already there is
/// dropped, the UNIQUE key's rule.
pub(super) fn repoint_link_ends(
    tx: &Transaction,
    kind: NodeType,
    from: &str,
    to: &str,
) -> Result<bool, ApiError> {
    let mut moved = false;
    for end in ["from", "to"] {
        moved |= tx.execute(
            &format!(
                "UPDATE OR IGNORE links SET {end}_id = ?1 WHERE {end}_type = ?2 AND {end}_id = ?3"
            ),
            params![to, kind.as_str(), from],
        )? > 0;
        tx.execute(
            &format!("DELETE FROM links WHERE {end}_type = ?1 AND {end}_id = ?2"),
            params![kind.as_str(), from],
        )?;
    }
    Ok(moved)
}
