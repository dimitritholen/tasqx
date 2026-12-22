//! The parts a task row is composed of, shared by every read that carries one.

use super::annotations::{
    ANNOTATION_CAP, ANNOTATION_PAGING, ANNOTATION_ROW, TASK_ANNOTATIONS, TASK_ANNOTATIONS_REMOVED,
    TOMBSTONE_ROW,
};
use super::checks::{TASK_CHECK, TASK_CHECKS};
use super::git::{GIT_REF_ROW, TASK_GIT_REFS};
use super::tokens::{MEASUREMENT_ROW, TASK_TOKENS};
use super::{f, n, o, FieldDoc, MethodShape};

/// The canonical task object — the shape every task-shaped surface starts from.
pub const TASK_CORE: &[FieldDoc] = &[
    f("id", "string", "The task's uuid, stable across exports and machines."),
    f("short_id", "integer", "The task's short id — the small number every `ref` accepts and the CLI prints."),
    f("title", "string", "The task's title, verbatim."),
    f("status", "string", "`pending`, `backlog`, `active`, `done` or `cancelled` — or, on a stored row whose status text this build does not recognize, that text verbatim, with `status_unrecognized: true` beside it."),
    n("priority", "string", "`H`, `M`, `L`, or null for none."),
    n("project", "string", "The project the task belongs to, or null."),
    n("due", "string", "When it is due, as an instant, or null."),
    n("scheduled", "string", "When work is planned to start, or null. While it is in the future a `pending` task reads as `backlog`, out of the working set, as with `wait`; `active`, `done` and `cancelled` keep their status."),
    n("wait", "string", "Holds the task out of the working set until this instant, or null. While it is in the future a `pending` task reads as `backlog`; `active`, `done` and `cancelled` keep their status."),
    n("estimate", "string", "The estimate as an ISO 8601 duration (`PT4H`), or null."),
    n("recurrence", "string", "The recurrence rule (`every 3 days`), or null."),
    n("remind", "string", "The reminder spec — an offset from `due` or an absolute instant — or null."),
    f("urgency", "number", "The urgency score (D1): priority, due proximity and age, summed."),
    f("tags", "array", "Every tag on the task, as plain strings."),
    f("created", "string", "When the task was captured."),
    f("modified", "string", "When it last changed."),
    n("completed", "string", "When `task.done` completed it, or null. `task.reopen` clears it, and `task.cancel` does not set it."),
    n("budget_tokens", "integer", "The size gauge over FRESH tokens (D139), or null for no threshold. It stops nothing."),
    f("_rev", "integer", "The task's revision counter. The methods that change the task or its tags, notes, checks and dependencies bump it; `token.add`, `token.remove` and `reminder.fire` leave it alone. Send it back as `expected_rev` to make a change conditional."),
];

/// The live-read spelling of tracked time: an ISO duration plus the open interval's anchor.
pub const TASK_LIVE_TIME: &[FieldDoc] = &[
    f(
        "tracked",
        "string",
        "Time on the clock as an ISO duration, the interval still running included up to the moment of the read (D166). `active_since` marks where that one began.",
    ),
    f(
        "tracked_adjustment",
        "string",
        "The net of every `task.adjust_tracked` correction already inside `tracked`, as a signed ISO duration (`-PT2H25M`); `PT0S` when there is none.",
    ),
    n(
        "active_since",
        "string",
        "When the open interval started, or null when the timer is not running.",
    ),
];

/// Whether an unmet dependency is holding the task back.
pub const TASK_BLOCKED: &[FieldDoc] = &[f(
    "blocked",
    "boolean",
    "Whether an unmet dependency is holding this task back.",
)];

/// D236: a list row's live claim holder.
pub const TASK_LIST_CLAIM: &[FieldDoc] = &[
    n(
        "claimed_by",
        "string",
        "Who holds a live claim on this task (D236), or null.",
    ),
    n(
        "claim_expires",
        "string",
        "When that claim's lease runs out (UTC); null with `claimed_by`.",
    ),
];

/// The flag a row carries when its stored `status` is text this build does not recognize.
pub const TASK_STATUS_FLAG: &[FieldDoc] = &[
    o("status_unrecognized", "boolean", "Present, and true, only on a row whose `status` no writer of this build could have produced — a store an older import wrote unvalidated, or a hand-edited one. `store.import` now refuses such a status."),
];

/// D359: on a list row of an active task without recent progress.
pub const TASK_STALLED: &[FieldDoc] = &[
    o("stalled_since", "string", "Present only on an active task whose event log shows no progress for longer than `tasks.stalled_after`: when the last progress was (UTC). A renewed or released claim, an import and what tasqx or a hook records by itself are not progress."),
    o("started_by", "string", "Beside `stalled_since`, on a task under no live claim: who started its running clock, `user` for the terminal. Absent when the log does not hold that start."),
];

/// D139's derived pair: what was spent, and whether that is past the budget.
pub const TASK_BUDGET_GAUGE: &[FieldDoc] = &[
    f("fresh_tokens", "integer", "Fresh tokens spent on this task — input, output and cache creation, never cache reads (D139), plus any unsplit `total_tokens` in full (D167)."),
    n("over", "boolean", "Whether `fresh_tokens` is past `budget_tokens`; null when no budget was set, because there is no verdict to give."),
];

/// The forward dependency edge: what this task waits on. The same key on a
/// live read and on an export row.
pub const TASK_DEPENDS_ON: &[FieldDoc] = &[f(
    "depends_on",
    "array",
    "The short ids this task waits on.",
)];

/// The reverse edge: what this task is holding back.
pub const TASK_BLOCKS: &[FieldDoc] = &[f(
    "blocks",
    "array",
    "The short ids this task is holding back — the reverse edge of `depends_on`.",
)];

/// D170: the occurrence a recurrence spawned this task from.
pub const TASK_SPAWNED_FROM: &[FieldDoc] = &[n(
    "spawned_from",
    "integer",
    "The short id of the task whose completion spawned this one (a recurrence, D170); null on any other task.",
)];

/// D236: the live claim on a task.
pub const TASK_CLAIM: &[FieldDoc] = &[
    n(
        "claimed_by",
        "string",
        "Who holds a live claim on this task (D236): the holder's actor key, `user` for a shell. Null when nobody does, or the lease has expired.",
    ),
    n(
        "claim_expires",
        "string",
        "When that claim's lease runs out (UTC); null with `claimed_by`. Liveness is read against the clock, so an expired lease is simply null here.",
    ),
];

/// D165: the notes the card quotes, read apart from the annotation page, and
/// the pin completion wrote.
pub const TASK_CARD_NOTES: &[FieldDoc] = &[
    n("delivered_annotation_id", "string", "The note `task.done` pinned as the delivery note — the newest one at the instant of completion — or null. `task.reopen` clears it (D165)."),
    n("first_annotation", "object", "The oldest note, whatever page `annotations_limit`/`annotations_offset` asked for — the card's Description — or null when there is none (D165)."),
    n("delivered_annotation", "object", "The pinned delivery note — on a closed task with no pin, the newest note — or null on an open task, or when the pinned note was removed (D165)."),
];

/// #150's optional breakdown, present only under `explain: true`.
pub const TASK_URGENCY_BREAKDOWN: &[FieldDoc] = &[o(
    "urgency_breakdown",
    "object",
    "The terms `urgency` sums — present only when `explain: true` asked for them.",
)];

/// The open prerequisites `blocked` is blocked on, named rather than counted.
pub const TASK_UNMET_BLOCKERS: &[FieldDoc] = &[f(
    "unmet_blockers",
    "array",
    "The open prerequisites, named — what `blocked: true` is blocked ON.",
)];

/// The terms `urgency` sums (D1).
pub const URGENCY_BREAKDOWN_ROW: &[FieldDoc] = &[
    f("priority", "number", "The priority term."),
    f("due_proximity", "number", "The due-date term."),
    f("age", "number", "The age term."),
    f("total", "number", "The sum — the same number as the row's `urgency`, so nobody has to recompute the rounding."),
];

/// One blocking task: the short id and the title, the vocabulary `task.get` and `task.done` share.
pub const BLOCKER_ROW: &[FieldDoc] = &[
    f("short_id", "integer", "The blocking task's short id."),
    f(
        "title",
        "string",
        "The blocking task's title, so a refusal can be read without a second call.",
    ),
];

/// The shape of each method documented here.
pub(super) const SHAPES: &[MethodShape] = &[(
    "task.get",
    &[
        ("result", TASK_CARD_NOTES),
        ("result", TASK_BUDGET_GAUGE),
        ("result", TASK_CHECKS),
        ("result", TASK_GIT_REFS),
        ("result", TASK_CORE),
        ("result", TASK_LIVE_TIME),
        ("result", TASK_DEPENDS_ON),
        ("result", TASK_ANNOTATIONS),
        ("result", TASK_BLOCKS),
        ("result", TASK_SPAWNED_FROM),
        ("result", TASK_CLAIM),
        ("result", ANNOTATION_PAGING),
        ("result", TASK_ANNOTATIONS_REMOVED),
        ("result", TASK_TOKENS),
        ("result", TASK_BLOCKED),
        ("result", TASK_STATUS_FLAG),
        ("result", TASK_URGENCY_BREAKDOWN),
        ("result", TASK_UNMET_BLOCKERS),
        ("result.checks[]", TASK_CHECK),
        ("result.git_refs[]", GIT_REF_ROW),
        ("result.annotations[]", ANNOTATION_ROW),
        ("result.annotations[]", ANNOTATION_CAP),
        ("result.first_annotation", ANNOTATION_ROW),
        ("result.first_annotation", ANNOTATION_CAP),
        ("result.delivered_annotation", ANNOTATION_ROW),
        ("result.delivered_annotation", ANNOTATION_CAP),
        ("result.annotations_removed[]", TOMBSTONE_ROW),
        ("result.tokens[]", MEASUREMENT_ROW),
        ("result.urgency_breakdown", URGENCY_BREAKDOWN_ROW),
        ("result.unmet_blockers[]", BLOCKER_ROW),
    ],
)];
