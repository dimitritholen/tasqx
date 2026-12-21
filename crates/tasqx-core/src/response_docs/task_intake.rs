//! How a task comes in: `task.add` and the triage of proposals.

use super::{f, n, o, FieldDoc, MethodShape};

/// `task.add`'s result.
pub const R_TASK_ADD: &[FieldDoc] = &[
    f("id", "string", "The new task's uuid — stable, and what an export and an import agree on."),
    f("short_id", "integer", "The task's short id — the small number every `ref` accepts and the CLI prints."),
    f("status", "string", "The status the task landed in: `pending`, or `backlog` when a future `wait` parks it."),
    n("project", "string", "The project the task actually landed in — for an inherited default this is the only place the caller learns it."),
    f("urgency", "number", "The urgency score the fixed formula gives it (D1)."),
    n("recurrence", "string", "The recurrence rule as stored, or null."),
    f("title", "string", "The title as STORED — the CLI's inline sugar can rewrite what you typed, so this is what to verify against."),
    n("due", "string", "The due date resolved to an instant: `due: \"friday\"` comes back as its ISO timestamp."),
    f("tags", "array", "The tags as stored, lowercased and deduplicated."),
    n("scheduled", "string", "The scheduled date resolved to an instant, the same way `due` is."),
    o("warnings", "array", "Present only when the title carries CLI inline sugar (`+tag`, `due:`, `!prio`…), which this door stores verbatim and never parses: one line naming those words."),
    o("checks", "array", "Present only when the call named `checks` (D213): the criteria created with the task, each `{id, body, state, position}` — the ids `check.set` takes."),
    o("depends_on", "array", "Present only when the call named `depends_on` (D213): the short ids the task now waits on, deduplicated."),
    o("blocked", "boolean", "Present with `depends_on`: whether any of those prerequisites is still open."),
    f("similar", "array", "Always present: up to three open tasks of the same project that look like this one, best first, each `{id, short_id, title, similarity}`; empty when none does. A warning only — the task was added either way (D237)."),
    f("similar_skipped", "boolean", "Always present: true when the comparison could not run, so `similar` is empty for that reason rather than because nothing looks alike; the task was added either way (D237)."),
    o("discovered_from", "integer", "Present only when the call named `discovered_from` (D238): the short id of the task this one was found on, now linked to it with `derived_from`."),
];

/// One near-duplicate in `task.add`'s `similar` (D237).
pub(crate) const TASK_ADD_SIMILAR: &[FieldDoc] = &[
    f("id", "string", "The open task's uuid."),
    f("short_id", "integer", "The open task's short id."),
    f("title", "string", "The open task's title."),
    f("similarity", "number", "How alike the two read, as the cosine of their embeddings rounded to three decimals; at or above the threshold D237 tuned."),
];

/// One created criterion in `task.add`'s `checks`.
pub(crate) const TASK_ADD_CHECK: &[FieldDoc] = &[
    f(
        "id",
        "string",
        "The criterion's id — what `check.set` takes as `check_id`.",
    ),
    f("body", "string", "The criterion as written."),
    f(
        "state",
        "string",
        "Always `open` here: a new criterion is a claim nobody has marked.",
    ),
    f(
        "position",
        "integer",
        "Its place in the task's list, from 0, in the order given.",
    ),
];

/// `task.triage`'s result (D238).
pub const R_TASK_TRIAGE: &[FieldDoc] = &[
    f("short_id", "integer", "The proposal's short id."),
    f("title", "string", "Its title."),
    f("action", "string", "`accept`, `decline` or `duplicate`, as asked."),
    f("status", "string", "Its status now: `pending` (or `backlog` while a future `wait` or `scheduled` holds it) after `accept`, `cancelled` otherwise (D238)."),
    f("_rev", "integer", "The proposal's revision after the call."),
    f("unblocked", "array", "Short ids of open tasks the decline or duplicate released, as `task.cancel` reports them (D11). Empty after `accept`."),
    o("of", "object", "Present on `duplicate`: `{short_id, title}` of the task it repeats, now linked to it with `duplicates`."),
    o("moved_annotations", "integer", "Present on `duplicate`: how many notes moved to `of` (D211)."),
];

/// `task.triage_list`'s result (D238).
pub const R_TASK_TRIAGE_LIST: &[FieldDoc] = &[
    f("tasks", "array", "The page of proposals, oldest first, each `{short_id, title, created, client, discovered_from}`."),
    f("total", "integer", "How many tasks are in triage, the page aside."),
    n("next_offset", "integer", "The `offset` that reads the next page; null on the last."),
];

/// One proposal in `task.triage_list` (D238).
pub(crate) const TRIAGE_ROW: &[FieldDoc] = &[
    f("short_id", "integer", "The proposal's short id."),
    f("title", "string", "Its title."),
    f("created", "string", "When it was filed."),
    n(
        "client",
        "string",
        "The tool its `add` event names, or null when none did.",
    ),
    n(
        "discovered_from",
        "object",
        "`{short_id, title}` of the task its `derived_from` link points at, or null.",
    ),
];

/// The shape of each method documented here.
pub(super) const SHAPES: &[MethodShape] = &[
    (
        "task.add",
        &[
            ("result", R_TASK_ADD),
            ("result.checks[]", TASK_ADD_CHECK),
            ("result.similar[]", TASK_ADD_SIMILAR),
        ],
    ),
    ("task.triage", &[("result", R_TASK_TRIAGE)]),
    (
        "task.triage_list",
        &[
            ("result", R_TASK_TRIAGE_LIST),
            ("result.tasks[]", TRIAGE_ROW),
        ],
    ),
];
