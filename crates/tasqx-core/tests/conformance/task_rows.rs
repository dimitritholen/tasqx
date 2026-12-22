//! The groups of keys a task, its notes, measurements, checks and git references
//! are made of. The shapes in the other modules are composed of them.

use crate::vocabulary::{nul, nul_of, opt, opt_of, req, req_of, Field, Shape, Ty};

/// The canonical task object — `engine::task_to_json`, the shape §3 describes
/// and every task-shaped surface starts from.
pub(super) const TASK_CORE: &[Field] = &[
    req("id", Ty::Str),
    req("short_id", Ty::Int),
    req("title", Ty::Str),
    req("status", Ty::Str),
    nul("priority", Ty::Str),
    nul("project", Ty::Str),
    nul("due", Ty::Str),
    nul("scheduled", Ty::Str),
    nul("wait", Ty::Str),
    nul("estimate", Ty::Str),
    nul("recurrence", Ty::Str),
    nul("remind", Ty::Str),
    req("urgency", Ty::Num),
    req("tags", Ty::Array),
    req("created", Ty::Str),
    req("modified", Ty::Str),
    nul("completed", Ty::Str),
    // D139: the size gauge, null when no threshold was set. Joins the shape
    // rather than being tolerated, because a shape that tolerates unknown keys
    // cannot tell an addition from a rename.
    nul("budget_tokens", Ty::Int),
    req("_rev", Ty::Int),
];

/// Emitted only for a row whose `status` no writer of this engine could have
/// produced (`flag_unrecognized_status`). Optional by design: an always-present
/// flag would make every new export a `bad_request` in an older tasqx.
pub(super) const TASK_STATUS_FLAG: &[Field] = &[opt("status_unrecognized", Ty::Bool)];

/// D359: on a list row of an active task without recent progress, and nowhere
/// else, so every other row keeps its bytes.
pub(super) const TASK_STALLED: &[Field] =
    &[opt("stalled_since", Ty::Str), opt("started_by", Ty::Str)];

/// The live-read spelling of tracked time: an ISO duration, plus the open
/// interval's anchor — always present, `null` when there is no open interval.
///
/// D166: `tracked` includes the running interval, and `tracked_adjustment` is
/// the net of the `task.adjust_tracked` corrections inside it (`PT0S` when
/// none).
pub(super) const TASK_LIVE_TIME: &[Field] = &[
    req("tracked", Ty::Str),
    req("tracked_adjustment", Ty::Str),
    nul("active_since", Ty::Str),
];

/// The restore spelling (D42): raw seconds, and both keys omitted when they
/// would be zero/absent — `IMPORT_TASK_KEYS` is a closed gate, so an
/// always-present key would make every new export unreadable to an older tasqx.
pub(super) const TASK_EXPORT_TIME: &[Field] = &[
    opt("tracked_seconds", Ty::Int),
    // D166: the net correction inside `tracked_seconds`, on the same rule.
    opt("tracked_adjustment_seconds", Ty::Int),
    opt("active_since", Ty::Str),
];
const ANNOTATION_ROW: &[Field] = &[
    req("id", Ty::Str),
    req("body", Ty::Str),
    req("created", Ty::Str),
];
pub(super) const ANNOTATION: Shape = &[ANNOTATION_ROW];

/// D148's pair, on the READS that take `max_body_bytes` and nowhere else.
///
/// Both optional, and present only on a row that response cut. Conditional
/// rather than always-present for the same reason `urgency_breakdown` is: a key
/// on every row of every response is exactly the cost the byte budget exists to
/// control, and a `body_truncated: false` beside every body would turn "was
/// this cut?" from a presence question into a value comparison on a field no v1
/// client reads. `body` itself stays required and a string.
///
/// Its own group beside [`ANNOTATION_ROW`] rather than inside it, for
/// [`TASK_EXPORT_TOKENS`]' reason one shape over: `annotation.add` echoes what
/// it just STORED and `store.export` writes the store, so neither can ever cut
/// a body, and declaring keys there that nothing can produce is the
/// documentation-instead-of-a-contract shape this suite refuses.
pub(super) const ANNOTATION_CAP: &[Field] =
    &[opt("body_bytes", Ty::Int), opt("body_truncated", Ty::Bool)];
const CAPPED_ANNOTATION: Shape = &[ANNOTATION_ROW, ANNOTATION_CAP];

/// What `annotation.remove` left behind: the id and the instant, never the
/// text (D113/D148). Both required — a tombstone that cannot say WHEN is not
/// an audit trail.
const TOMBSTONE_ROW: &[Field] = &[req("id", Ty::Str), req("removed", Ty::Str)];
const TOMBSTONE: Shape = &[TOMBSTONE_ROW];

/// One `token_usage` measurement — `engine::tokens::measurement_from_row`.
const MEASUREMENT_ROW: &[Field] = &[
    req("id", Ty::Str),
    req("tool", Ty::Str),
    req("source", Ty::Str),
    nul("model", Ty::Str),
    req("input_tokens", Ty::Int),
    req("output_tokens", Ty::Int),
    req("cache_read_tokens", Ty::Int),
    req("cache_creation_tokens", Ty::Int),
    req("confidence", Ty::Str),
    req("created", Ty::Str),
    // D167: additive — the unsplit count, 0 on every split measurement.
    req("total_tokens", Ty::Int),
];
pub(super) const MEASUREMENT: Shape = &[MEASUREMENT_ROW];

/// `depends_on` is an array of short_ids (integers), so there is no row shape to
/// descend into — `Ty::Array` is the whole contract for it.
pub(super) const TASK_RELATIONS: &[Field] = &[
    req("depends_on", Ty::Array),
    req_of("annotations", Ty::Array, ANNOTATION),
];

/// The same pair on `task.get`, whose annotation rows can carry D148's cut
/// markers. Split from [`TASK_RELATIONS`] rather than widening it, because
/// `store.export`'s rows never can and a shape that declares a key no call can
/// emit freezes nothing.
pub(super) const TASK_GET_RELATIONS: &[Field] = &[
    req("depends_on", Ty::Array),
    req_of("annotations", Ty::Array, CAPPED_ANNOTATION),
];

/// D165: the two notes the card quotes, read apart from the annotation page,
/// and the pin completion wrote. All three nullable: an open task has no
/// delivery note and a task nobody wrote on has no first one.
pub(super) const TASK_CARD_NOTES: &[Field] = &[
    nul("delivered_annotation_id", Ty::Str),
    nul_of("first_annotation", Ty::Object, CAPPED_ANNOTATION),
    nul_of("delivered_annotation", Ty::Object, CAPPED_ANNOTATION),
];

/// D165: present only on an exported task a completion pinned a note on, so
/// an older tasqx's closed import gate keeps reading every other export.
pub(super) const TASK_EXPORT_PIN: &[Field] = &[opt("delivered_annotation_id", Ty::Str)];

/// The reverse edge (tasqx audit #159): short_ids of the tasks THIS task
/// blocks. `task.get`-only — `store.export`'s row shape is `TASK_RELATIONS`
/// and does not carry it, so this is its own group rather than folded into
/// that one.
pub(super) const TASK_BLOCKS: &[Field] = &[req("blocks", Ty::Array)];

/// D170: the predecessor a recurrence spawned this task from, by short_id like
/// `depends_on`; null on every other task. `task.get`-only — the export row
/// carries the uuid instead, and only on a spawn ([`TASK_EXPORT_SPAWNED_FROM`]).
pub(super) const TASK_SPAWNED_FROM: &[Field] = &[nul("spawned_from", Ty::Int)];

/// D170 on the export row: the predecessor's uuid, omitted on any task nothing
/// spawned — `IMPORT_TASK_KEYS` is a closed gate, so an always-present key would
/// make every new export unreadable to an older tasqx.
pub(super) const TASK_EXPORT_SPAWNED_FROM: &[Field] = &[opt("spawned_from", Ty::Str)];

/// D236: the live claim, holder and expiry, both null on an unclaimed task and
/// on an expired lease. `task.get`/`task.brief` only.
pub(super) const TASK_CLAIM: &[Field] =
    &[nul("claimed_by", Ty::Str), nul("claim_expires", Ty::Str)];

/// D236 on the export row: the stored claim, present only on a claimed task —
/// the closed import gate again.
pub(super) const TASK_EXPORT_CLAIM: &[Field] =
    &[opt("claimed_by", Ty::Str), opt("claim_expires", Ty::Str)];

/// What `task.get` says about the history it did NOT return.
///
/// `annotations_total` is required, not optional, and present whether the page
/// was elided or not: a count only a truncated caller sees is a count nobody can
/// compare `annotations.len()` against, so "did I get all of it?" would stay
/// unanswerable for exactly the client that needs to ask.
///
/// `annotations_next_offset` is nullable rather than absent for the same reason
/// every other nullable key here is: a key that appears and disappears makes a
/// client branch on presence, and this one flips on every read of the last page.
///
/// `annotations_removed` (D148) is the third: REQUIRED and an array on every
/// `task.get`, empty included. It is deliberately not folded into
/// `annotations` — that array and its total exclude scrubbed rows by design, so
/// a tombstone among them would change what every client's page arithmetic
/// counts. Required rather than optional for this group's own reason: a key
/// that appears only on a task something was removed from makes a client branch
/// on presence to ask an ordinary question.
pub(super) const TASK_ANNOTATION_PAGE: &[Field] = &[
    req("annotations_total", Ty::Int),
    req("annotations_offset", Ty::Int),
    nul("annotations_next_offset", Ty::Int),
    req_of("annotations_removed", Ty::Array, TOMBSTONE),
];
pub(super) const TASK_BLOCKED: &[Field] = &[req("blocked", Ty::Bool)];

/// D236: a list row names the live claim's holder, null when there is none.
pub(super) const TASK_LIST_CLAIM: &[Field] =
    &[nul("claimed_by", Ty::Str), nul("claim_expires", Ty::Str)];

/// #150: the terms `urgency` sums (D1) — absent unless `explain: true` is
/// asked for, so the default `task.get` shape every existing caller reads is
/// unchanged. `total` duplicates the top-level `urgency` deliberately: a
/// breakdown that does not carry its own sum makes a client recompute the
/// rounding rule to check its work.
const URGENCY_BREAKDOWN_ROW: &[Field] = &[
    req("priority", Ty::Num),
    req("due_proximity", Ty::Num),
    req("age", Ty::Num),
    req("total", Ty::Num),
];
const URGENCY_BREAKDOWN: Shape = &[URGENCY_BREAKDOWN_ROW];
pub(super) const TASK_URGENCY_BREAKDOWN: &[Field] =
    &[opt_of("urgency_breakdown", Ty::Object, URGENCY_BREAKDOWN)];
pub(super) const TASK_TOKENS: &[Field] = &[req_of("tokens", Ty::Array, MEASUREMENT)];

/// The same measurements on the export row — but OPTIONAL, because
/// `export_task` omits the key entirely for a task with no measurement rather
/// than emitting `[]` (an always-present key would change the §3 export shape
/// for every store that never recorded a token, and `IMPORT_TASK_KEYS` is a
/// closed gate). Split from [`TASK_TOKENS`] rather than reusing it: the two
/// differ in exactly the way a client breaks on, and `task.get`'s key is not
/// allowed to go missing.
pub(super) const TASK_EXPORT_TOKENS: &[Field] = &[opt_of("tokens", Ty::Array, MEASUREMENT)];

/// One acceptance criterion (D138). `evidence` is nullable: a criterion can be
/// met by something nobody can quote, and inventing a citation is worse than an
/// unproven pass.
pub(super) const TASK_CHECK: &[Field] = &[
    req("id", Ty::Str),
    req("body", Ty::Str),
    req("state", Ty::Str),
    nul("evidence", Ty::Str),
    req("position", Ty::Int),
    req("created", Ty::Str),
    req("modified", Ty::Str),
];
pub(super) const TASK_CHECKS: &[Field] = &[req_of("checks", Ty::Array, &[TASK_CHECK])];

/// D239: one branch, PR or merge commit recorded by `git.event`. A PR's `ref`
/// is its URL.
const GIT_REF: &[Field] = &[
    req("id", Ty::Str),
    req("kind", Ty::Str),
    req("ref", Ty::Str),
    req("state", Ty::Str),
    req("created", Ty::Str),
    req("modified", Ty::Str),
    nul("noted", Ty::Str),
];
pub(super) const TASK_GIT_REFS: &[Field] = &[req_of("git_refs", Ty::Array, &[GIT_REF])];

/// Conditional on an export, like `tokens`: absent on a task with none.
pub(super) const TASK_EXPORT_GIT_REFS: &[Field] = &[opt_of("git_refs", Ty::Array, &[GIT_REF])];
