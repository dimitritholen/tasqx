//! The keys an imported object may carry, and the refusals that name a field (D34).

use super::*;

/// Attach the offending record (`kind` is `task`, `project`, `doc` or `link`,
/// `id` the identifier a human recognises for it) and column to a validator's
/// own error.
///
/// `store.import` is the one caller that processes many tasks per request, so
/// `could not parse date: "whenever"` alone does not say which of them to edit.
/// This adds only that context — the rule itself stays in the validator, since a
/// second copy of the grammar here is exactly how import drifted out of step in
/// the first place.
pub(super) fn import_field<T>(
    kind: &str,
    id: &str,
    field: &str,
    r: Result<T, ApiError>,
) -> Result<T, ApiError> {
    r.map_err(|e| {
        ApiError::bad_request(format!("store.import: {kind} {id}, {field}: {}", e.message))
    })
}

/// Every key a `store.export` task object can carry. D34.
///
/// Two of these are read by nobody and belong here anyway: `urgency` is
/// derived (recomputed on import from priority/due/created, so honouring a
/// supplied one would let a payload contradict the ranking rule), and
/// `status_unrecognized` is a D28 read-side annotation, not stored state.
/// "Accepted and deliberately ignored" is a different fact from "unknown", and
/// only this table can tell them apart — which is why the gate is a list of
/// what an EXPORT emits rather than a list of what the importer reads.
pub const IMPORT_TASK_KEYS: &[&str] = &[
    "id",
    "short_id",
    "title",
    "status",
    "priority",
    "project",
    "tags",
    "due",
    "scheduled",
    "wait",
    "estimate",
    "recurrence",
    "remind",
    "depends_on",
    "annotations",
    "tokens",
    "urgency",
    "created",
    "modified",
    "completed",
    "_rev",
    "status_unrecognized",
    // Absent on a legacy export and on any task that was never timed, so the
    // import reads it as `Option` and an absent value PRESERVES the stored
    // total rather than zeroing it (see the upsert's COALESCE).
    "tracked_seconds",
    // D166: the net correction inside `tracked_seconds`. Absent on a legacy
    // export and on any task never adjusted; absent preserves the stored net.
    "tracked_adjustment_seconds",
    // D139's size gauge. Absent on a legacy export, which is NULL — no
    // threshold, the same thing the store said before the column existed.
    "budget_tokens",
    // Present only while a task is `active`. Both timing columns are read
    // through the same gate as every other field: a payload that names one is
    // held to it, and one that does not keeps what the store already has.
    "active_since",
    // D138's acceptance criteria, carried whole like `annotations`.
    "checks",
    // D165's pinned delivery note. Absent on a legacy export and on any task
    // no completion pinned one on.
    "delivered_annotation_id",
    // D170: the predecessor's uuid, present only on a recurrence spawn.
    "spawned_from",
    // D236: a claim's holder and expiry, present only on a claimed task.
    "claimed_by",
    "claim_expires",
    // D239: the branch, PR and merge commit, present only on a task that has
    // any.
    "git_refs",
];

/// Every key an exported annotation object can carry. D34.
pub const IMPORT_ANNOTATION_KEYS: &[&str] = &["id", "body", "created"];

/// Every key an exported check object can carry (D138). D34, like the
/// annotation list above.
pub(crate) const IMPORT_CHECK_KEYS: &[&str] = &[
    "id", "body", "state", "evidence", "position", "created", "modified",
];

/// Every key an exported token measurement object can carry. D34.
///
/// Deliberately NOT `extra`: the column is reserved for later parser phases,
/// nothing writes it yet, so no export can emit it — and the day something
/// does, this gate makes forgetting the import half a loud failure instead of
/// a silently dropped field.
pub const IMPORT_TOKEN_KEYS: &[&str] = &[
    "id",
    "tool",
    "source",
    "model",
    "input_tokens",
    "output_tokens",
    "cache_read_tokens",
    "cache_creation_tokens",
    "confidence",
    "created",
    // D167: absent in every export written before the unsplit kind existed,
    // which imports as 0 — what those rows mean.
    "total_tokens",
];

/// Every key an exported memory doc object can carry. D41, held to D34's gate.
// #134/#135: `project` and `_rev` are additive (a pre-D134 export has
// neither), so a legacy document still imports; both read through
// `opt_str_nonempty`/`opt_i64` exactly as the rest of this list does.
// #101: `standing` joins them on the same terms — absent in a legacy export,
// which imports as an ordinary (non-standing) doc.
// #788/D180: so do the three origin columns, so a backup restores a doc
// knowing which file it came from.
pub(crate) const IMPORT_DOC_KEYS: &[&str] = &[
    "id",
    "source",
    "title",
    "body",
    "created",
    "modified",
    "project",
    "_rev",
    "standing",
    "origin_path",
    "origin_mtime",
    "origin_size",
];

/// Every key an exported link object can carry (D181). Deliberately the row
/// `link.list` pages, so the document spells a link the way every reader here
/// already does; `created_by` is absent from both for the reason `LINK_COLS`
/// names. `id` and `created_at` are optional so a hand-written link still
/// imports — the two ends and the relation are the edge's identity.
pub(crate) const IMPORT_LINK_KEYS: &[&str] =
    &["id", "from", "to", "relation", "metadata", "created_at"];

/// Every key an exported event object can carry (#176). `id`, `payload`,
/// `ts` and `actor` are optional so a hand-written or trimmed event still
/// imports — only `entity`, `entity_id` and `op` are the row's identity.
pub(crate) const IMPORT_EVENT_KEYS: &[&str] =
    &["id", "entity", "entity_id", "op", "payload", "ts", "actor"];

/// Every key an exported project object can carry. D34's gate, D37's record.
///
/// Deliberately NOT `default`: `project.list` marks the default row with one,
/// but the document states its default once, at the top level, where a second
/// spelling cannot disagree with the first.
pub(crate) const IMPORT_PROJECT_KEYS: &[&str] =
    &["id", "name", "description", "archived", "created"];

/// The shape half, split from the key half because a task's key error must name
/// the task — and the id can only be read once the value is known to be an
/// object, so the two checks cannot happen at the same moment.
pub(super) fn import_shape<'a>(
    ctx: &str,
    label: &str,
    v: &'a Value,
) -> Result<&'a Value, ApiError> {
    if v.is_object() {
        return Ok(v);
    }
    Err(ApiError::bad_request(format!(
        "store.import: {ctx}{label} must be an object, but {} was given ({v})",
        crate::params::type_of(v)
    )))
}

/// Require an object and refuse any key outside `accepted`. D34.
///
/// This is D33's gate one level down, and it stops here rather than at the top
/// level on purpose: the params object is an ENVELOPE, where an unknown key is
/// a future field a newer export added around the data, but a task object IS
/// the data. There is no required sibling to catch a typo the way `tasks`
/// catches `taskss`, so `{"tag":"red"}` had nothing to fail against and
/// imported as `ok:true` with the tags gone. Silently dropping a field on a
/// WRITE tells the caller their data arrived when it did not (D12, D16).
pub(super) fn import_keys(
    ctx: &str,
    label: &str,
    v: &Value,
    accepted: &[&str],
) -> Result<(), ApiError> {
    let obj = import_shape(ctx, label, v)?
        .as_object()
        .expect("import_shape proved it");
    let unknown: Vec<&str> = obj
        .keys()
        .filter(|k| !accepted.contains(&k.as_str()))
        .map(String::as_str)
        .collect();
    if unknown.is_empty() {
        return Ok(());
    }
    // Naming the accepted set is the whole point: the caller mistyped a field,
    // and the fix is one glance away only if the right names are in the error.
    Err(ApiError::bad_request(format!(
        "store.import: {ctx}unknown {label} field{} {} (accepted: {}) — check the spelling or \
         drop it; it was silently ignored before, so the import reported success and the value \
         never arrived",
        if unknown.len() == 1 { "" } else { "s" },
        unknown
            .iter()
            .map(|k| format!("`{k}`"))
            .collect::<Vec<_>>()
            .join(", "),
        accepted.join(", ")
    )))
}
