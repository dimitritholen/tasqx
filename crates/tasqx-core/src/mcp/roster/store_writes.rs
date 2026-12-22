//! The published tools that write to the rest of the store, memory, notes and
//! projects, and the one that removes for good.

use super::{act, action, Arg, Facade, Select, UNLISTED_REPLACE};

pub(super) const MEMORY: Facade = Facade {
    name: "tasqx_memory",
    // D156
    description: "Write memory. `add` records a doc, the ruling first and the why \
        under it; `standing: true` is read by every session of its scope. \
        `update` edits one in place. Removing is `tasqx_remove`.",
    select: action(None),
    routes: &[
        act("add", "tasqx_add_memory", &[]),
        act(
            "update",
            "tasqx_update_memory",
            &[Arg::EmptyClears("project")],
        ),
    ],
    props: &[
        ("id", "The doc UUID."),
        (
            "expected_rev",
            "Guard; the server supplies the doc's `rev` when omitted.",
        ),
        (
            "project",
            "Project scope; never defaulted. On `update`, \"\" clears it.",
        ),
        // D174
        ("source", "Where it came from; one doc per source."),
        // D156
        ("standing", "A ruling every session of its scope reads."),
        // D305
        (
            "replace_body",
            "true: allow a body shorter than the stored one.",
        ),
    ],
    extra: &[],
    claim: false,
    core: true,
};

pub(super) const NOTE: Facade = Facade {
    name: "tasqx_note",
    // D241
    description: "Quick-capture notes. `add` captures a body; `update` edits \
        one (never write back a body a list cut); `promote` files it as a task or a \
        memory doc in one transaction and archives it. Reading is `tasqx_browse`; \
        removing is `tasqx_remove`.",
    select: action(None),
    routes: &[
        act("add", "tasqx_add_note", &[]),
        act("update", "tasqx_update_note", &[UNLISTED_REPLACE]),
        act("promote", "tasqx_promote_note", &[]),
    ],
    props: &[
        ("id", "The note's uuid or short id."),
        ("title", "`promote`: defaults to the body's first line."),
    ],
    extra: &[],
    claim: false,
    core: false,
};

pub(super) const PROJECT: Facade = Facade {
    name: "tasqx_project",
    description: "Create a project. It becomes the default only when none is set; `current_default` says which is.",
    select: action(Some("create")),
    routes: &[act("create", "tasqx_create_project", &[])],
    props: &[],
    extra: &[],
    claim: false,
    core: false,
};

pub(super) const REMOVE: Facade = Facade {
    name: "tasqx_remove",
    // D113
    description: "Delete one thing, permanently: a `memory` doc, a `note`, an \
        `annotation` (its body is scrubbed), a `check`, a `dependency` edge, or \
        `tag`s from a task. `undo` restores only a `tag` or a `dependency`. `ref` names the task for the last four; `id` names the thing.",
    select: Select::Key {
        key: "object",
        default: None,
    },
    routes: &[
        act("memory", "tasqx_remove_memory", &[]),
        act("note", "tasqx_remove_note", &[]),
        act(
            "annotation",
            "tasqx_remove_annotation",
            &[Arg::StableId("id", "annotation_id", &["annotation_id"])],
        ),
        act(
            "check",
            "tasqx_remove_check",
            &[Arg::StableId("id", "check_id", &["position", "check_id"])],
        ),
        act(
            "dependency",
            "tasqx_remove_dependency",
            &[Arg::Rename("id", "depends_on")],
        ),
        act("tag", "tasqx_untag_task", &[]),
    ],
    props: &[
        (
            "id",
            "A doc, note, annotation or check id (never a position, so a retry is \
             safe), or the prerequisite task.",
        ),
        ("tags", "Tags to take off; all must be on the task."),
    ],
    extra: &[],
    claim: false,
    core: false,
};
