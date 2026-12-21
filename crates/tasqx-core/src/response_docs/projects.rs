//! What the `project.*` methods answer, and a project as an export carries it.

use super::{f, n, FieldDoc, MethodShape};

/// `project.create`'s result.
pub const R_PROJECT_CREATE: &[FieldDoc] = &[
    f("id", "string", "The new project's uuid."),
    f("name", "string", "The project's name, as stored."),
    f("default", "boolean", "Whether this create claimed the default project — true only when the store had none."),
    n("current_default", "string", "The default project after the call, whichever it is. Null only in a store with no default at all."),
];

/// `project.list`'s result.
pub const R_PROJECT_LIST: &[FieldDoc] = &[
    f("count", "integer", "How many projects came back in this page."),
    f("total", "integer", "How many projects there are in all, `limit` and `offset` aside; archived ones only with `include_archived`."),
    n("next_offset", "integer", "The `offset` that reads the next page; null on the last one, and for `limit: 0` (D325)."),
    f("store_empty", "boolean", "Whether the store has ever held a task at all — how \"nothing yet\" is told apart from \"nothing matched\"."),
    f("projects", "array", "One row per project, sorted by name."),
];

/// One project as `project.list` lists it.
pub const PROJECT_LIST_ROW: &[FieldDoc] = &[
    f("id", "string", "The project's uuid."),
    f("name", "string", "The project's name — the value `project:` filters on and `task.add` takes."),
    n("description", "string", "The project's description, or null."),
    f("archived", "boolean", "Whether the project is archived. Archived projects are omitted unless `include_archived` asked for them."),
    f("default", "boolean", "Whether this is the project a bare `task.add` lands in."),
];

/// `project.use`'s result.
pub const R_PROJECT_USE: &[FieldDoc] = &[
    f("name", "string", "The project that is now the default."),
    f(
        "default",
        "boolean",
        "Always true on success — the call's whole effect, echoed.",
    ),
    n(
        "previous",
        "string",
        "The project that was the default before, or null if there was none.",
    ),
];

/// `project.archive`'s result.
pub const R_PROJECT_ARCHIVE: &[FieldDoc] = &[
    f("name", "string", "The project that was archived."),
    f("archived", "boolean", "Always true on success."),
    f(
        "default_cleared",
        "boolean",
        "Whether archiving it also cleared the store's default project (D22).",
    ),
    f(
        "open_tasks",
        "integer",
        "How much open work the archive left behind, counted in the same transaction (D89).",
    ),
    f(
        "open_overdue",
        "integer",
        "How many of those open tasks are past their due date.",
    ),
];

/// `project.unarchive`'s result.
pub const R_PROJECT_UNARCHIVE: &[FieldDoc] = &[
    f(
        "name",
        "string",
        "The project that was put back into rotation.",
    ),
    f("archived", "boolean", "Always false on success."),
    f(
        "open_tasks",
        "integer",
        "How much open work it holds, so the line can say what just came back into `next` (D215).",
    ),
];

/// The exported project record (D37).
pub const PROJECT_EXPORT_ROW: &[FieldDoc] = &[
    f("id", "string", "The project's uuid."),
    f(
        "name",
        "string",
        "Its name — what a task's `project` names.",
    ),
    n("description", "string", "Its description, or null."),
    f("archived", "boolean", "Whether it is archived."),
    f("created", "string", "When it was created."),
];

/// The shape of each method documented here.
pub(super) const SHAPES: &[MethodShape] = &[
    ("project.create", &[("result", R_PROJECT_CREATE)]),
    (
        "project.list",
        &[
            ("result", R_PROJECT_LIST),
            ("result.projects[]", PROJECT_LIST_ROW),
        ],
    ),
    ("project.use", &[("result", R_PROJECT_USE)]),
    ("project.archive", &[("result", R_PROJECT_ARCHIVE)]),
    ("project.unarchive", &[("result", R_PROJECT_UNARCHIVE)]),
];
