//! The event log, reminders, and what the store says about itself.

use super::{f, n, o, FieldDoc, MethodShape};

/// One row of the append-only audit log.
pub const EVENT_ROW: &[FieldDoc] = &[
    f("id", "string", "The event's uuid."),
    f("entity", "string", "What kind of thing it happened to: `task`, `project`, `doc`, `link` or `note`."),
    f("entity_id", "string", "That thing's uuid."),
    f("op", "string", "What happened: `add`, `done`, `start`, `stop`, `tag.remove`, …"),
    n("payload", "object", "The op's own vocabulary. Null only for a row whose payload will not parse — a corrupt store."),
    f("ts", "string", "When it happened."),
    n("actor", "string", "Who did it, when the caller said, or null."),
];

/// What `event.list` adds to a row, and an export does not.
pub const EVENT_OF_STEP: &[FieldDoc] = &[n(
    "step",
    "integer",
    "The step it is part of, as `event.revert` takes it. Null for what a sync, an import, the \
     daemon by itself or a tasqx from before the steps wrote.",
)];

/// What `event.list {statuses: true}` adds to a row.
pub const EVENT_STATUSES: &[FieldDoc] = &[
    o(
        "status_before",
        "string",
        "With `statuses`: the status the event found its task in, where it says one.",
    ),
    o(
        "status_after",
        "string",
        "With `statuses`: the status it left its task in, where it set one.",
    ),
];

/// `event.list`'s result.
pub const R_EVENT_LIST: &[FieldDoc] = &[
    f("count", "integer", "How many events came back."),
    f(
        "events",
        "array",
        "The events, newest first for everything this engine wrote — `id` is a \
         UUIDv7, time-ordered — but a row brought in by `store.import` keeps its \
         document's id and can sort anywhere.",
    ),
];

/// `event.revert`'s result.
pub const R_EVENT_REVERT: &[FieldDoc] = &[
    f("step", "integer", "The step that was undone, as `event.steps` numbers it."),
    f("changes", "array", "Every change of the step, the one written last first, each as `{reverted, short_id, title, restored, _rev}`. The fields beside it repeat the first."),
    f("passed_over", "integer", "How many changes without a step came after this one and stay: a sync, an import or an older tasqx made them. 0 when you named the `step`."),
    f("reverted", "object", "The event that was undone."),
    f("short_id", "integer", "The task's short id — the small number every `ref` accepts and the CLI prints."),
    f("title", "string", "The title of the task the undo touched."),
    f("restored", "object", "What the inverse put back — per-op: `done` and `cancel` answer `{status, tracked?, interval_started?, checks?, removed_spawn?}`, `modify` answers `{fields}` (each restored column and its value), `tag.add` answers `{removed}`, `annotation.add` answers `{annotation, annotation_id, removed}`: the text of the note, which is removed."),
    f("_rev", "integer", "The task's revision counter. The methods that change the task or its tags, notes, checks and dependencies bump it; `token.add`, `token.remove` and `reminder.fire` leave it alone. Send it back as `expected_rev` to make a change conditional."),
];

/// `event.redo`'s result.
pub const R_EVENT_REDO: &[FieldDoc] = &[
    f("step", "integer", "The new step, which `event.revert` takes back."),
    f("redone", "integer", "The step that was done again."),
    f("undo", "integer", "The step that had undone it."),
    f("op", "string", "The operation of the change that was written last in the redone step."),
    f("tasks", "array", "The tasks it wrote to, as `{id, short_id, title}`."),
    f("events", "array", "What it wrote, in that order, as `event.list` gives them. A redone `add` is a `reopen`: its undo had cancelled the task."),
];

/// `event.steps`'s result.
pub const R_EVENT_STEPS: &[FieldDoc] = &[
    f("count", "integer", "How many steps came back."),
    n("next", "integer", "The step that `event.revert` starts at when you name none: your newest that is not undone and is no undo. Null when you have none left. It can be older than this page."),
    n("redo", "integer", "The step that `event.redo` brings back now, or null when there is none or it would refuse."),
    f("steps", "array", "The steps, newest first."),
];

/// One row of `event.steps`.
pub const EVENT_STEP: &[FieldDoc] = &[
    f("step", "integer", "The step's number. It counts up in this store and means nothing in another."),
    f("ts", "string", "When its last event was written."),
    f("actor", "string", "`user` for the person, on the CLI, the TUI, the desktop app or the board; an MCP agent is `mcp:` with the name it gave, or with its client's name and its connection's id."),
    f("state", "string", "What `event.revert` with this `step` does now: `undoable`, when it takes the whole step back; `refused`, when it does not and `why` says why; `undone`, when it did already; `undo`, when the step is an undo itself, which is not undone; `redoable`, when it is the undo that `event.redo` takes next."),
    n("why", "string", "Why a `refused` step does not go back: the change in it that has no undo, with the command that does where one exists, or the later step that changed the same. On your newest `undo`, why `event.redo` would refuse it. Null everywhere else."),
    f("tasks", "array", "The tasks it wrote to, as `{id, short_id, title}`."),
    f("events", "array", "Its events in the order they were written, as `event.list` gives them."),
];

/// The event an undo reversed.
pub(crate) const REVERTED_EVENT: &[FieldDoc] = &[
    f("event", "string", "The undone event's id."),
    f(
        "op",
        "string",
        "Its op — undo names what it undid instead of answering ok.",
    ),
    f("ts", "string", "When the undone event happened."),
];

/// `reminder.fire`'s result.
pub const R_REMINDER_FIRE: &[FieldDoc] = &[
    f(
        "fired",
        "boolean",
        "Whether this call fired the reminder. False on a repeat — the method is idempotent.",
    ),
    f(
        "short_id",
        "integer",
        "The task's short id — the small number every `ref` accepts and the CLI prints.",
    ),
    f(
        "at",
        "string",
        "The instant the reminder is recorded against.",
    ),
];

/// `core.capabilities`'s result.
pub const R_CORE_CAPABILITIES: &[FieldDoc] = &[
    f("api", "string", "The API major version this build speaks."),
    f("methods", "array", "Every method name it dispatches."),
    f("params", "object", "The accepted params key set, per method — a key outside it is refused, never ignored (D33)."),
    f("features", "array", "The optional features this build carries."),
    f("urgency_full", "number", "The urgency at which a gauge is full and a task counts as urgent; half of it is the middle band (D369)."),
    n("default_project", "string", "The store's default project, or null."),
    n("store", "string", "The store file this engine answers from (D74) — the caller's own in-process, the daemon's over a socket. Null in memory."),
    n("store_id", "string", "A random id made with the store and kept in it: an import gets its own, a copy of the file keeps it, so a store is told by this and `store` together (D336). Null for an older store until it is opened while it can be written."),
];

/// `otlp.status`'s result.
pub const R_OTLP_STATUS: &[FieldDoc] = &[
    f("received", "integer", "Samples still inside the 30-day retention window."),
    f("attributed", "integer", "How many of them turned into a measurement."),
    f("orphaned", "integer", "How many matched no task's window."),
    n("last_seen", "string", "The newest sample's timestamp; null on an empty buffer — a misconfigured exporter told apart from a quiet one."),
];

/// The shape of each method documented here.
pub(super) const SHAPES: &[MethodShape] = &[
    (
        "event.list",
        &[
            ("result", R_EVENT_LIST),
            ("result.events[]", EVENT_ROW),
            ("result.events[]", EVENT_OF_STEP),
            ("result.events[]", EVENT_STATUSES),
        ],
    ),
    (
        "event.revert",
        &[
            ("result", R_EVENT_REVERT),
            ("result.reverted", REVERTED_EVENT),
        ],
    ),
    (
        "event.redo",
        &[("result", R_EVENT_REDO), ("result.events[]", EVENT_ROW)],
    ),
    (
        "event.steps",
        &[
            ("result", R_EVENT_STEPS),
            ("result.steps[]", EVENT_STEP),
            ("result.steps[].events[]", EVENT_ROW),
        ],
    ),
    ("reminder.fire", &[("result", R_REMINDER_FIRE)]),
    ("core.capabilities", &[("result", R_CORE_CAPABILITIES)]),
    ("otlp.status", &[("result", R_OTLP_STATUS)]),
];
