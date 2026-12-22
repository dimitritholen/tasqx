//! The reads that choose and prepare work: `task.next`, `task.list` and
//! `task.brief`.

use super::annotations::{
    ANNOTATION_CAP, ANNOTATION_PAGING, ANNOTATION_ROW, TASK_ANNOTATIONS, TASK_ANNOTATIONS_REMOVED,
    TOMBSTONE_ROW,
};
use super::checks::{TASK_CHECK, TASK_CHECKS};
use super::git::{GIT_REF_ROW, TASK_GIT_REFS};
use super::memory::MEMORY_HIT_ROW;
use super::task_row::{
    BLOCKER_ROW, TASK_BLOCKED, TASK_BLOCKS, TASK_BUDGET_GAUGE, TASK_CARD_NOTES, TASK_CLAIM,
    TASK_CORE, TASK_DEPENDS_ON, TASK_LIST_CLAIM, TASK_LIVE_TIME, TASK_SPAWNED_FROM, TASK_STALLED,
    TASK_STATUS_FLAG, TASK_UNMET_BLOCKERS,
};
use super::tokens::{MEASUREMENT_ROW, TASK_TOKENS};
use super::{f, n, o, FieldDoc, MethodShape};

/// A resume row of `task.next` (D213), in `active[]` and `recent[]` alike.
pub const NEXT_ROW: &[FieldDoc] = &[
    f("short_id", "integer", "The task's short id."),
    f("title", "string", "The task's title."),
    f("status", "string", "The task's stored status text."),
    n(
        "note",
        "object",
        "The task's newest annotation, or null when it has none.",
    ),
];

/// What `task.next` adds to an `active[]` row.
pub(crate) const NEXT_ACTIVE_ROW: &[FieldDoc] = &[
    n("active_since", "string", "When the running interval began."),
    n(
        "held_by",
        "string",
        "The actor on the task's latest start (D140); null when that start named none.",
    ),
];

/// A `task.next` row's `note`.
pub(crate) const NEXT_NOTE: &[FieldDoc] = &[
    f(
        "body",
        "string",
        "The note, whitespace collapsed and cut at 200 characters with `…`.",
    ),
    f("created", "string", "When the note was written."),
];

/// `task.next`'s result.
pub const R_TASK_NEXT: &[FieldDoc] = &[
    n("task", "object", "The most urgent unblocked task — the first row `task.list` gives for `@working`, scoped, sorted `-urgency` — or null when nothing is workable."),
    n("summary", "string", "The first paragraph of that task's OLDEST annotation, whitespace collapsed and cut at 400 characters; null when the task has no notes or there is no task."),
    f("store_empty", "boolean", "Whether the store has ever held a task, which tells \"nothing yet\" from \"nothing matched\"."),
    f("total", "integer", "How many unblocked tasks matched the scope, of which `task` is the most urgent."),
    o("active", "array", "Present with `resume: true`: every open-and-active task in scope, `{short_id, title, status, note, active_since, held_by}`. `held_by` is the actor on the task's latest start (D140), or null."),
    o("recent", "array", "Present with `resume: true`: up to five open, non-active tasks in scope whose newest annotation is the most recent, newest first, `{short_id, title, status, note}`. `note` is `{body, created}` with the body cut at 200 characters."),
    o("stalled", "object", "Present only when an active task in scope has had no progress for longer than `tasks.stalled_after`. tasqx never stops or closes such a task: what to do depends on whose it is."),
];

/// `task.next`'s `stalled`.
pub const NEXT_STALLED: &[FieldDoc] = &[
    f(
        "total",
        "integer",
        "How many stalled tasks the scope holds; the filter `@stalled` lists them all.",
    ),
    f(
        "tasks",
        "array",
        "The first three: the caller's own, then those nobody holds, then those under another holder's claim, each longest without progress first.",
    ),
];

/// One task `stalled` names.
pub const NEXT_STALLED_ROW: &[FieldDoc] = &[
    f("short_id", "integer", "The task's short id — the small number every `ref` accepts and the CLI prints."),
    f("title", "string", "The task's title, verbatim."),
    f("stalled_since", "string", "When its last progress was (UTC)."),
    f("own", "boolean", "Whether it is the caller's to settle: the live claim is the caller's, or there is none and the log shows that the caller started the clock."),
    n("claimed_by", "string", "Who else holds a live claim on it, so it is theirs to settle; null when nobody does or the caller itself does."),
    n("started_by", "string", "Who started the clock, when there is no live claim: ask them before you stop it. `user` is the terminal. Null under a live claim, and when the log does not hold that start."),
    f("_rev", "integer", "The revision this was read at. Pass it as `expected_rev` to the call that finishes or stops the task, so a task that changed since is refused."),
];

/// `task.list`'s result.
pub const R_TASK_LIST: &[FieldDoc] = &[
    f("count", "integer", "How many rows came back."),
    f("total", "integer", "How many tasks matched the filter, before `limit` truncated."),
    n("next_offset", "integer", "The `offset` that fetches the next page; null once nothing is left."),
    f("store_empty", "boolean", "Whether the store has ever held a task at all — how \"nothing yet\" is told apart from \"nothing matched\"."),
    f("tasks", "array", "The matching tasks, one row each."),
];

/// D170: what the previous occurrence of a recurring task delivered.
pub const BRIEF_LAST_TIME: &[FieldDoc] = &[
    f(
        "short_id",
        "integer",
        "The task's short id — the small number every `ref` accepts and the CLI prints.",
    ),
    f("title", "string", "The task's title, verbatim."),
    n("completed", "string", "When the previous occurrence was completed."),
    n(
        "delivered",
        "string",
        "The first paragraph of its newest note — the delivery note — or null when nobody wrote one.",
    ),
];

/// `task.brief`'s result.
pub const R_TASK_BRIEF: &[FieldDoc] = &[
    f(
        "task",
        "object",
        "`task.get`'s own result for this task, without `urgency_breakdown` — the brief does not take `explain`.",
    ),
    f(
        "neighbourhood",
        "object",
        "What this task waits on and what it releases.",
    ),
    f(
        "memory",
        "object",
        "A `memory.search` result under an expression derived from the task's own words, fused with a meaning query made of the same words (D196).",
    ),
    o(
        "last_time",
        "object",
        "Present only on a recurrence spawn: the previous occurrence and what it delivered (D170).",
    ),
    // Absent unless asked for, and then null when there are no rulings and no notes.
    FieldDoc {
        null_ok: true,
        ..o(
            "rulings_section",
            "string",
            "Present only with `rulings: true`: the standing rulings for the project of `workdir`, ranked for this task with the docs it pins first (D246), as the MCP handshake words them, followed by recent non-standing notes under their own \"context, not rulings\" heading; null only when there are neither (D248). A non-null section does not mean a standing ruling exists.",
        )
    },
];

/// D136's neighbourhood: what the task waits on, and what it releases.
pub const BRIEF_NEIGHBOURHOOD: &[FieldDoc] = &[
    f(
        "depends_on",
        "array",
        "Each prerequisite, with its newest annotation — what that task concluded.",
    ),
    f(
        "blocks",
        "array",
        "What this task releases when it completes, title and status only.",
    ),
];

/// One prerequisite, with what it concluded.
pub const BRIEF_PREREQUISITE: &[FieldDoc] = &[
    f(
        "short_id",
        "integer",
        "The task's short id — the small number every `ref` accepts and the CLI prints.",
    ),
    f("title", "string", "The task's title, verbatim."),
    f("status", "string", "The prerequisite's status."),
    n(
        "annotation",
        "object",
        "The prerequisite's newest note, or null when nobody wrote one.",
    ),
];

/// One dependent, title and status only.
pub const BRIEF_DEPENDENT: &[FieldDoc] = &[
    f(
        "short_id",
        "integer",
        "The task's short id — the small number every `ref` accepts and the CLI prints.",
    ),
    f("title", "string", "The task's title, verbatim."),
    f("status", "string", "The dependent's status."),
];

/// The brief's memory half: a search result plus what D147's reservation did.
pub const BRIEF_MEMORY: &[FieldDoc] = &[
    f("count", "integer", "How many hits came back."),
    f("total", "integer", "How many entries matched, by words or by meaning, before the page was cut."),
    f("has_more", "boolean", "Whether anything was left behind."),
    f("hits", "array", "The hits themselves — the same rows `memory.search` returns, each with its `via`."),
    n("matched", "string", "The FTS expression tasqx derived from the task; null when the task had no searchable word."),
    n("project", "string", "The project the search was scoped to, or null."),
    f("reserved_docs", "integer", "How many of the page's slots were held for knowledge docs (D147)."),
    f("docs_total", "integer", "How many docs matched."),
    f("annotations_total", "integer", "How many annotations matched."),
    n("semantic", "object", "What the meaning side ran: `{model, min_similarity, query}`, `query` being the text the brief derived from the task's title, tags and project; null when it compared nothing (D196)."),
];

/// The brief's `memory.semantic` object.
pub(crate) const BRIEF_MEMORY_SEMANTIC: &[FieldDoc] = &[
    f("model", "string", "The embedding model's id."),
    f(
        "min_similarity",
        "number",
        "The floor a match by meaning had to reach.",
    ),
    f(
        "query",
        "string",
        "The text embedded: the task's title, tags and project leaf.",
    ),
];

/// The shape of each method documented here.
pub(super) const SHAPES: &[MethodShape] = &[
    (
        "task.next",
        &[
            ("result", R_TASK_NEXT),
            ("result.task", TASK_CORE),
            ("result.task", TASK_LIVE_TIME),
            ("result.task", TASK_BLOCKED),
            ("result.task", TASK_LIST_CLAIM),
            ("result.task", TASK_STATUS_FLAG),
            ("result.task", TASK_STALLED),
            ("result.stalled", NEXT_STALLED),
            ("result.stalled.tasks[]", NEXT_STALLED_ROW),
            ("result.active[]", NEXT_ROW),
            ("result.active[]", NEXT_ACTIVE_ROW),
            ("result.active[].note", NEXT_NOTE),
            ("result.recent[]", NEXT_ROW),
            ("result.recent[].note", NEXT_NOTE),
        ],
    ),
    (
        "task.list",
        &[
            ("result", R_TASK_LIST),
            ("result.tasks[]", TASK_CORE),
            ("result.tasks[]", TASK_LIVE_TIME),
            ("result.tasks[]", TASK_BLOCKED),
            ("result.tasks[]", TASK_LIST_CLAIM),
            ("result.tasks[]", TASK_STATUS_FLAG),
            ("result.tasks[]", TASK_STALLED),
        ],
    ),
    (
        "task.brief",
        &[
            ("result", R_TASK_BRIEF),
            // The task half is `task.get`'s result, less `urgency_breakdown`:
            // the brief never forwards `explain`.
            ("result.task", TASK_CARD_NOTES),
            ("result.task", TASK_BUDGET_GAUGE),
            ("result.task", TASK_CHECKS),
            ("result.task", TASK_GIT_REFS),
            ("result.task", TASK_CORE),
            ("result.task", TASK_LIVE_TIME),
            ("result.task", TASK_DEPENDS_ON),
            ("result.task", TASK_ANNOTATIONS),
            ("result.task", TASK_BLOCKS),
            ("result.task", TASK_SPAWNED_FROM),
            ("result.task", TASK_CLAIM),
            ("result.task", ANNOTATION_PAGING),
            ("result.task", TASK_ANNOTATIONS_REMOVED),
            ("result.task", TASK_TOKENS),
            ("result.task", TASK_BLOCKED),
            ("result.task", TASK_STATUS_FLAG),
            ("result.task", TASK_UNMET_BLOCKERS),
            ("result.task.checks[]", TASK_CHECK),
            ("result.task.git_refs[]", GIT_REF_ROW),
            ("result.task.annotations[]", ANNOTATION_ROW),
            ("result.task.annotations[]", ANNOTATION_CAP),
            ("result.task.first_annotation", ANNOTATION_ROW),
            ("result.task.first_annotation", ANNOTATION_CAP),
            ("result.task.delivered_annotation", ANNOTATION_ROW),
            ("result.task.delivered_annotation", ANNOTATION_CAP),
            ("result.task.annotations_removed[]", TOMBSTONE_ROW),
            ("result.task.tokens[]", MEASUREMENT_ROW),
            ("result.task.unmet_blockers[]", BLOCKER_ROW),
            ("result.neighbourhood", BRIEF_NEIGHBOURHOOD),
            ("result.neighbourhood.depends_on[]", BRIEF_PREREQUISITE),
            ("result.neighbourhood.blocks[]", BRIEF_DEPENDENT),
            ("result.memory", BRIEF_MEMORY),
            ("result.last_time", BRIEF_LAST_TIME),
            ("result.memory.hits[]", MEMORY_HIT_ROW),
            ("result.memory.semantic", BRIEF_MEMORY_SEMANTIC),
        ],
    ),
];
