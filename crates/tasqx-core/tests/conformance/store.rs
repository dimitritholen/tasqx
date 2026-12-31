//! The store as a whole, its export, import, events, reminders, telemetry buffer
//! and capabilities: the frozen answers.

use crate::case::{case, plain_task, pr_on, rich_task, self_report, Case};
use crate::memory::DOC_EXPORT_ROW;
use crate::notes::NOTE_EXPORT_ROW;
use crate::relations::LINK_ROW;
use crate::task_rows::{
    TASK_CHECKS, TASK_CORE, TASK_EXPORT_CLAIM, TASK_EXPORT_GIT_REFS, TASK_EXPORT_PIN,
    TASK_EXPORT_SPAWNED_FROM, TASK_EXPORT_TIME, TASK_EXPORT_TOKENS, TASK_RELATIONS,
    TASK_STATUS_FLAG,
};
use crate::vocabulary::{nul, opt, req, req_of, Field, Shape, Ty};
use serde_json::json;
use tasqx_core::Engine;

/// The exported project record (D37) — the list row minus `default` (the
/// document carries the default once, at the top level) plus `created`.
const PROJECT_EXPORT_ROW: &[Field] = &[
    req("id", Ty::Str),
    req("name", Ty::Str),
    nul("description", Ty::Str),
    req("archived", Ty::Bool),
    req("created", Ty::Str),
];
const EVENT_ROW: &[Field] = &[
    req("id", Ty::Str),
    req("entity", Ty::Str),
    req("entity_id", Ty::Str),
    req("op", Ty::Str),
    // Every writer in this engine passes an object; `event.list` hands back
    // `null` for a row whose payload will not parse, which is a corrupt store
    // rather than a shape. Not descended into: the payload keys are per-op and
    // belong to the event-vocabulary guard in tests/engine/source_scans.rs, not
    // to the envelope freeze.
    nul("payload", Ty::Object),
    req("ts", Ty::Str),
    nul("actor", Ty::Str),
];
const R_STORE_EXPORT: Shape = &[&[
    req_of(
        "tasks",
        Ty::Array,
        &[
            TASK_CORE,
            TASK_EXPORT_TIME,
            TASK_EXPORT_PIN,
            TASK_EXPORT_TOKENS,
            TASK_RELATIONS,
            TASK_STATUS_FLAG,
            // D138: an export is self-contained (D12, D37), so the criteria
            // travel with the task like its annotations do.
            TASK_CHECKS,
            TASK_EXPORT_GIT_REFS,
            TASK_EXPORT_SPAWNED_FROM,
            TASK_EXPORT_CLAIM,
        ],
    ),
    req("dropped_dependencies", Ty::Int),
    req_of("projects", Ty::Array, &[PROJECT_EXPORT_ROW]),
    // D171: how many project rows a filtered export left out because no
    // selected task and no `project:`/`proj:` filter term named them.
    req("dropped_projects", Ty::Int),
    req_of("docs", Ty::Array, &[DOC_EXPORT_ROW]),
    // D171: how many memory docs a filtered export left out — scoped to a
    // project it does not carry, or unscoped without `include_unscoped`.
    req("dropped_docs", Ty::Int),
    // D241: quick-capture notes, scoped like docs, and the count left out.
    req_of("notes", Ty::Array, &[NOTE_EXPORT_ROW]),
    req("dropped_notes", Ty::Int),
    // D181: the graph's explicit edges, in the SAME row shape `link.list`
    // freezes, because it is the same table read through the same function.
    req_of("links", Ty::Array, &[LINK_ROW]),
    // D181: how many links a filtered export left out because one of their
    // ends is a node this document does not carry.
    req("dropped_links", Ty::Int),
    // The whole audit log (minus the bookkeeping `store.import` itself
    // writes, #176) — the SAME row shape `event.list` freezes, because it is
    // the same table.
    req_of("events", Ty::Array, &[EVENT_ROW]),
    // D171: how many events a filtered export left out because they belong
    // to a task, doc or project this document does not carry.
    req("dropped_events", Ty::Int),
    nul("default_project", Ty::Str),
]];
const R_STORE_IMPORT: Shape = &[&[
    req("imported", Ty::Int),
    req("projects_imported", Ty::Int),
    // The NAMES of the projects the import had to mint because a task named one
    // the document did not carry — a list, not a count, because the operator
    // has to be able to see which ones appeared out of nowhere. No row shape to
    // descend into: they are plain strings.
    req("projects_created", Ty::Array),
    req("docs_imported", Ty::Int),
    // Whether the document DECLARED a `docs` section at all (#179) — distinct
    // from `docs_imported`, which is 0 for both an empty section and a
    // missing one, and could not tell them apart on its own.
    req("docs_declared", Ty::Bool),
    req("events_imported", Ty::Int),
    // #1116: the rows the import wrote about itself, beside the ones it
    // carried in.
    req("events_logged", Ty::Int),
    nul("log_before", Ty::Str),
    nul("log_after", Ty::Str),
    // D181: how many links the document restored. Always present, zero for a
    // document written before the section existed — the same rule every other
    // counter here follows.
    req("links_imported", Ty::Int),
    nul("default_project", Ty::Str),
    // D177: `{id, from, to}` per task whose number a DIFFERENT task in the
    // destination already held. Always present, empty when nothing moved — the
    // same rule `projects_created` follows, and for the same reason: a write
    // the caller did not ask for has to be visible.
    req("renumbered", Ty::Array),
    // D183: `{source, kept_id, dropped_id, took}` per memory doc that merged
    // onto a doc this store already held under the same `source`. Always
    // present, empty when nothing merged — `renumbered`'s rule, and its
    // reason: the payload's id is gone afterwards. `dropped_id` is null when
    // the payload doc carried no `id` of its own (#801).
    req("docs_merged", Ty::Array),
    // D241: how many notes the document carried in.
    req("notes_imported", Ty::Int),
    req("notes_renumbered", Ty::Array),
    // D184: echoes the `dry_run` param — always present, false on a real run.
    req("dry_run", Ty::Bool),
    // D185: every known task `merge` unioned instead of replacing, and (D189)
    // which side each differing field came from. Always present, empty
    // without the flag.
    req("merged", Ty::Array),
    // D190: `{name, dropped}` per project this store already held whose own
    // non-empty description won over the payload's — a project carries no
    // `modified` stamp, so there is no later-wins call to make. Always
    // present, empty when nothing was dropped.
    req("project_description_conflicts", Ty::Array),
    // D191: `{kept, dropped, spawned_from, kept_id, dropped_id, dropped_status,
    // status, dropped_dependencies, dropped_dependency_ids}`
    // per recurrence occurrence folded into an older copy of itself. Always
    // present, empty when nothing was folded — `renumbered`'s rule.
    req("deduplicated", Ty::Array),
]];
const R_EVENT_LIST: Shape = &[&[
    req("count", Ty::Int),
    req_of(
        "events",
        Ty::Array,
        &[EVENT_ROW, EVENT_OF_STEP, EVENT_STATUSES],
    ),
]];
/// D396: not in an export, whose rows are else the same.
const EVENT_OF_STEP: &[Field] = &[nul("step", Ty::Int)];
/// `statuses: true` (D369): what an event found its task as and left it as.
const EVENT_STATUSES: &[Field] = &[opt("status_before", Ty::Str), opt("status_after", Ty::Str)];
const R_EVENT_STEPS: Shape = &[&[
    req("count", Ty::Int),
    nul("next", Ty::Int),
    nul("redo", Ty::Int),
    req_of(
        "steps",
        Ty::Array,
        &[&[
            req("step", Ty::Int),
            req("ts", Ty::Str),
            req("actor", Ty::Str),
            req("state", Ty::Str),
            nul("why", Ty::Str),
            req("tasks", Ty::Array),
            req_of("events", Ty::Array, &[EVENT_ROW]),
        ]],
    ),
]];
/// D394: the new step, the one it did again, and the undo between them.
const R_EVENT_REDO: Shape = &[&[
    req("step", Ty::Int),
    req("redone", Ty::Int),
    req("undo", Ty::Int),
    req("op", Ty::Str),
    req("tasks", Ty::Array),
    req_of("events", Ty::Array, &[EVENT_ROW]),
]];
const R_EVENT_REVERT: Shape = &[&[
    // D391: the step, each change in it, and what came after it unnumbered.
    req("step", Ty::Int),
    req("changes", Ty::Array),
    req("passed_over", Ty::Int),
    req_of(
        "reverted",
        Ty::Object,
        &[&[
            req("event", Ty::Str),
            req("op", Ty::Str),
            req("ts", Ty::Str),
        ]],
    ),
    req("short_id", Ty::Int),
    req("title", Ty::Str),
    // Per-op: what each inverse put back is that inverse's own vocabulary
    // (engine/undo/), not part of the envelope freeze.
    req("restored", Ty::Object),
    req("_rev", Ty::Int),
]];
const R_REMINDER_FIRE: Shape = &[&[
    req("fired", Ty::Bool),
    req("short_id", Ty::Int),
    req("at", Ty::Str),
]];
const R_CORE_CAPABILITIES: Shape = &[&[
    req("api", Ty::Str),
    req("methods", Ty::Array),
    req("params", Ty::Object),
    req("features", Ty::Array),
    // D369: a gauge's full mark, which is a weight of the formula and a float.
    req("urgency_full", Ty::Num),
    nul("default_project", Ty::Str),
    // D74: the store this engine answers from — the caller's own file
    // in-process, the daemon's file over the socket. Null only in-memory,
    // which is why the conformance engine (in-memory) exercises the null arm.
    nul("store", Ty::Str),
    // D336: which store it is, whatever its path. Null only on a read-only open
    // of a store no writer has opened since the id came in.
    nul("store_id", Ty::Str),
]];
const R_OTLP_STATUS: Shape = &[&[
    req("received", Ty::Int),
    req("attributed", Ty::Int),
    req("orphaned", Ty::Int),
    // Null on an empty buffer, which is why the conformance case below leaves
    // the buffer empty rather than seeding a sample.
    nul("last_seen", Ty::Str),
]];

/// Gives task #2 the two export keys no call in one test run can produce.
fn bank_time_and_mark_a_spawn(e: &Engine) {
    // A start/stop inside one test run banks zero seconds — both
    // timestamps land in the same second — and `tracked_seconds` is
    // omitted when it is zero, so the export would carry the
    // key on no task at all. It is set here the way a restore sets
    // it: through `store.import`, which is the only door that
    // writes banked time directly and is exactly the path D42's key
    // exists for.
    let mut doc = e.store_export(&json!({})).expect("export to edit");
    let task = doc["tasks"]
        .as_array_mut()
        .expect("the export carries tasks")
        .iter_mut()
        .find(|t| t["short_id"] == 2)
        .expect("the completed task is in the export");
    task["tracked_seconds"] = json!(3600);
    // D170's conditional key, set the same way: #2 recorded as a
    // spawn of #1, so `spawned_from` appears on an exported row.
    let predecessor = doc["tasks"]
        .as_array()
        .expect("tasks")
        .iter()
        .find(|t| t["short_id"] == 1)
        .expect("#1")["id"]
        .clone();
    let task = doc["tasks"]
        .as_array_mut()
        .expect("tasks")
        .iter_mut()
        .find(|t| t["short_id"] == 2)
        .expect("#2");
    task["spawned_from"] = predecessor;
    e.store_import(&doc).expect("re-import with banked time");
}

pub(super) const CASES: &[Case] = &[
    case(
        "store.export",
        "a document carrying a done task, an active task, a project, a doc and a check",
        |e| {
            rich_task(e);
            e.check_add(&json!({ "ref": 1, "body": "the criterion" }))
                .expect("check");
            plain_task(e);
            e.task_start(&json!({ "ref": 2 })).expect("start");
            e.task_stop(&json!({ "ref": 2 })).expect("stop");
            // Both tasks are annotated, not just one: the row shape below
            // `annotations` is checked per row, so a task without one would
            // leave that row's nested keys unexamined. Task 2's note lands
            // BEFORE its completion, so the completion pins it (D165) and
            // the optional `delivered_annotation_id` is observed present.
            e.annotation_add(&json!({ "ref": 2, "body": "and another" }))
                .expect("annotate");
            e.task_done(&json!({ "ref": 2 })).expect("done");
            e.task_start(&json!({ "ref": 1 })).expect("start");
            e.annotation_add(&json!({ "ref": 1, "body": "a note" }))
                .expect("annotate");
            // D138, and for the annotations' reason one relation over: the
            // row shape under `checks` is checked PER ROW, so a task
            // without one leaves that row's nested keys unexamined.
            e.check_add(&json!({ "ref": 2, "body": "a second criterion" }))
                .expect("check");
            pr_on(e, 1);
            pr_on(e, 2);
            let doc = e
                .memory_add(&json!({ "title": "kept", "body": "knowledge", "source": "x.md" }))
                .expect("doc");
            // D181: `links` is an array like `tasks` and `docs`, so its row
            // shape below is checked PER ROW — a document carrying none
            // would leave every key under it unexamined, which is how the
            // conditional `tokens` key went unfrozen for so long.
            e.link_add(&json!({
                "from": 1,
                "to": format!("memory:{}", doc["id"].as_str().expect("doc id")),
                "relation": "references",
            }))
            .expect("link");
            bank_time_and_mark_a_spawn(e);
            // D166's `tracked_adjustment_seconds` is conditional on the
            // same rule; a correction on the done task makes it appear.
            e.task_adjust_tracked(&json!({ "ref": 2, "delta": "-10m", "reason": "idle gap" }))
                .expect("adjust");
            // A measurement, because `tokens` is a THIRD conditional export
            // key beside `tracked_seconds` and `active_since`, and this
            // fixture seeded no measurement at all — so the key appeared on
            // no exported row, and its absence from the frozen shape above
            // was invisible: renaming `out["tokens"]` in export/task_rows.rs left
            // this entire suite green (review finding).
            //
            // AFTER the re-import above, not before, and the order is the
            // point. Seeded earlier, the measurement rides along in the
            // document that gets edited and fed back through `store.import`
            // — and `IMPORT_TASK_KEYS` is a closed gate, so a renamed export
            // key would blow up in that helper with a message about an
            // unknown import field, several steps before the shape check
            // ever ran. Red either way, but a red run that names the wrong
            // thing sends the next reader to the wrong file.
            e.token_add(&self_report(1)).expect("measure");
            // D236's conditional pair: a claimed open task — by the shell,
            // whose anonymous clock #1 runs on.
            e.task_claim(&json!({ "ref": 1 })).expect("claim");
            // D241: a note, so the `notes` row shape is checked.
            e.note_add(&json!({ "body": "an idea" })).expect("note");
            json!({})
        },
        R_STORE_EXPORT,
    ),
    case(
        "store.import",
        "a real export document, round-tripped into a fresh store",
        |_| {
            // Built from an export rather than by hand: the import gate is
            // closed (`IMPORT_TASK_KEYS`), so a hand-written payload would
            // freeze this suite's idea of a task document instead of the
            // engine's.
            let source = Engine::open_in_memory().expect("source store");
            rich_task(&source);
            let doc = source
                .memory_add(&json!({ "title": "kept", "body": "knowledge" }))
                .expect("doc");
            // D181: so the document carries a `links` section and
            // `links_imported` counts something rather than freezing the
            // key over a path nothing walked.
            source
                .link_add(&json!({
                    "from": 1,
                    "to": format!("memory:{}", doc["id"].as_str().expect("doc id")),
                    "relation": "references",
                }))
                .expect("link");
            source.store_export(&json!({})).expect("export")
        },
        R_STORE_IMPORT,
    ),
    case(
        "event.list",
        "the audit log, newest first",
        |e| {
            plain_task(e);
            json!({ "limit": 50 })
        },
        R_EVENT_LIST,
    ),
    case(
        "event.list",
        "in append order (`order: \"append\"`, D256)",
        |e| {
            plain_task(e);
            json!({ "ref": 1, "order": "append" })
        },
        R_EVENT_LIST,
    ),
    case(
        "event.list",
        "with what each event left its task as (`statuses: true`, D369)",
        |e| {
            plain_task(e);
            e.task_done(&json!({ "ref": 1 })).expect("done");
            json!({ "ref": 1, "statuses": true })
        },
        R_EVENT_LIST,
    ),
    case(
        "event.revert",
        "undoing the newest step, a `tag.remove` (D54)",
        |e| {
            e.task_add(&json!({ "title": "tagged", "tags": ["a"] }))
                .expect("add");
            let gone = json!({ "ref": 1, "tags": ["a"] });
            tasqx_core::dispatch(e, "tag.remove", &gone).expect("untag");
            json!({})
        },
        R_EVENT_REVERT,
    ),
    case(
        "event.redo",
        "an undone `tag.add` (D394)",
        |e| {
            e.task_add(&json!({ "title": "tagged" })).expect("add");
            for (method, params) in [
                ("tag.add", json!({ "ref": 1, "tags": ["a"] })),
                ("event.revert", json!({})),
            ] {
                tasqx_core::dispatch(e, method, &params).expect(method);
            }
            json!({})
        },
        R_EVENT_REDO,
    ),
    case(
        "event.steps",
        "a step on a task (D390)",
        |e| {
            e.task_add(&json!({ "title": "tagged" })).expect("add");
            tasqx_core::dispatch(e, "tag.add", &json!({ "ref": 1, "tags": ["a"] })).expect("tag");
            json!({})
        },
        R_EVENT_STEPS,
    ),
    case(
        "reminder.fire",
        "a first fire, so `fired` is true",
        |e| {
            e.task_add(&json!({
                "title": "ripe",
                "due": "2026-07-20T17:00:00Z",
                "remind": "-1h",
            }))
            .expect("add");
            json!({ "ref": 1, "at": "2026-07-20T16:00:00Z" })
        },
        R_REMINDER_FIRE,
    ),
    case(
        "core.capabilities",
        "the feature-detection read every client starts with",
        |e| {
            e.project_create(&json!({ "name": "work" }))
                .expect("create");
            json!({})
        },
        R_CORE_CAPABILITIES,
    ),
    case(
        "otlp.status",
        "an empty buffer, so `last_seen` exercises its null arm (#222)",
        |_| json!({}),
        R_OTLP_STATUS,
    ),
];
