//! The `fields` param of `task.list`: which keys a row may be cut down to.

use super::*;

/// The keys `task.list`'s `fields` param may name. Sorted, since it is read off
/// a `serde_json` object.
///
/// Source of truth for the same reasons as [`SORT_KEYS`], and it paid the same
/// price: the projection loop kept a key only `if let Some(v) = full.get(k)`,
/// so `fields:["short_id","titel"]` returned rows missing the field with
/// `ok: true` — a typo and an empty column look identical, forever.
///
/// **Derived, not typed out.** It is the key set of one real
/// `list_row_json` call, so a field added to the projection joins this list
/// the moment it exists, and a field removed leaves it. The alternative — a
/// hand-written array next to `task_to_json` — is exactly the parallel-copy
/// drift this codebase keeps paying for (D30's rule: derive it). The probe task
/// carries `status_raw`, because `status_unrecognized` is emitted only for an
/// unrecognized status (D28) and must still be a name a caller may ask for;
/// `stalled_since` and `started_by` are filled in for the same reason (D359).
pub static TASK_FIELDS: LazyLock<Vec<String>> = LazyLock::new(|| {
    match list_row_json(
        &RowFacts {
            t: &probe_task(),
            tags: &[],
            blocked: false,
            claim: None,
            depends_on: Some(&[]),
            tokens: Some(&Value::Null),
            stalled_since: Some(""),
            started_by: Some(""),
            now: Timestamp::UNIX_EPOCH,
        },
        None,
    ) {
        Value::Object(m) => m.keys().cloned().collect(),
        // Unreachable: `task_to_json` builds an object literal.
        _ => Vec::new(),
    }
});

/// The task [`TASK_FIELDS`] renders: only its keys are read.
fn probe_task() -> Task {
    Task {
        id: String::new(),
        short_id: 0,
        title: String::new(),
        status: Status::Pending,
        status_raw: Some(String::new()),
        priority: None,
        project: None,
        due: None,
        scheduled: None,
        wait: None,
        estimate: None,
        recurrence: None,
        remind: None,
        urgency: 0.0,
        active_since: None,
        tracked_seconds: 0,
        rev: 0,
        created: String::new(),
        modified: String::new(),
        completed: None,
        budget_tokens: None,
        delivered_annotation_id: None,
        tracked_adjustment_seconds: 0,
    }
}

/// Whether a parsed `fields` projection asks for the dependency edge list.
///
/// Named rather than inlined because two things read it: the snapshot loader
/// (which must fetch the edges) and the projection loop (which must emit them),
/// and the two disagreeing is a row that promises a field it does not carry.
pub(super) fn fields_want_depends_on(fields: Option<&Vec<String>>) -> bool {
    fields.is_some_and(|keys| keys.iter().any(|k| k == "depends_on"))
}

/// Whether a parsed `fields` projection asks for the `tokens` roll-up (#215).
///
/// Same shape and same reason as [`fields_want_depends_on`]: the snapshot
/// loader must fetch the measurements to compute it, and the projection loop
/// must emit them, with `SnapshotParts::tokens` as the one gate both consult
/// so they cannot disagree about whether the row promises the field.
pub(super) fn fields_want_tokens(fields: Option<&Vec<String>>) -> bool {
    fields.is_some_and(|keys| keys.iter().any(|k| k == "tokens"))
}

/// Parse the `fields` param into a projection list, REFUSING any name the
/// projection does not emit.
///
/// The loop used to keep a key only when `full.get(k)` hit, so a typo'd name
/// was dropped without a word: `fields:["short_id","titel"]` answered `ok` with
/// rows that simply lacked the column, and a script built on it renders blanks
/// forever with nothing to notice. Same family as D27's unknown filter token,
/// the invalid `!priority` and the unknown sort key in `list_sort.rs`: on a READ
/// path nothing is lost by refusing — the caller retypes — while a silent wrong
/// answer is unfalsifiable.
///
/// A non-string entry is refused for the same reason rather than skipped: it is
/// a caller asking for something that cannot be a field name.
pub(super) fn parse_fields(p: &Value) -> Result<Option<Vec<String>>, ApiError> {
    // D32: the array-ness and the string-ness of every entry are the typed
    // layer's job now; only the *name* check is specific to this param.
    if opt_array(p, "fields")?.is_none() {
        return Ok(None);
    }
    let keys = opt_str_array(p, "fields")?;
    for k in &keys {
        if !TASK_FIELDS.iter().any(|f| f == k) {
            return Err(ApiError::bad_request(format!(
                "unknown field \"{k}\" (valid fields: {})",
                TASK_FIELDS.join(", ")
            )));
        }
    }
    // #76.1: `fields: []` used to mean "restrict every row to the empty set",
    // i.e. `{}` per row — the one reading nobody wants and the schema does not
    // document. The schema's own words are "restrict to THESE fields"; naming
    // none is naming no restriction, the same as omitting the param entirely,
    // not a request for content-free rows.
    if keys.is_empty() {
        return Ok(None);
    }
    Ok(Some(keys))
}
