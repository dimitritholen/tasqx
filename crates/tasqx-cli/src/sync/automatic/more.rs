//! Whether a store has something that a copy of it lacks.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use serde_json::Value;
use tasqx_core::memory_doc::source_identity;

/// Whether `export` holds something that somebody made and `snapshot` lacks: a
/// cloud client can put another computer's copy, or an older one, in the place
/// of ours, and say nothing.
///
/// Not whether they differ. Two stores that hold the same history can differ for
/// good, in the number of a task or the words of a project, and each would push
/// over the other for ever. So it asks for each event, which has one id
/// everywhere, and for each row under every name that a merge knows it by.
pub(in crate::sync) fn has_more(export: &Value, snapshot: &[u8]) -> bool {
    let Ok(snapshot) = serde_json::from_slice::<Value>(snapshot) else {
        return true;
    };
    let there: HashSet<String> = things(&snapshot).into_iter().flatten().collect();
    let is_there = |names: &Vec<String>| names.iter().any(|name| there.contains(name));
    !things(export).iter().all(is_there)
}

fn rows<'a>(doc: &'a Value, section: &str) -> &'a [Value] {
    doc[section]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
}

/// Each thing in `doc`, by all its names: a merge joins projects by name, docs
/// by source and links by what they join, and keeps the id it had.
fn things(doc: &Value) -> Vec<Vec<String>> {
    let mut all = Vec::new();
    for section in ["events", "tasks", "notes"] {
        all.extend(
            rows(doc, section)
                .iter()
                .map(|row| vec![by_id(section, row)]),
        );
    }
    let mut ends = HashMap::new();
    for (section, kind, key) in [
        ("projects", "project", "name"),
        ("docs", "memory", "source"),
    ] {
        for row in rows(doc, section) {
            let mut names = vec![by_id(section, row)];
            if let Some(joined_by) = joined_by(row, key) {
                names.push(format!("{section} {key} {joined_by}"));
                let id = row["id"].as_str().unwrap_or_default();
                ends.insert(format!("{kind}:{id}"), format!("{kind} {joined_by}"));
            }
            all.push(names);
        }
    }
    let end = |row: &Value, side: &str| {
        let end = row[side].as_str().unwrap_or_default();
        ends.get(end).cloned().unwrap_or_else(|| end.to_string())
    };
    all.extend(rows(doc, "links").iter().map(|row| {
        let joins = [
            end(row, "from"),
            row["relation"].to_string(),
            end(row, "to"),
        ];
        vec![by_id("links", row), format!("links {joins:?}")]
    }));
    all
}

/// What a merge joins `row` by. A source has more than one spelling (D340), a
/// name has one.
fn joined_by<'a>(row: &'a Value, key: &str) -> Option<Cow<'a, str>> {
    let name = row[key].as_str().filter(|name| !name.is_empty())?;
    Some(match key {
        "source" => source_identity(name),
        _ => name.into(),
    })
}

fn by_id(section: &str, row: &Value) -> String {
    format!("{section} {}", row["id"])
}
