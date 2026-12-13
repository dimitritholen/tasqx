//! The single dispatch table + the JSON envelope handler (DESIGN.md §2, §4).
//!
//! There is exactly one dispatch function. "Call a function" (CLI, in-process)
//! and "send a JSON command" (stdio `api`) run identical code: the CLI calls
//! `dispatch` directly, while `handle_envelope` wraps the same call with
//! version checking and the request/response envelope.

use serde_json::{json, Map, Value};

use crate::engine::{
    note_add_params, note_get_params, note_list_params, note_promote_params, note_remove_params,
    note_update_params, Engine,
};
use crate::error::{ApiError, ErrorBody};
use crate::types::ApiRequest;

/// The API major version this build speaks.
pub const API_VERSION: &str = "1";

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
/// it) but it is *checked against the code that does the reading*: the
/// dispatch-table drift guard below extracts, from `engine.rs` source, the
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
    ("project.list", &["include_archived"], false),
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
            "expected_rev",
        ],
        false,
    ),
    // D236: `actor` and `force_claim` stop a task under another holder's claim.
    (
        "task.stop",
        &["ref", "expected_rev", "actor", "force_claim"],
        false,
    ),
    // D236: a lease on a task; the holder is D140's `actor`, `user` when absent.
    (
        "task.claim",
        &["ref", "lease", "actor", "expected_rev"],
        false,
    ),
    // D236: `force_claim` releases a claim the caller does not hold.
    (
        "task.release",
        &["ref", "actor", "force_claim", "expected_rev"],
        false,
    ),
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
            "expected_rev",
            // D236: who is completing, against a live claim, and the flag
            // that overrides another holder's (`force` stays D150's).
            "actor",
            "force_claim",
        ],
        false,
    ),
    // D236: `actor` and `force_claim` close a task under another holder's
    // claim.
    (
        "task.modify",
        &["ref", "set", "expected_rev", "actor", "force_claim"],
        false,
    ),
    (
        "task.cancel",
        &["ref", "expected_rev", "actor", "force_claim"],
        false,
    ),
    ("task.reopen", &["ref", "expected_rev"], false),
    // D238: leave triage — accept, decline (with an optional `reason` note) or
    // mark a duplicate `of` another task.
    (
        "task.triage",
        &[
            "ref",
            "action",
            "reason",
            "of",
            "expected_rev",
            "actor",
            "force_claim",
        ],
        false,
    ),
    // D238: the inbox, in one read.
    ("task.triage_list", &["limit", "offset"], false),
    ("tag.add", &["ref", "tags"], false),
    ("tag.remove", &["ref", "tags"], false),
    ("annotation.add", &["ref", "body", "expected_rev"], false),
    // D138: acceptance criteria. `ref` + a child id, the shape D113 settled
    // for annotations and for the same reason — naming it `check_id` says
    // which child row a `ref`-scoped call means.
    ("check.add", &["ref", "body"], false),
    // #624: `position` (1-based, the order `task.get` lists them) is the
    // alternative to `check_id`; exactly one of the two.
    (
        "check.set",
        &[
            "ref",
            "check_id",
            "position",
            "state",
            "evidence",
            // #639: the card panel's writes take `task.modify`'s guard.
            "expected_rev",
        ],
        false,
    ),
    ("check.remove", &["ref", "check_id", "position"], false),
    // D113: `id` alone would collide with every other method's `id`-shaped
    // reads this table already has (`memory.get`, `memory.remove`) — naming it
    // `annotation_id` says which child row a `ref`-scoped call means.
    ("annotation.remove", &["ref", "annotation_id"], false),
    // D211: `to` is the task ref the note goes to; `ref` is the task it is on.
    ("annotation.move", &["ref", "annotation_id", "to"], false),
    // D165: `expected_rev` is the TASK's rev — annotations carry none of
    // their own, and every write to a note already bumps the task's.
    (
        "annotation.update",
        &["ref", "annotation_id", "body", "expected_rev"],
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
    (
        "dependency.add",
        &["ref", "depends_on", "expected_rev"],
        false,
    ),
    (
        "dependency.remove",
        &["ref", "depends_on", "expected_rev"],
        false,
    ),
    // D160's explicit graph edges. `from`/`to` are NODE references, not task
    // refs — a link spans tasks, memory docs, annotations and projects — which
    // is why they are not spelled `ref`/`depends_on` like the pair above.
    (
        "link.add",
        &["from", "to", "relation", "metadata", "expected_rev"],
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
    ("memory.get", &["id", "workdir"], false),
    ("memory.remove", &["id"], false),
    // #657: `project` scopes the whole batch, the same additive shape
    // `memory.add`'s own `project` already has.
    ("memory.import", &["docs", "project"], false),
    // #789: the sweep takes no scope and no path — it re-reads what the store
    // already says it imported (D180). `dry_run` is the only knob.
    ("memory.refresh", &["dry_run"], false),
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
        &[
            "id",
            "title",
            "body",
            "source",
            "project",
            "standing",
            "expected_rev",
        ],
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
        &["id", "body", "project", "status", "expected_rev"],
        false,
    ),
    ("note.remove", &["id"], false),
    (
        "note.promote",
        &["id", "to", "title", "expected_rev"],
        false,
    ),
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
    ("event.revert", &["ref", "expected_rev"], false),
    ("reminder.fire", &["ref", "at"], false),
    ("core.capabilities", &[], false),
    // #222: read-only visibility into the opt-in OTLP receiver's buffer — no
    // params, like `event.revert` and `core.capabilities` above.
    ("otlp.status", &[], false),
];

/// Refuse a params object carrying a key the method does not read.
///
/// Runs at `dispatch`, the one seam every surface shares, rather than in each
/// handler — the D31 move: a contract kept by *remembering to check* becomes a
/// contract a method cannot be reached without honouring.
fn check_params(method: &str, params: &Value) -> Result<(), ApiError> {
    // An unknown method is the match's error to raise, with its own wording.
    let Some((_, accepted, document)) = PARAMS.iter().find(|(m, _, _)| *m == method) else {
        return Ok(());
    };
    let obj = match params {
        // `null` and an omitted `params` are both "no params" (handle_envelope
        // already substitutes `{}` for the latter).
        Value::Null => return Ok(()),
        Value::Object(o) => o,
        other => {
            return Err(ApiError::bad_request(format!(
                "`params` must be an object, but {other} was given — send {{ … }} or omit it"
            )))
        }
    };
    if *document {
        return Ok(());
    }
    let unknown: Vec<&str> = obj
        .keys()
        .filter(|k| !accepted.contains(&k.as_str()))
        .map(String::as_str)
        .collect();
    if unknown.is_empty() {
        return Ok(());
    }
    // Naming the accepted set is the whole point: the caller mistyped a name,
    // so the fix is one glance away only if the right names are in the error.
    let accepted_list = if accepted.is_empty() {
        "no params".to_string()
    } else {
        accepted.join(", ")
    };
    let (label, names) = if unknown.len() == 1 {
        ("unknown params key", format!("`{}`", unknown[0]))
    } else {
        (
            "unknown params keys",
            unknown
                .iter()
                .map(|k| format!("`{k}`"))
                .collect::<Vec<_>>()
                .join(", "),
        )
    };
    Err(ApiError::bad_request(format!(
        "{label} {names} for {method} (accepted: {accepted_list}) — check the spelling or drop it; \
         it was silently ignored before, which meant the answer looked fine and was not"
    )))
}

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
        "memory.list" => engine.memory_list(params),
        "memory.update" => engine.memory_update(params),
        "note.add" => reply(engine.note_add(note_add_params(params)?)),
        "note.list" => reply(engine.note_list(note_list_params(params)?)),
        "note.get" => reply(engine.note_get(note_get_params(params)?)),
        "note.update" => reply(engine.note_update(note_update_params(params)?)),
        "note.remove" => reply(engine.note_remove(note_remove_params(params)?)),
        "note.promote" => reply(engine.note_promote(note_promote_params(params)?)),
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

/// A typed handler's answer as the JSON the wire carries.
fn reply<T: serde::Serialize>(result: Result<T, ApiError>) -> Result<Value, ApiError> {
    Ok(serde_json::to_value(result?)?)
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

/// Parse one request envelope, dispatch it, and build the response envelope.
/// This is the whole stdio one-shot transport: one request in, one response
/// out. Never returns Err — transport/validation failures become error
/// envelopes so the caller always has a well-formed response to emit.
pub fn handle_envelope(engine: &Engine, input: &str) -> Value {
    let Envelope { req, actor } = match serde_json::from_str(input) {
        Ok(r) => r,
        Err(e) => {
            return error_envelope(
                peek_envelope_id(input),
                &ApiError::bad_request(format!("malformed request envelope: {e}")),
            )
        }
    };

    let id = req.id.clone().unwrap_or(Value::Null);

    if req.tasqx != API_VERSION {
        return error_envelope(
            id,
            &ApiError::new(
                crate::error::ErrorCode::UnsupportedVersion,
                format!("unsupported api major version: {}", req.tasqx),
                Some(json!({ "supported": API_VERSION })),
            ),
        );
    }

    let actor = match actor {
        None | Some(Value::Null) => None,
        Some(Value::String(a)) if !a.is_empty() && a.len() <= 64 => Some(a),
        Some(_) => {
            return error_envelope(
                id,
                &ApiError::bad_request("`actor` must be a string of 1 to 64 bytes"),
            )
        }
    };
    let params = req.params.unwrap_or_else(|| json!({}));
    match crate::storage::as_actor(actor, || dispatch(engine, &req.method, &params)) {
        Ok(result) => success_envelope(id, result),
        Err(e) => error_envelope(id, &e),
    }
}

/// The wire envelope: [`ApiRequest`] plus the optional `actor` (#638, D232),
/// who is writing, recorded in the `actor` column of every event the call
/// appends; absent is `user`. Attribution, not authentication: it is whatever
/// the client says (DESIGN §7). Kept off `ApiRequest` so that public struct
/// gains no field (a semver break for anyone building one by literal).
#[derive(serde::Deserialize)]
struct Envelope {
    #[serde(flatten)]
    req: ApiRequest,
    #[serde(default)]
    actor: Option<Value>,
}

fn success_envelope(id: Value, result: Value) -> Value {
    let mut m = Map::new();
    m.insert("tasqx".into(), Value::String(API_VERSION.into()));
    if !id.is_null() {
        m.insert("id".into(), id);
    }
    m.insert("ok".into(), Value::Bool(true));
    m.insert("result".into(), result);
    Value::Object(m)
}

/// Read just the `id` out of a raw envelope string, without dispatching it.
///
/// Exists for the one failure path that happens before an `Engine` even
/// exists — the store itself is unreachable — where a multiplexed caller
/// (the daemon protocol, or any batching wrapper) most needs the `id` to
/// correlate the response with the in-flight request that died, and cannot
/// get one any other way because the whole engine construction that would
/// normally answer it never ran. Unparseable input answers `Value::Null`,
/// the same "no correlation available" fact `handle_envelope` already
/// answers for a malformed envelope.
pub fn peek_envelope_id(input: &str) -> Value {
    // Read `id` off the raw JSON, not through `ApiRequest`: an envelope that
    // fails validation (no `method`) still carries the id a multiplexed caller
    // needs to correlate its refusal.
    serde_json::from_str::<Value>(input)
        .ok()
        .and_then(|v| v.get("id").cloned())
        .unwrap_or(Value::Null)
}

/// Build an error response envelope. `pub` so a caller failing before
/// `handle_envelope` runs at all — store-open, which happens before the
/// engine exists to hand to `handle_envelope` — still answers in the one
/// envelope shape every surface shares, `id` included.
pub fn error_envelope(id: Value, err: &ApiError) -> Value {
    let mut m = Map::new();
    m.insert("tasqx".into(), Value::String(API_VERSION.into()));
    if !id.is_null() {
        m.insert("id".into(), id);
    }
    m.insert("ok".into(), Value::Bool(false));
    m.insert(
        "error".into(),
        serde_json::to_value(ErrorBody::from(err)).unwrap_or(Value::Null),
    );
    Value::Object(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    /// Every `fn` in the engine → the literal params keys it reads out of a
    /// value named `p`, expanded TRANSITIVELY through the helpers that take `p`
    /// whole (`resolve_ref(p)`, `resolve_ref_on(&tx, p)`, `parse_sort(p)`,
    /// `parse_fields(p)`).
    ///
    /// "The engine" is `engine.rs` AND its `engine/*` submodules, all of them
    /// `include_str!`ed below: since the split, most of the handlers this guard
    /// checks do not live in `engine.rs` at all (`store_import` is in
    /// `engine/transfer.rs`).
    ///
    /// Transitively and not one level, because the read is routinely two hops
    /// down: a handler calls `resolve_ref(p)`, which calls
    /// `resolve_ref_on(&self.conn, p)`, which is where `ref` is finally read.
    /// A key read at the bottom of that chain is still a key `PARAMS` has to
    /// declare, and the assertion below spells out the cost of missing one —
    /// the engine reads it and the gate silently REFUSES it.
    ///
    /// A new `engine/*.rs` has to join that list, or every handler in it drops
    /// out of this guard without a word.
    ///
    /// Reading the source is the point (D30: derive it, don't keep a list in
    /// sync). The import loop is invisible to this on purpose — it reads its
    /// keys off `tv`, the task document, not off `p`.
    fn keys_read_per_fn() -> BTreeMap<String, BTreeSet<String>> {
        let src = crate::engine::engine_sources!()
            .into_iter()
            .map(|(_, text)| text)
            .collect::<Vec<_>>()
            .join("\n");
        // Strip comments and collapse whitespace: a chain split across lines
        // must read as one, and the prose quotes param names constantly.
        let flat: String = src
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n")
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();

        // Split at every `fn NAME(`; each slice is that fn's body (plus the
        // next signature, which contributes no `p` reads of its own).
        let mut bounds: Vec<(String, usize)> = Vec::new();
        for (i, _) in flat.match_indices("fn ").chain(flat.match_indices("fn")) {
            let rest = &flat[i + 2..];
            let name: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if !name.is_empty() && rest[name.len()..].starts_with('(') {
                bounds.push((name, i));
            }
        }
        bounds.sort_by_key(|(_, i)| *i);
        bounds.dedup_by_key(|(_, i)| *i);

        let direct = |body: &str| -> BTreeSet<String> {
            let mut out = BTreeSet::new();
            for pat in ["(p,\"", "p.get(\""] {
                for (i, _) in body.match_indices(pat) {
                    let rest = &body[i + pat.len()..];
                    if let Some(end) = rest.find('"') {
                        out.insert(rest[..end].to_string());
                    }
                }
            }
            out
        };

        let mut bodies: BTreeMap<String, String> = BTreeMap::new();
        for (n, (name, start)) in bounds.iter().enumerate() {
            let end = bounds.get(n + 1).map(|(_, i)| *i).unwrap_or(flat.len());
            bodies.insert(name.clone(), flat[*start..end].to_string());
        }

        let passes_p = |body: &str, helper: &str| {
            let needle = format!("{helper}(");
            body.match_indices(&needle).any(|(i, _)| {
                let args = &body[i + needle.len()..];
                args.find(')')
                    .map(|end| args[..end].split(',').any(|arg| arg == "p"))
                    .unwrap_or(false)
            })
        };

        let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for name in bodies.keys() {
            let mut keys = BTreeSet::new();
            let mut pending = vec![name.as_str()];
            let mut seen = BTreeSet::new();
            // Whole-`p` helper calls carry their keys into the caller. Follow
            // the chain transitively because connection-aware helpers pass
            // both a connection and `p` (for example `resolve_ref_on(&tx, p)`).
            while let Some(current) = pending.pop() {
                if !seen.insert(current) {
                    continue;
                }
                let body = &bodies[current];
                keys.extend(direct(body));
                for helper in bodies.keys() {
                    if helper != current && passes_p(body, helper) {
                        pending.push(helper);
                    }
                }
            }
            out.insert(name.clone(), keys);
        }
        out
    }

    /// The method → handler-fn map, read off the `dispatch` match itself so no
    /// step of this guard is hand-written. The fn is the one handed `params`:
    /// a typed method's `*_params` decoder (D266), or the handler itself while
    /// it still takes `&Value`; `engine.X()` with no params names `X`.
    fn method_to_handler() -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for line in include_str!("dispatch.rs").lines() {
            let t = line.trim();
            let Some((lhs, rhs)) = t.split_once("=>") else {
                continue;
            };
            let Some(method) = lhs
                .trim()
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix("\""))
            else {
                continue;
            };
            let name: String = if let Some(i) = rhs.find("(params)") {
                let before: String = rhs[..i]
                    .chars()
                    .rev()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                before.chars().rev().collect()
            } else if let Some(i) = rhs.find("engine.") {
                rhs[i + "engine.".len()..]
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect()
            } else {
                continue;
            };
            out.insert(method.to_string(), name);
        }
        out
    }

    /// D33's drift guard, and the reason the accepted-key table is safe to
    /// exist at all: it is compared against the code that does the reading, so
    /// a param added tomorrow either joins the table or turns the suite red.
    /// The failure this project keeps paying for is a second copy nothing
    /// compares — that is what this removes.
    #[test]
    fn the_accepted_key_table_matches_the_keys_the_engine_actually_reads() {
        let per_fn = keys_read_per_fn();
        let handlers = method_to_handler();
        assert_eq!(
            handlers.len(),
            PARAMS.len(),
            "every dispatch arm must have a PARAMS row"
        );

        for (method, accepted, _) in PARAMS {
            let handler = handlers
                .get(*method)
                .unwrap_or_else(|| panic!("`{method}` is in PARAMS but not in the dispatch match"));
            let read = per_fn.get(handler).unwrap_or_else(|| {
                panic!(
                    "dispatch names `engine.{handler}`, which no scanned engine module \
                     defines — either the method is gone, or it lives in an `engine/*.rs` \
                     that is missing from the source list this scan reads"
                )
            });
            let declared: BTreeSet<String> = accepted.iter().map(|s| s.to_string()).collect();
            assert_eq!(
                &declared, read,
                "`{method}` (engine::{handler}): PARAMS declares {declared:?} but the code reads \
                 {read:?} — a key the engine reads and the table omits is silently REFUSED, and a \
                 key the table declares and nobody reads is silently IGNORED"
            );
        }
    }

    /// #229 item 1: every other unknown-token error in this CLI (status,
    /// sort key, filter field) lists the valid values inline so an agent can
    /// self-correct in one turn. `dispatch`'s own "unknown method" error was
    /// the one place that just said no — this pins that it now points at
    /// `core.capabilities`, the method table's own advertisement, the same
    /// way the others point at their accepted-value lists.
    #[test]
    fn an_unknown_method_points_at_core_capabilities() {
        let engine = crate::engine::Engine::open_in_memory().unwrap();
        let e = dispatch(&engine, "task.ghost", &json!({})).unwrap_err();
        assert!(
            e.message.contains("task.ghost"),
            "must still name the method that was not found: {}",
            e.message
        );
        assert!(
            e.message.contains("core.capabilities"),
            "must point at core.capabilities for the method list, the way \
             every other unknown-token error in this CLI names its valid \
             values inline: {}",
            e.message
        );
    }

    /// D33's gate, row by row: every request method refuses a key it does not
    /// read, by name, through `dispatch` itself.
    ///
    /// The failure this guards was found by probing: flipping the `document`
    /// flag to `true` on 25 of the 42 rows — the one-token regression that
    /// switches the unknown-key scan off for a method — survived the whole
    /// workspace suite, because coverage was a ten-row table and a handful of
    /// one-offs. `check_params` runs before the handler, so an empty store and
    /// no other params are enough to reach it for every method.
    #[test]
    fn every_request_method_refuses_an_unknown_params_key() {
        let documents: Vec<&str> = PARAMS.iter().filter(|r| r.2).map(|r| r.0).collect();
        assert_eq!(
            documents,
            ["store.import"],
            "the D12 carve-out is for the one params object that is a data document"
        );
        let engine = crate::engine::Engine::open_in_memory().unwrap();
        for (method, _, _) in PARAMS.iter().filter(|r| r.0 != "store.import") {
            let e = dispatch(&engine, method, &json!({ "zz_bogus": 1 }))
                .expect_err(&format!("{method} accepted an unknown params key"));
            assert_eq!(e.code, crate::error::ErrorCode::BadRequest, "{method}");
            assert!(
                e.message.contains("unknown params key `zz_bogus`"),
                "{method} refused the unknown key over something else: {}",
                e.message
            );
        }
    }

    /// The gate must not have quietly turned an optional param into a required
    /// one, and `params: null` (a client with nothing to say) must still work.
    #[test]
    fn an_empty_or_absent_params_object_passes_the_gate() {
        for (method, _, _) in PARAMS {
            check_params(method, &json!({})).unwrap_or_else(|e| panic!("{method}: {}", e.message));
            check_params(method, &Value::Null)
                .unwrap_or_else(|e| panic!("{method}: {}", e.message));
        }
        // A non-object params is a caller sending something the engine cannot
        // read a single field from — the whole request ignored, not one key.
        let e = check_params("task.list", &json!([1, 2])).unwrap_err();
        assert!(e.message.contains("must be an object"), "{}", e.message);
    }
}
