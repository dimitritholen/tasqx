//! The single dispatch table + the JSON envelope handler (DESIGN.md §2, §4).
//!
//! There is exactly one dispatch function. "Call a function" (CLI, in-process)
//! and "send a JSON command" (stdio `api`) run identical code: the CLI calls
//! `dispatch` directly, while `handle_envelope` wraps the same call with
//! version checking and the request/response envelope.

use serde_json::{json, Map, Value};

use crate::engine::Engine;
use crate::error::ApiError;

mod envelope;
mod params;
#[cfg(test)]
mod tests;

pub use envelope::{error_envelope, handle_envelope, peek_envelope_id};
use params::check_params;

/// The API major version this build speaks.
pub const API_VERSION: &str = "1";

/// The guard a write takes: the task revision its caller read (D160).
const REV: &str = "expected_rev";

/// The params keys each method accepts, and whether its params object is a
/// *document* rather than a *request*.
///
/// D33. The gate this feeds exists because a misspelled key was accepted and
/// ignored: `task.add {"prioritee":"H"}` answered `ok:true` and created a task
/// with no priority, and nothing anywhere recorded that one had been asked for.
/// That is D27's silent-widening failure moved from the filter grammar to the
/// params object, and on a write it is worse than a wrong answer — it is an
/// unfalsifiable one.
///
/// **This table is not hand-maintained in the sense that has cost this project
/// before.** It is data at runtime (the gate and `core.capabilities` both read
/// it) but it is *checked against the code that does the reading*: the drift
/// guard in `dispatch/tests.rs` extracts, from the engine's source, the
/// literal keys each handler pulls out of its params, and fails the build if
/// the two disagree. A param added tomorrow joins this table the day it is
/// written or the suite goes red (D30's rule: derive it).
///
/// **The `document` flag is the D12 compatibility carve-out.** An export from a
/// *newer* tasqx must stay readable by an older binary, so the gate stops at the
/// request surface: `store.import`'s params object is a data document, and a
/// top-level key this build has never heard of is a future field, not a typo.
/// That is D28's inversion again — refuse bad input at the door, never become
/// unable to read data that already exists. The tolerance is safe only because
/// `tasks` is required, so a misspelled `taskss` is still refused, by absence.
pub const PARAMS: &[(&str, &[&str], bool)] = &[
    ("project.create", &["name", "description"], false),
    (
        "project.list",
        // D325: the page every other list has.
        &["include_archived", "limit", "offset"],
        false,
    ),
    ("project.use", &["name"], false),
    ("project.archive", &["name"], false),
    ("project.unarchive", &["name"], false),
    (
        "task.add",
        &[
            "title",
            "project",
            "priority",
            "due",
            "scheduled",
            "wait",
            "estimate",
            "tags",
            "recurrence",
            "remind",
            // D213: acceptance criteria and prerequisites created with the task.
            "checks",
            "depends_on",
            // D139: a size gauge over fresh tokens, null for no threshold.
            "budget_tokens",
            // D238: `pending` (the default) or `triage`; the task this one was
            // found while working on (a `derived_from` link); and the tool that
            // proposed it, kept on the `add` event.
            "status",
            "discovered_from",
            "client",
            // D291: the task's first note, written in the same transaction.
            "annotation",
        ],
        false,
    ),
    (
        "task.list",
        // D236: `actor` is who is asking. With `@working` in the filter the
        // list chooses for that caller and leaves out other holders' live
        // claims; any other list is a view and shows them.
        &["filter", "sort", "limit", "offset", "fields", "actor"],
        false,
    ),
    (
        "task.get",
        &[
            "ref",
            "annotations_limit",
            "annotations_offset",
            // D148: a per-annotation body cap IN BYTES. `annotations_limit`
            // bounds rows and cannot bound one row, so a single enormous note
            // was past any byte budget at every page size the bisection could
            // reach. Absent means no cap, exactly as absent `annotations_limit`
            // means the whole history (D63): the bound belongs to the transport
            // that has a payload limit.
            "max_body_bytes",
            "explain",
        ],
        false,
    ),
    // D136. The task half is `task.get`'s own result, so it takes
    // `task.get`'s page and body cap (D148, D220): without a page, a long
    // history left the transport's budget no lever but the memory page, and
    // an oversized brief went out whole. Absent, both mean what they mean on
    // `task.get` — the whole history, every body whole.
    (
        "task.brief",
        &[
            "ref",
            "memory_limit",
            "annotations_limit",
            "annotations_offset",
            "max_body_bytes",
            // D248: the D246 rulings section, and the directory it is for.
            "rulings",
            "workdir",
        ],
        false,
    ),
    // D213. `resume` is the only part that reads beyond `task.list`.
    (
        "task.next",
        &["project", "filter", "resume", "actor"],
        false,
    ),
    // task.start/task.done also take the #12 correlation params: they are
    // stored in the start/done event payloads, the durable per-occurrence
    // record the async token-attribution engine reads later.
    (
        "task.start",
        &[
            "ref",
            "keep",
            "session_id",
            "transcript_path",
            "client",
            // D140: who is asking for the clock. Distinct from `session_id`,
            // which the attribution engine reads to match telemetry — this one
            // is only ever compared with itself.
            "actor",
            // D236: the claim holder, when it is not `actor` — the CLI's
            // `--holder`, which leaves the clock's actor anonymous.
            "holder",
            // #638: the lifecycle verbs take `task.modify`'s guard too.
            REV,
            // D291: claim first, in the start's own transaction, and for how long.
            "claim",
            "lease",
        ],
        false,
    ),
    // D236: `actor` and `force_claim` stop a task under another holder's claim.
    ("task.stop", &["ref", REV, "actor", "force_claim"], false),
    // D236: a lease on a task; the holder is D140's `actor`, `user` when absent.
    ("task.claim", &["ref", "lease", "actor", REV], false),
    // D236: `force_claim` releases a claim the caller does not hold.
    ("task.release", &["ref", "actor", "force_claim", REV], false),
    // D166: an auditable correction to tracked time, undoable by `undo`.
    ("task.adjust_tracked", &["ref", "delta", "reason"], false),
    // task.done additionally takes the #13 self-report params: any present
    // token count records one self-report measurement in the completing
    // transaction, echoed in the done event payload.
    (
        "task.done",
        &[
            "ref",
            "session_id",
            "transcript_path",
            "client",
            "tool",
            "model",
            // D138: which criteria this completion proved, and the one citation
            // covering them.
            "checks_passed",
            "evidence",
            // D150: complete the task even though its dependencies are still
            // open. Without it, a blocked completion is a `conflict`.
            "force",
            "input_tokens",
            "output_tokens",
            "cache_read_tokens",
            "cache_creation_tokens",
            // D167: one unsplit count, for a harness that reports only that.
            "total_tokens",
            REV,
            // D236: who is completing, against a live claim, and the flag
            // that overrides another holder's (`force` stays D150's).
            "actor",
            "force_claim",
            // D291: a delivery note written in the completing transaction.
            "annotation",
        ],
        false,
    ),
    // D236: `actor` and `force_claim` close a task under another holder's
    // claim.
    (
        "task.modify",
        &["ref", "set", REV, "actor", "force_claim"],
        false,
    ),
    ("task.cancel", &["ref", REV, "actor", "force_claim"], false),
    ("task.reopen", &["ref", REV], false),
    // D238: leave triage — accept, decline (with an optional `reason` note) or
    // mark a duplicate `of` another task.
    (
        "task.triage",
        &["ref", "action", "reason", "of", REV, "actor", "force_claim"],
        false,
    ),
    // D238: the inbox, in one read.
    ("task.triage_list", &["limit", "offset"], false),
    ("tag.add", &["ref", "tags"], false),
    ("tag.remove", &["ref", "tags"], false),
    ("annotation.add", &["ref", "body", REV], false),
    // D138: acceptance criteria. `ref` + a child id, the shape D113 settled
    // for annotations and for the same reason — naming it `check_id` says
    // which child row a `ref`-scoped call means.
    ("check.add", &["ref", "body"], false),
    // #624: `position` (1-based, the order `task.get` lists them) is the
    // alternative to `check_id`; exactly one of the two.
    (
        "check.set",
        &[
            "ref", "check_id", "position", "state", "evidence",
            // #639: the card panel's writes take `task.modify`'s guard.
            REV,
        ],
        false,
    ),
    ("check.remove", &["ref", "check_id", "position", REV], false),
    // D113: `id` alone would collide with every other method's `id`-shaped
    // reads this table already has (`memory.get`, `memory.remove`) — naming it
    // `annotation_id` says which child row a `ref`-scoped call means.
    ("annotation.remove", &["ref", "annotation_id", REV], false),
    // D211: `to` is the task ref the note goes to; `ref` is the task it is on.
    ("annotation.move", &["ref", "annotation_id", "to"], false),
    // D165: `expected_rev` is the TASK's rev — annotations carry none of
    // their own, and every write to a note already bumps the task's.
    (
        "annotation.update",
        &["ref", "annotation_id", "body", REV],
        false,
    ),
    (
        "token.add",
        &[
            "ref",
            "tool",
            "source",
            "model",
            "input_tokens",
            "output_tokens",
            "cache_read_tokens",
            "cache_creation_tokens",
            "total_tokens",
            "confidence",
            "idempotency_key",
        ],
        false,
    ),
    // The corrective half of `token.add` (#210): a measurement is deleted by
    // its own globally-unique id, so there is no `ref` to name.
    ("token.remove", &["measurement_id"], false),
    ("dependency.add", &["ref", "depends_on", REV], false),
    ("dependency.remove", &["ref", "depends_on", REV], false),
    // D160's explicit graph edges. `from`/`to` are NODE references, not task
    // refs — a link spans tasks, memory docs, annotations and projects — which
    // is why they are not spelled `ref`/`depends_on` like the pair above.
    (
        "link.add",
        &["from", "to", "relation", "metadata", REV],
        false,
    ),
    // By the link's own id, so there is no `ref` to name: the endpoints plus
    // the relation would identify it too, and naming three things where one
    // will do is three chances to name the wrong edge (`token.remove`'s shape).
    ("link.remove", &["id"], false),
    ("link.list", &["ref", "relation", "limit", "offset"], false),
    // D160's projection over everything above. `root` is a node reference like
    // a link's endpoints; the rest bound the walk (`depth`, `max_nodes`,
    // `max_edges`), narrow it (`node_types`, `relation_types`, `project`,
    // `status`, `tags`, the two dates) or widen it (`include_inferred`).
    (
        "graph.query",
        &[
            "root",
            "select",
            "depth",
            "node_types",
            "relation_types",
            "project",
            "status",
            "tags",
            "modified_after",
            "modified_before",
            "include_inferred",
            "max_nodes",
            "max_edges",
        ],
        false,
    ),
    (
        "memory.add",
        // #101: `standing` marks a doc that belongs in every session of its
        // scope until retracted, not one retrieval has to rediscover.
        &["title", "body", "source", "project", "standing"],
        false,
    ),
    (
        "memory.search",
        &[
            "query",
            "limit",
            // D292: the page start, answered back as `next_offset`.
            "offset",
            "scope",
            "raw",
            "project",
            "include_unscoped",
            // D240: only docs whose stored source starts with this.
            "source_prefix",
            // D196: words, meaning or both, and the meaning side's floor.
            "mode",
            "min_similarity",
            // D235: the caller's checkout, which `stale_refs` is checked in.
            "workdir",
        ],
        false,
    ),
    (
        "memory.get",
        &["id", "workdir", "max_body_bytes", "body_offset"],
        false,
    ),
    ("memory.remove", &["id"], false),
    // #657: `project` scopes the whole batch, the same additive shape
    // `memory.add`'s own `project` already has.
    ("memory.import", &["docs", "project"], false),
    // #789: the sweep takes no scope and no path — it re-reads what the store
    // already says it imported (D180). `dry_run` is the only knob.
    ("memory.refresh", &["dry_run"], false),
    // D332: the standing rulings, packed; `workdir` is the caller's directory.
    ("memory.rulings", &["workdir", "ref", "max_bytes"], false),
    (
        "memory.list",
        &[
            "limit",
            "offset",
            "project",
            "standing",
            "include_unscoped",
            "unscoped_only",
        ],
        false,
    ),
    (
        "memory.update",
        &["id", "title", "body", "source", "project", "standing", REV],
        false,
    ),
    // D241: quick-capture notes, outside tasks and memory alike.
    ("note.add", &["body", "project"], false),
    (
        "note.list",
        &[
            "status",
            "links",
            "query",
            "project",
            "limit",
            "offset",
            "max_body_bytes",
        ],
        false,
    ),
    ("note.get", &["id", "max_body_bytes"], false),
    (
        "note.update",
        &["id", "body", "project", "status", REV],
        false,
    ),
    ("note.remove", &["id", REV], false),
    ("note.promote", &["id", "to", "title", REV], false),
    // The D50 Decision 3 one-shot history repair. `dry_run` defaults to TRUE —
    // report the per-task delta, write nothing — and must be explicitly false
    // to apply; it is the one method in this table built to delete
    // measurement rows.
    ("tokens.recompute", &["dry_run"], false),
    (
        "report.summary",
        &["group_by", "filter", "metrics", "all", "since", "until"],
        false,
    ),
    // D137. No `all`: that param is `report.summary`'s D24 escape hatch for
    // whether CANCELLED work counts, and here a cancellation is a measured
    // outcome rather than noise to exclude — there is nothing for it to turn
    // on. A caller who wants only completions says so in the `filter`.
    (
        "report.outcomes",
        &["group_by", "filter", "metrics", "since", "until"],
        false,
    ),
    (
        "store.export",
        &["filter", "include_unscoped", "out_path"],
        false,
    ),
    (
        "store.import",
        &[
            "tasks",
            "projects",
            "default_project",
            "docs",
            "events",
            "links",
            "notes",
            "dry_run",
            "merge",
            "path",
        ],
        true,
    ),
    // D239: a PR event reported by a caller; tasqx never asks GitHub. `task`
    // overrides the task the branch's `task/<id>-<slug>` names.
    (
        "git.event",
        &["event", "branch", "pr", "sha", "task"],
        false,
    ),
    (
        "event.list",
        &["limit", "ref", "entity", "from", "order"],
        false,
    ),
    // `event.revert` takes NO params, and that is the decision rather than an
    // omission: it undoes the newest event in the log and nothing else, because
    // that is the only position from which the inverse is exact rather than
    // plausible (see engine/undo.rs). A `ref` here would look like a courtesy
    // and would silently reach past whatever happened elsewhere.
    // #638: `ref` + `expected_rev` make undo conditional on nothing having
    // happened since the caller's own write.
    ("event.revert", &["ref", REV], false),
    ("reminder.fire", &["ref", "at"], false),
    ("core.capabilities", &[], false),
    // #222: read-only visibility into the opt-in OTLP receiver's buffer — no
    // params, like `event.revert` and `core.capabilities` above.
    ("otlp.status", &[], false),
];

/// The single dispatch table. Routes a method name + params to a handler.
/// This is the load-bearing seam every surface shares.
pub fn dispatch(engine: &Engine, method: &str, params: &Value) -> Result<Value, ApiError> {
    check_params(method, params)?;
    match method {
        "project.create" => engine.project_create(params),
        "task.add" => engine.task_add(params),
        "task.list" => engine.task_list(params),
        "task.start" => engine.task_start(params),
        "task.stop" => engine.task_stop(params),
        "task.adjust_tracked" => engine.task_adjust_tracked(params),
        "task.done" => engine.task_done(params),
        "task.modify" => engine.task_modify(params),
        "task.get" => engine.task_get(params),
        "task.brief" => engine.task_brief(params),
        "task.next" => engine.task_next(params),
        "task.cancel" => engine.task_cancel(params),
        "task.claim" => engine.task_claim(params),
        "task.release" => engine.task_release(params),
        "task.reopen" => engine.task_reopen(params),
        "task.triage" => engine.task_triage(params),
        "task.triage_list" => engine.task_triage_list(params),
        "tag.add" => engine.tag_add(params),
        "tag.remove" => engine.tag_remove(params),
        "project.list" => engine.project_list(params),
        "project.use" => engine.project_use(params),
        "project.archive" => engine.project_archive(params),
        "project.unarchive" => engine.project_unarchive(params),
        "check.add" => engine.check_add(params),
        "check.set" => engine.check_set(params),
        "check.remove" => engine.check_remove(params),
        "annotation.add" => engine.annotation_add(params),
        "annotation.remove" => engine.annotation_remove(params),
        "annotation.update" => engine.annotation_update(params),
        "annotation.move" => engine.annotation_move(params),
        "token.add" => engine.token_add(params),
        "token.remove" => engine.token_remove(params),
        "tokens.recompute" => engine.token_recompute(params),
        "dependency.add" => engine.dependency_add(params),
        "dependency.remove" => engine.dependency_remove(params),
        "link.add" => engine.link_add(params),
        "link.remove" => engine.link_remove(params),
        "link.list" => engine.link_list(params),
        "graph.query" => engine.graph_query(params),
        "memory.add" => engine.memory_add(params),
        "memory.search" => engine.memory_search(params),
        "memory.get" => engine.memory_get(params),
        "memory.remove" => engine.memory_remove(params),
        "memory.import" => engine.memory_import(params),
        "memory.refresh" => engine.memory_refresh(params),
        "memory.rulings" => engine.memory_rulings(params),
        "memory.list" => engine.memory_list(params),
        "memory.update" => engine.memory_update(params),
        "note.add" => engine.note_add(params),
        "note.list" => engine.note_list(params),
        "note.get" => engine.note_get(params),
        "note.update" => engine.note_update(params),
        "note.remove" => engine.note_remove(params),
        "note.promote" => engine.note_promote(params),
        "report.summary" => engine.report_summary(params),
        "report.outcomes" => engine.report_outcomes(params),
        "store.export" => engine.store_export(params),
        "store.import" => engine.store_import(params),
        "git.event" => engine.git_event(params),
        "event.list" => engine.event_list(params),
        "event.revert" => engine.event_revert_with(params),
        "reminder.fire" => engine.reminder_fire(params),
        "core.capabilities" => engine.capabilities(),
        "otlp.status" => engine.otlp_status(),
        other => Err(ApiError::bad_request(format!(
            "unknown method: {other} — call core.capabilities for the method list"
        ))),
    }
}

/// The MVP method surface, for `core.capabilities` feature-detection.
///
/// Both halves render from [`PARAMS`]: the method list is the table's keys, and
/// `params` publishes the accepted set the gate enforces, so a client can check
/// a call before making it and the published answer cannot disagree with the
/// enforced one. The method list used to be a second hand-kept copy of the
/// dispatch match — the same drift shape one level up.
pub fn capabilities() -> Value {
    json!({
        "api": API_VERSION,
        "methods": PARAMS.iter().map(|(m, _, _)| *m).collect::<Vec<_>>(),
        "params": PARAMS.iter().map(|(m, keys, _)| (m.to_string(), json!(keys))).collect::<Map<_, _>>(),
        "features": ["dependencies", "filter.boolean", "reminders"],
    })
}
