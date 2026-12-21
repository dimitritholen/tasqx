//! Tags: the one stored spelling (D172), the links to tasks, and folding what an
//! older binary wrote.

use rusqlite::{params, Connection, OptionalExtension, Transaction};

use super::events::insert_event;
use crate::error::ApiError;
use crate::types::Entity;

/// Load all tag names attached to a task, sorted for stable output.
pub(crate) fn task_tags(conn: &Connection, task_id: &str) -> Result<Vec<String>, ApiError> {
    let mut stmt = conn.prepare(
        "SELECT t.name FROM tags t \
         JOIN task_tags tt ON tt.tag_id = t.id \
         WHERE tt.task_id = ?1 ORDER BY t.name",
    )?;
    let rows = stmt.query_map(params![task_id], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

/// D172: the one spelling a tag is stored under — lowercased, Unicode-aware, so
/// `Perf` and `perf` are one tag. Whitespace is refused rather than rewritten:
/// a tag is one word on the command line and in the filter DSL, and guessing
/// between `has-space` and `has_space` for the caller would be a silent rename.
pub(crate) fn normalize_tag(name: &str) -> Result<String, ApiError> {
    if name.chars().any(char::is_whitespace) {
        return Err(ApiError::bad_request(format!(
            "tag {name:?} contains whitespace — a tag is one word; write it as {:?}",
            hyphenated(name)
        )));
    }
    Ok(name.to_lowercase())
}

/// `normalize_tag` over a list, duplicates collapsed in the order given, so
/// `["Perf", "perf"]` is one tag in the stored set and in the event payload.
pub fn normalize_tags(names: Vec<String>) -> Result<Vec<String>, ApiError> {
    let mut out: Vec<String> = Vec::with_capacity(names.len());
    for name in names {
        let tag = normalize_tag(&name)?;
        if !out.contains(&tag) {
            out.push(tag);
        }
    }
    Ok(out)
}

/// The lowercased name with each run of whitespace turned into one hyphen —
/// the migration's rewrite of a legacy spaced tag, and the spelling a refusal
/// suggests.
fn hyphenated(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
        .to_lowercase()
}

/// D172: fold the tags a store written before normalisation can hold — `UPPER`
/// beside `upper`, `has space` — into the stored spelling: lowercased, each
/// whitespace run a hyphen. A name that lands on an existing tag is MERGED: its
/// links are re-pointed at the survivor (a task carrying both keeps one link)
/// and its row is deleted, so no task loses a tag.
///
/// Unlike the silent repairs beside it, this one changes what a user sees on a
/// task, so each task it touched gets one `tag.normalize` event naming every
/// `{from, to}` it applied — `event.list {ref}` is the record of what the
/// migration did. It runs on every open; a store with nothing to fold reads
/// the tag table once and writes nothing.
pub(super) fn normalize_stored_tags(conn: &Connection) -> Result<(), ApiError> {
    if stale_tags(conn)?.is_empty() {
        return Ok(());
    }
    // IMMEDIATE, and the list re-read under the lock: a daemon and a one-shot
    // opening the same old store at once must not both apply (and log) it.
    let tx = Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
    fold_stale_tags(&tx)?;
    tx.commit()?;
    Ok(())
}

/// The fold [`normalize_stored_tags`] applies, inside a transaction that
/// already holds the write lock: its own on a stamped store, [`prepare`]'s
/// migration otherwise (D308).
pub(super) fn fold_stale_tags(tx: &Transaction) -> Result<(), ApiError> {
    let stale = stale_tags(tx)?;
    let mut changed: std::collections::BTreeMap<String, Vec<serde_json::Value>> =
        std::collections::BTreeMap::new();
    for (id, from, to) in &stale {
        let tasks: Vec<String> = tx
            .prepare("SELECT task_id FROM task_tags WHERE tag_id = ?1")?
            .query_map(params![id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let survivor: Option<String> = tx
            .query_row("SELECT id FROM tags WHERE name = ?1", params![to], |r| {
                r.get(0)
            })
            .optional()?;
        match survivor {
            Some(keep) => {
                tx.execute(
                    "INSERT OR IGNORE INTO task_tags (task_id, tag_id) \
                     SELECT task_id, ?2 FROM task_tags WHERE tag_id = ?1",
                    params![id, keep],
                )?;
                tx.execute("DELETE FROM task_tags WHERE tag_id = ?1", params![id])?;
                tx.execute("DELETE FROM tags WHERE id = ?1", params![id])?;
            }
            None => {
                tx.execute("UPDATE tags SET name = ?1 WHERE id = ?2", params![to, id])?;
            }
        }
        for task in tasks {
            changed
                .entry(task)
                .or_default()
                .push(serde_json::json!({ "from": from, "to": to }));
        }
    }
    for (task, tags) in changed {
        tx.execute(
            "UPDATE tasks SET rev = rev + 1 WHERE id = ?1",
            params![task],
        )?;
        insert_event(
            tx,
            Entity::Task,
            &task,
            "tag.normalize",
            &serde_json::json!({ "tags": tags }),
        )?;
    }
    Ok(())
}

/// Every stored tag whose name is not in the D172 form, as `(id, from, to)`.
///
/// `typeof` filters: an external writer can leave a NULL or INTEGER in either
/// column of this non-STRICT table, and a migration that errored on such a row
/// would refuse to open the store at all. A name that is nothing but
/// whitespace has no form to fold into and is left alone.
fn stale_tags(conn: &Connection) -> Result<Vec<(String, String, String)>, ApiError> {
    let rows = conn
        .prepare(
            "SELECT id, name FROM tags \
             WHERE typeof(id) = 'text' AND typeof(name) = 'text' ORDER BY name",
        )?
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .map(|(id, name)| {
            let to = hyphenated(&name);
            (id, name, to)
        })
        .filter(|(_, name, to)| name != to && !to.is_empty())
        .collect())
}

/// Ensure a tag row exists (by name) and link it to a task inside `tx`.
/// Returns silently if the link already exists.
///
/// `.optional()?`, not `.ok()`, for the same reason as [`get_config`]: only an
/// absent row is absence. `.ok()` folded every read fault — most reachably a
/// `tags.id` written as NULL or INTEGER by an external writer, which this
/// non-STRICT schema accepts — into the same `None` that means "first use of
/// this tag", so the function minted a fresh UUID and INSERTed. The operator
/// then saw `UNIQUE constraint failed: tags.name` on a column they never
/// touched, and the actual fault was never named.
///
/// The name is run through [`normalize_tag`] first (D172), so every door that
/// attaches a tag stores the same spelling whether or not it normalised first.
pub(crate) fn ensure_tag_link(
    tx: &Transaction,
    task_id: &str,
    tag_name: &str,
) -> Result<(), ApiError> {
    let tag_name = &normalize_tag(tag_name)?;
    let existing: Option<String> = tx
        .query_row(
            "SELECT id FROM tags WHERE name = ?1",
            params![tag_name],
            |r| r.get(0),
        )
        .optional()?;
    let tag_id = match existing {
        Some(id) => id,
        None => {
            let id = crate::clock::uuid_v7().to_string();
            tx.execute(
                "INSERT INTO tags (id, name) VALUES (?1, ?2)",
                params![id, tag_name],
            )?;
            id
        }
    };
    tx.execute(
        "INSERT OR IGNORE INTO task_tags (task_id, tag_id) VALUES (?1, ?2)",
        params![task_id, tag_id],
    )?;
    Ok(())
}
