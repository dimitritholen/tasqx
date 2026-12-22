//! The names a refusal's commands need, taken from the event it is about.

use super::*;

/// Placeholders the payload answers under a key of its own.
const FROM_PAYLOAD: [(&str, &str); 8] = [
    ("<name>", "name"),
    ("<previous>", "previous"),
    ("<holder>", "holder"),
    ("<blocker>", "depends_on"),
    ("<original>", "of"),
    ("<from>", "from"),
    ("<to>", "to"),
    ("<relation>", "relation"),
];

/// `text` with `<ref>`, `<id>` and the like replaced by what the event on
/// `entity_id` holds, so a command in it can be copied and run.
///
/// A name the event does not hold stays as it is. So does one a shell would
/// not read as a single plain word, such as a project called `day job`: the
/// reader quotes that better than a guess at their shell would.
pub(super) fn fill(tx: &Transaction, entity_id: &str, payload: &Value, text: &str) -> String {
    let named = FROM_PAYLOAD
        .iter()
        .map(|(name, key)| (*name, payload[*key].as_str().map(str::to_string)));
    let found = [
        ("<ref>", short_id(tx, entity_id)),
        ("<id>", Some(own_id(entity_id, payload))),
        ("<link>", duplicate_link(tx, entity_id, payload)),
        ("<measurement>", text_at(&payload["tokens"]["id"])),
        ("<task>", promoted(payload, "task:")),
        ("<doc>", promoted(payload, "memory:")),
    ];
    named
        .chain(found)
        .filter_map(|(name, value)| Some((name, value.filter(|v| is_plain(v))?)))
        .fold(text.to_string(), |out, (name, value)| {
            out.replace(name, &value)
        })
}

/// What the event is about: a note by its number, a part of a task (a check, a
/// measurement) by the id in the payload, anything else by its own id.
fn own_id(entity_id: &str, payload: &Value) -> String {
    match (&payload["short_id"], &payload["id"]) {
        (Value::Number(n), _) => n.to_string(),
        (_, Value::String(id)) => id.clone(),
        _ => entity_id.to_string(),
    }
}

fn text_at(value: &Value) -> Option<String> {
    value.as_str().map(str::to_string)
}

fn promoted(payload: &Value, kind: &str) -> Option<String> {
    let to = payload["promoted_to"].as_str()?;
    to.strip_prefix(kind).map(str::to_string)
}

/// A failed read here only leaves the placeholder: the refusal is the answer.
fn short_id(tx: &Transaction, id: &str) -> Option<String> {
    let sql = "SELECT short_id FROM tasks WHERE id = ?1";
    let n: i64 = tx.query_row(sql, params![id], |r| r.get(0)).ok()?;
    Some(n.to_string())
}

/// The `duplicates` link a `duplicate` event made or found.
fn duplicate_link(tx: &Transaction, id: &str, payload: &Value) -> Option<String> {
    let of = payload["of"].as_str()?;
    tx.query_row(
        "SELECT id FROM links WHERE from_type = 'task' AND from_id = ?1 \
         AND to_type = 'task' AND to_id = ?2 AND relation = 'duplicates'",
        params![id, of],
        |r| r.get(0),
    )
    .ok()
}

fn is_plain(value: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_.:/".contains(c);
    !value.is_empty() && !value.starts_with('-') && value.chars().all(plain)
}
