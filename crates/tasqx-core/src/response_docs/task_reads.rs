//! The reads that choose and prepare work: `task.next`, `task.list` and
//! `task.brief`.

use super::{f, n, o, FieldDoc};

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
