//! `store.export` and `store.import`, and the parts only an exported task has.

use super::annotations::ANNOTATION_ROW;
use super::checks::{TASK_CHECK, TASK_CHECKS};
use super::git::{GIT_REF_ROW, TASK_EXPORT_GIT_REFS};
use super::links::LINK_ROW;
use super::memory::DOC_EXPORT_ROW;
use super::notes::NOTE_EXPORT_ROW;
use super::projects::PROJECT_EXPORT_ROW;
use super::service::EVENT_ROW;
use super::task_row::{TASK_CORE, TASK_DEPENDS_ON, TASK_STATUS_FLAG};
use super::tokens::MEASUREMENT_ROW;
use super::{f, n, o, FieldDoc, MethodShape};

/// D170: the same link on an export row, by uuid and only when set.
pub const TASK_EXPORT_SPAWNED_FROM: &[FieldDoc] = &[o(
    "spawned_from",
    "string",
    "The uuid of the task whose completion spawned this one (D170). Omitted on any other task.",
)];

/// D236: the claim on an export row, as stored and only when set.
pub const TASK_EXPORT_CLAIM: &[FieldDoc] = &[
    o(
        "claimed_by",
        "string",
        "The claim's holder (D236), expired or not. Omitted on an unclaimed task.",
    ),
    o(
        "claim_expires",
        "string",
        "When that claim's lease runs out (D236). Omitted with `claimed_by`.",
    ),
];

/// D165: on an export row, the pin is present only when there is one.
pub const TASK_EXPORT_PIN: &[FieldDoc] = &[
    o("delivered_annotation_id", "string", "The note `task.done` pinned as the delivery note (D165). Present only on a task a completion pinned one on."),
];

/// `store.export`'s result.
pub const R_STORE_EXPORT: &[FieldDoc] = &[
    f(
        "tasks",
        "array",
        "Every task in scope, whole: fields, tags, notes, criteria, edges and measurements.",
    ),
    f(
        "dropped_dependencies",
        "integer",
        "How many dependency edges pointed outside the filtered slice and were dropped.",
    ),
    f(
        "projects",
        "array",
        "Every project this document needs: all of them on an unfiltered export, or the ones named by the filter or by an exported task on a filtered one.",
    ),
    f(
        "dropped_projects",
        "integer",
        "How many project rows a filtered export left out because nothing exported named them.",
    ),
    f(
        "docs",
        "array",
        "Every memory doc this document needs, scoped like `projects`; an unscoped doc ships only with `include_unscoped`.",
    ),
    f(
        "dropped_docs",
        "integer",
        "How many memory docs a filtered export left out, scoped or unscoped.",
    ),
    f(
        "notes",
        "array",
        "Every quick-capture note (D241), scoped like `docs`: a note's project in scope, an unscoped one only with `include_unscoped`. The stored row, without the derived `has_links`.",
    ),
    f(
        "dropped_notes",
        "integer",
        "How many notes a filtered export left out, scoped or unscoped.",
    ),
    f(
        "links",
        "array",
        "Every explicit link (D160) whose BOTH ends are nodes this document carries — the same row `link.list` pages.",
    ),
    f(
        "dropped_links",
        "integer",
        "How many links a filtered export left out because one of their ends is a node this document does not carry.",
    ),
    f(
        "events",
        "array",
        "The whole audit log for what this document carries, minus the bookkeeping rows an import itself writes, plus the `memory.remove` or `link.remove` of a doc or link that is gone from this store and within the document's scope, so a merge elsewhere can apply it (D197).",
    ),
    f(
        "dropped_events",
        "integer",
        "How many events the export left out because they belong to a task, doc, project or link this document does not carry — on an unfiltered export, the history of a removed doc other than its removal, since its `memory.add` names the title the removal took away (D197).",
    ),
    n(
        "default_project",
        "string",
        "The store's default project, or null — also null when a filtered export did not carry it among `projects`.",
    ),
];

/// The restore spelling of tracked time (D42): raw seconds, both keys omitted when they would be zero.
pub const TASK_EXPORT_TIME: &[FieldDoc] = &[
    o(
        "tracked_seconds",
        "integer",
        "Tracked time in raw seconds (D42). Omitted when it would be zero.",
    ),
    o(
        "tracked_adjustment_seconds",
        "integer",
        "The signed net of the `task.adjust_tracked` corrections inside `tracked_seconds` (D166). Omitted when it would be zero.",
    ),
    o(
        "active_since",
        "string",
        "The open interval's anchor, omitted when no timer is running.",
    ),
];

/// The same measurements on an export row, where the key is omitted rather than empty.
pub const TASK_EXPORT_TOKENS: &[FieldDoc] = &[o(
    "tokens",
    "array",
    "Every token measurement against this task. Omitted entirely for a task that has none.",
)];

/// `store.export`'s notes, whose rows are never cut or paged.
pub const TASK_EXPORT_ANNOTATIONS: &[FieldDoc] = &[f(
    "annotations",
    "array",
    "Every note on the task — an export carries the whole history, unpaged.",
)];

/// `store.import`'s result.
pub const R_STORE_IMPORT: &[FieldDoc] = &[
    f("imported", "integer", "How many tasks the document brought in."),
    f("projects_imported", "integer", "How many projects it carried."),
    f("projects_created", "array", "The NAMES of projects minted because a task named one the document did not carry — a list, so nothing appears out of nowhere unseen."),
    f("docs_imported", "integer", "How many knowledge docs came in."),
    f("docs_declared", "boolean", "Whether the document had a `docs` section at all — an empty one told apart from a missing one (#179)."),
    f("events_imported", "integer", "How many audit rows came in."),
    f("events_logged", "integer", "How many audit rows the import wrote about itself — an `import` per task, project and note, a `memory.add` per doc, and an `import` for each link that it wrote and for a default project that it set — on top of `events_imported`; an export never carries them (#1116). A link that is here already in the same words and a default that stands get none. A `merge` writes the others too only for what it changed (D366)."),
    n("log_before", "string", "The id of the last event in this store's log when the import began, in append order, or null for an empty log. What is after it, up to `log_after`, is the import's (D366)."),
    n("log_after", "string", "The id of the last event when the import ended."),
    f("links_imported", "integer", "How many explicit links came in (D181) — an edge this store already held under a different id counts, because that is the same edge stated twice. Zero for a document with no `links` section."),
    n("default_project", "string", "The default project after the import, or null."),
    f("renumbered", "array", "Every task whose `short_id` a DIFFERENT task in this store already held, as `{id, from, to}` — it kept its id and took the next free number (D177). Empty when nothing moved."),
    f("notes_renumbered", "array", "Every note whose `short_id` a DIFFERENT note in this store already held, as `{id, from, to, text}` — it kept its id and took a number above the whole payload (D177's rule, D241). `text` is the note's first line, cut at 80 characters, without control characters and marks that turn the direction of text (D355). Empty when nothing moved."),
    f("notes_imported", "integer", "How many notes the document's `notes` section carried in (D241): a new note keeps its short id unless one here holds it, a known one is replaced, or on `merge` takes the later `modified`. Zero for a document with none."),
    f("docs_merged", "array", "Every memory doc that landed on a doc this store already held under the same `source`, as `{source, kept_id, dropped_id, took}` — the stored id is kept, the payload's is dropped, and `took` is `payload` when the payload's `modified` was later (its title, body, project and standing were written) or `store` when it was not (nothing was written). `dropped_id` is null when the payload doc carried no `id` of its own, rather than a minted one a dry run would then roll back. D183. Empty when nothing merged. A doc whose source is held by a doc of a different project (both non-null) is never folded: the import is refused whole with `conflict`, naming both ids and projects and the exact `memory update --source` key that settles it (D257)."),
    f("dry_run", "boolean", "Echoes the `dry_run` param (D184). True means every row above was written and then rolled back — the answer describes what WOULD have happened, not what is now on disk."),
    f("merged", "array", "Every task this store ALREADY held that `merge` unioned rather than replaced, as `{id, took, from_payload, from_store, tracked_delta_seconds}`. Each scalar field group follows the side whose latest event touched it (D189); `from_payload` and `from_store` name the fields that differed and the side each was taken from, and `took` is `payload` or `store` when one side supplied all of them, `mixed` when both did, and D185's later-`modified` side when none differed. `tracked_delta_seconds` is how far the tracked total moved: the total is counted from the union of both event logs, plus the larger of the two sides' totals the logs do not explain. Its annotations, checks, tokens, tags and edges are unioned either way, less every row whose removal, in either event log, is later than its last write (D197). D185. Empty when `merge` was not asked for, or when the document carried nothing this store had seen."),
    f("project_description_conflicts", "array", "Every project this store already held whose OWN non-empty description was kept over the payload's, as `{name, dropped}` — a project carries no `modified` stamp, so there is no later-wins call to make and the destination's text always wins (D190). `archived` is still taken from the payload unconditionally. Empty when nothing was dropped."),
    f("deduplicated", "array", "Every recurrence occurrence folded into an older copy of itself, as `{kept, dropped, spawned_from, kept_id, dropped_id, dropped_status, status, dropped_dependencies, dropped_dependency_ids}` (short ids, then uuids). Every group in the store sharing `spawned_from`, `due` and `scheduled` keeps the lowest id and takes the other's notes, checks, tags, edges, links, tokens and events. `status` is the survivor's afterwards: the copy with the latest status event wins it (D189's rule), and tracked time is counted from both copies' event logs, each event once. `dropped_dependencies` names the survivor's edges dropped because the fold would have closed a cycle, by the short id of the task each was on, and `dropped_dependency_ids` holds the uuids of those tasks in the same order (D355). D191. Empty when nothing was folded."),
];

/// The shape of each method documented here.
pub(super) const SHAPES: &[MethodShape] = &[
    (
        "store.export",
        &[
            ("result", R_STORE_EXPORT),
            ("result.tasks[]", TASK_CORE),
            ("result.tasks[]", TASK_EXPORT_TIME),
            ("result.tasks[]", TASK_EXPORT_PIN),
            ("result.tasks[]", TASK_EXPORT_TOKENS),
            ("result.tasks[]", TASK_EXPORT_GIT_REFS),
            ("result.tasks[]", TASK_DEPENDS_ON),
            ("result.tasks[]", TASK_EXPORT_ANNOTATIONS),
            ("result.tasks[]", TASK_STATUS_FLAG),
            ("result.tasks[]", TASK_CHECKS),
            ("result.tasks[]", TASK_EXPORT_SPAWNED_FROM),
            ("result.tasks[]", TASK_EXPORT_CLAIM),
            ("result.tasks[].tokens[]", MEASUREMENT_ROW),
            ("result.tasks[].annotations[]", ANNOTATION_ROW),
            ("result.tasks[].checks[]", TASK_CHECK),
            ("result.tasks[].git_refs[]", GIT_REF_ROW),
            ("result.projects[]", PROJECT_EXPORT_ROW),
            ("result.docs[]", DOC_EXPORT_ROW),
            ("result.notes[]", NOTE_EXPORT_ROW),
            ("result.links[]", LINK_ROW),
            ("result.events[]", EVENT_ROW),
        ],
    ),
    ("store.import", &[("result", R_STORE_IMPORT)]),
];
