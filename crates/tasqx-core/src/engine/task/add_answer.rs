//! What `task.add` answers.

use super::*;

/// What `task.add` answers before the optional keys, from the row it wrote.
pub(super) struct Added<'a> {
    pub(super) id: &'a str,
    pub(super) short_id: i64,
    pub(super) status: &'a str,
    pub(super) project: Option<String>,
    pub(super) urgency: f64,
    pub(super) recurrence: Option<String>,
    pub(super) title: &'a str,
    pub(super) due: Option<String>,
    pub(super) tags: Vec<String>,
    pub(super) scheduled: Option<String>,
}

pub(super) fn add_answer(a: Added<'_>) -> Value {
    let Added {
        id,
        short_id,
        status,
        project,
        urgency,
        recurrence,
        title,
        due,
        tags,
        scheduled,
    } = a;
    let status_text = status;
    let urg = urgency;
    json!({
        "id": id,
        "short_id": short_id,
        "status": status_text,
        // D21: the project this task actually landed in. When it was
        // inherited from the default rather than named on the command, this
        // is the ONLY place the caller learns where it went — "silently
        // lands in prive.klussen" was this field not existing.
        "project": project,
        "urgency": urg,
        "recurrence": recurrence,
        // #191: the CLI's inline sugar scanner can silently rewrite `title`
        // (eating a `key:value`-shaped interior word) and fabricate `due`
        // out of nothing the caller stated as a date — and `--json` echoed
        // none of it, so the one caller most likely to hit this (an agent
        // writing an English title) could not detect it. Additive per D56.
        "title": title,
        "due": due,
        "tags": tags,
        // tasqx audit #174 (D69 gap): `status` alone tells a caller its
        // task landed in `backlog`, not WHY — an ambiguous `scheduled`
        // value like `in 3 days` is exactly the thing the caller cannot
        // predict the parse of, and it is precisely what flips this bit.
        // Additive per D56, the same move D85 already made for `due`.
        "scheduled": scheduled,
    })
}
