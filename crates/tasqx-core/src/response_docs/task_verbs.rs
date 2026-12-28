//! What the verbs that change one task answer: claims, the clock, completion,
//! edits and tags.

use super::task_row::BLOCKER_ROW;
use super::{f, n, o, FieldDoc, MethodShape};

/// `task.claim`'s result (D236).
pub const R_TASK_CLAIM: &[FieldDoc] = &[
    f(
        "short_id",
        "integer",
        "The task's short id — the small number every `ref` accepts and the CLI prints.",
    ),
    f("title", "string", "The task's title, verbatim."),
    f(
        "op",
        "string",
        "`claim`, `renew` (the holder claimed again) or `takeover` (another holder's lease had expired) — the event it wrote.",
    ),
    f("claimed_by", "string", "The holder: the call's `actor`, else `user`."),
    f("claim_expires", "string", "When the lease runs out (UTC)."),
    f("_rev", "integer", "The task's revision counter after the claim."),
];

/// `task.release`'s result (D236).
pub const R_TASK_RELEASE: &[FieldDoc] = &[
    f(
        "short_id",
        "integer",
        "The task's short id — the small number every `ref` accepts and the CLI prints.",
    ),
    f("title", "string", "The task's title, verbatim."),
    f("released_by", "string", "The holder that gave the claim up — with `force`, the caller that took it from another holder."),
    f(
        "forced",
        "boolean",
        "True when `force` released a claim someone else held; the `release` event says so too.",
    ),
    f(
        "_rev",
        "integer",
        "The task's revision counter after the release.",
    ),
];

/// `task.start`'s result.
pub const R_TASK_START: &[FieldDoc] = &[
    f("id", "string", "The task's uuid."),
    f("status", "string", "`active` once the clock is running."),
    n("interval_started", "string", "When the running interval opened. On the idempotent re-start of a task already running, that interval's existing start. Null only if an active row has lost its start, which no tasqx write produces."),
    f("short_id", "integer", "The task's short id — the small number every `ref` accepts and the CLI prints."),
    f("title", "string", "The task's title, verbatim."),
    f("already_running", "boolean", "True when the call opened no new interval because the timer was already on."),
    f("auto_stopped", "array", "Whatever D6's single-active rule stopped to make room. Empty unless `keep` was omitted and something else was running."),
];

/// One task D6's single-active rule stopped to make room.
pub(crate) const AUTO_STOPPED_ROW: &[FieldDoc] = &[
    f("id", "string", "The stopped task's uuid."),
    f("short_id", "integer", "The stopped task's short id."),
    f(
        "tracked",
        "string",
        "That task's running total after the stop.",
    ),
];

/// `task.stop`'s result.
pub const R_TASK_STOP: &[FieldDoc] = &[
    f("status", "string", "The status the task fell back to."),
    f(
        "interval",
        "string",
        "The interval just closed, as an ISO duration.",
    ),
    f(
        "tracked",
        "string",
        "The running total after the stop — the same word `task.get` uses.",
    ),
    f(
        "short_id",
        "integer",
        "The task's short id — the small number every `ref` accepts and the CLI prints.",
    ),
    f("title", "string", "The task's title, verbatim."),
];

/// `task.adjust_tracked`'s result (D166).
pub const R_TASK_ADJUST_TRACKED: &[FieldDoc] = &[
    f(
        "short_id",
        "integer",
        "The task's short id — the small number every `ref` accepts and the CLI prints.",
    ),
    f("title", "string", "The task's title, verbatim."),
    f(
        "delta",
        "string",
        "The correction this call applied, as a signed ISO duration.",
    ),
    f(
        "tracked",
        "string",
        "The total after it — the same word `task.get` uses.",
    ),
    f(
        "tracked_adjustment",
        "string",
        "The net of every correction on the task, this one included.",
    ),
    f(
        "_rev",
        "integer",
        "The task's revision after the correction.",
    ),
];

/// `task.done`'s result.
pub const R_TASK_DONE: &[FieldDoc] = &[
    f(
        "status",
        "string",
        "`done` — the status the task is now in.",
    ),
    f(
        "completed",
        "string",
        "The instant recorded as the completion.",
    ),
    f(
        "unblocked",
        "array",
        "The short ids this completion released.",
    ),
    o(
        "spawned",
        "object",
        "The next instance, present only when the completed task carried a recurrence rule (D2) and no task already holds that next slot, as after a reopen and a second completion (D191).",
    ),
    o(
        "tokens_hint",
        "string",
        "Present only when the completion self-reported no token counts — the nudge, not an error.",
    ),
    f(
        "short_id",
        "integer",
        "The task's short id — the small number every `ref` accepts and the CLI prints.",
    ),
    f("title", "string", "The task's title, verbatim."),
    f("tracked", "string", "Time on the clock when it closed."),
    n(
        "estimate",
        "string",
        "What it was estimated at, or null — beside `tracked`, the calibration in one line.",
    ),
    o(
        "forced",
        "boolean",
        "Present and true only on a completion that overrode still-open blockers (D150).",
    ),
    o(
        "blocked_by",
        "array",
        "The blockers that override left open. Present only beside `forced`.",
    ),
];

/// `task.modify`'s result.
pub const R_TASK_MODIFY: &[FieldDoc] = &[
    f("short_id", "integer", "The task's short id — the small number every `ref` accepts and the CLI prints."),
    f("_rev", "integer", "The task's revision counter. The methods that change the task or its tags, notes, checks and dependencies bump it; `token.add`, `token.remove` and `reminder.fire` leave it alone. Send it back as `expected_rev` to make a change conditional."),
    f("set", "object", "The RESOLVED value stored for each field this call named — `due: \"friday\"` comes back as its instant."),
    o("previous_title", "string", "Present only when `set` named `title`: the title it replaced."),
    o("warnings", "array", "Present only when `set.title` carries CLI inline sugar, stored verbatim: one line naming those words, as on `task.add`."),
];

/// `task.cancel`'s result.
pub const R_TASK_CANCEL: &[FieldDoc] = &[
    f(
        "short_id",
        "integer",
        "The task's short id — the small number every `ref` accepts and the CLI prints.",
    ),
    f("status", "string", "`cancelled`."),
    f(
        "unblocked",
        "array",
        "The short ids the cancellation released — a cancelled blocker stops blocking (D114).",
    ),
];

/// `task.reopen`'s result.
pub const R_TASK_REOPEN: &[FieldDoc] = &[
    f(
        "short_id",
        "integer",
        "The task's short id — the small number every `ref` accepts and the CLI prints.",
    ),
    f("status", "string", "The status the task went back to."),
    f(
        "blocked",
        "array",
        "The open dependents this reopen put back into `blocked` — the mirror of `unblocked`.",
    ),
];

/// `tag.add`'s result.
pub const R_TAG_ADD: &[FieldDoc] = &[
    f(
        "short_id",
        "integer",
        "The task's short id — the small number every `ref` accepts and the CLI prints.",
    ),
    f("tags", "array", "Every tag on the task after the call."),
];

/// `tag.remove`'s result.
pub const R_TAG_REMOVE: &[FieldDoc] = &[
    f("short_id", "integer", "The task's short id — the small number every `ref` accepts and the CLI prints."),
    f("tags", "array", "The tags left on the task."),
    f("removed", "array", "The tags this call took off. A tag the task does not have is `not_found` and removes nothing."),
];

/// `task.bulk`'s result (D393).
pub const R_TASK_BULK: &[FieldDoc] = &[
    f("count", "integer", "How many tasks were changed, each counted once."),
    f("dry_run", "boolean", "True when the work was done and none of it kept."),
    f("tasks", "array", "The tasks in the order they were changed: first those that wait on no other task in the call, then those that wait only on earlier ones, and so on. Within such a group they stand as given."),
];

/// One task of `task.bulk` (D393).
pub(crate) const BULK_ROW: &[FieldDoc] = &[
    f("short_id", "integer", "The task's short id."),
    f("title", "string", "Its title afterwards."),
    f("_rev", "integer", "Its revision after the last of the changes."),
    f("results", "array", "What each entry of `changes` answered for this task, in that order: the result of that method, `task.done` without its hints."),
];

/// The shape of each method documented here.
pub(super) const SHAPES: &[MethodShape] = &[
    (
        "task.start",
        &[
            ("result", R_TASK_START),
            ("result.auto_stopped[]", AUTO_STOPPED_ROW),
        ],
    ),
    ("task.stop", &[("result", R_TASK_STOP)]),
    ("task.claim", &[("result", R_TASK_CLAIM)]),
    ("task.release", &[("result", R_TASK_RELEASE)]),
    ("task.adjust_tracked", &[("result", R_TASK_ADJUST_TRACKED)]),
    (
        "task.done",
        &[
            ("result", R_TASK_DONE),
            ("result.blocked_by[]", BLOCKER_ROW),
        ],
    ),
    ("task.modify", &[("result", R_TASK_MODIFY)]),
    ("task.cancel", &[("result", R_TASK_CANCEL)]),
    (
        "task.bulk",
        &[("result", R_TASK_BULK), ("result.tasks[]", BULK_ROW)],
    ),
    ("task.reopen", &[("result", R_TASK_REOPEN)]),
    ("tag.add", &[("result", R_TAG_ADD)]),
    ("tag.remove", &[("result", R_TAG_REMOVE)]),
];
