//! `project.*`: the frozen answers.

use crate::case::{case, Case};
use crate::vocabulary::{nul, req, req_of, Field, Shape, Ty};
use serde_json::json;

const PROJECT_LIST_ROW: &[Field] = &[
    req("id", Ty::Str),
    req("name", Ty::Str),
    nul("description", Ty::Str),
    req("archived", Ty::Bool),
    req("default", Ty::Bool),
];

const R_PROJECT_CREATE: Shape = &[&[
    req("id", Ty::Str),
    req("name", Ty::Str),
    req("default", Ty::Bool),
    // Always present, null only in a store with no default at all. §4 makes
    // this the key by which a caller who did NOT claim the default still learns
    // where a bare `task.add` will go.
    nul("current_default", Ty::Str),
]];
const R_PROJECT_LIST: Shape = &[&[
    req("count", Ty::Int),
    // D325, additive: the page every other list has.
    req("total", Ty::Int),
    nul("next_offset", Ty::Int),
    // Whether the STORE has ever held a task, regardless of this call's
    // `include_archived` — the fact that tells a fresh store apart from one
    // whose projects are simply all archived (#233).
    req("store_empty", Ty::Bool),
    req_of("projects", Ty::Array, &[PROJECT_LIST_ROW]),
]];
const R_PROJECT_USE: Shape = &[&[
    req("name", Ty::Str),
    req("default", Ty::Bool),
    nul("previous", Ty::Str),
]];
const R_PROJECT_ARCHIVE: Shape = &[&[
    req("name", Ty::Str),
    req("archived", Ty::Bool),
    req("default_cleared", Ty::Bool),
    // D89: the open work this archive leaves behind, counted in the same
    // transaction as the archive itself — never omitted, so a caller cannot
    // mistake "this build does not report it" for "nothing was left".
    req("open_tasks", Ty::Int),
    req("open_overdue", Ty::Int),
]];
const R_PROJECT_UNARCHIVE: Shape = &[&[
    req("name", Ty::Str),
    req("archived", Ty::Bool),
    req("open_tasks", Ty::Int),
]];

pub(super) const CASES: &[Case] = &[
    case(
        "project.create",
        "the first create claims the default",
        |_| json!({ "name": "work", "description": "the day job" }),
        R_PROJECT_CREATE,
    ),
    case(
        "project.list",
        "one live project",
        |e| {
            e.project_create(&json!({ "name": "work", "description": "the day job" }))
                .expect("create");
            json!({ "include_archived": false })
        },
        R_PROJECT_LIST,
    ),
    case(
        "project.use",
        "moving the default off the project that claimed it",
        |e| {
            e.project_create(&json!({ "name": "work" }))
                .expect("create");
            e.project_create(&json!({ "name": "home" }))
                .expect("create");
            json!({ "name": "home" })
        },
        R_PROJECT_USE,
    ),
    case(
        "project.archive",
        "archiving the default clears it (D22)",
        |e| {
            e.project_create(&json!({ "name": "work" }))
                .expect("create");
            json!({ "name": "work" })
        },
        R_PROJECT_ARCHIVE,
    ),
    case(
        "project.unarchive",
        "an archived project comes back (D215)",
        |e| {
            e.project_create(&json!({ "name": "work" }))
                .expect("create");
            e.project_archive(&json!({ "name": "work" }))
                .expect("archive");
            json!({ "name": "work" })
        },
        R_PROJECT_UNARCHIVE,
    ),
];
