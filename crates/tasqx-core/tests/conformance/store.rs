//! The store as a whole, its export, import, events, reminders, telemetry buffer
//! and capabilities: the frozen answers.

use crate::memory::DOC_EXPORT_ROW;
use crate::notes::NOTE_EXPORT_ROW;
use crate::relations::LINK_ROW;
use crate::task_rows::{
    TASK_CHECKS, TASK_CORE, TASK_EXPORT_CLAIM, TASK_EXPORT_GIT_REFS, TASK_EXPORT_PIN,
    TASK_EXPORT_SPAWNED_FROM, TASK_EXPORT_TIME, TASK_EXPORT_TOKENS, TASK_RELATIONS,
    TASK_STATUS_FLAG,
};
use crate::vocabulary::{nul, req, req_of, Field, Shape, Ty};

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
    // belong to the event-vocabulary guard in tests/engine.rs, not to the
    // envelope freeze.
    nul("payload", Ty::Object),
    req("ts", Ty::Str),
    nul("actor", Ty::Str),
];
pub(super) const R_STORE_EXPORT: Shape = &[&[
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
pub(super) const R_STORE_IMPORT: Shape = &[&[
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
    // status, dropped_dependencies}`
    // per recurrence occurrence folded into an older copy of itself. Always
    // present, empty when nothing was folded — `renumbered`'s rule.
    req("deduplicated", Ty::Array),
]];
pub(super) const R_EVENT_LIST: Shape = &[&[
    req("count", Ty::Int),
    req_of("events", Ty::Array, &[EVENT_ROW]),
]];
pub(super) const R_EVENT_REVERT: Shape = &[&[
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
    // (engine/undo.rs), not part of the envelope freeze.
    req("restored", Ty::Object),
    req("_rev", Ty::Int),
]];
pub(super) const R_REMINDER_FIRE: Shape = &[&[
    req("fired", Ty::Bool),
    req("short_id", Ty::Int),
    req("at", Ty::Str),
]];
pub(super) const R_CORE_CAPABILITIES: Shape = &[&[
    req("api", Ty::Str),
    req("methods", Ty::Array),
    req("params", Ty::Object),
    req("features", Ty::Array),
    nul("default_project", Ty::Str),
    // D74: the store this engine answers from — the caller's own file
    // in-process, the daemon's file over the socket. Null only in-memory,
    // which is why the conformance engine (in-memory) exercises the null arm.
    nul("store", Ty::Str),
]];
pub(super) const R_OTLP_STATUS: Shape = &[&[
    req("received", Ty::Int),
    req("attributed", Ty::Int),
    req("orphaned", Ty::Int),
    // Null on an empty buffer, which is why the conformance case below leaves
    // the buffer empty rather than seeding a sample.
    nul("last_seen", Ty::Str),
]];
