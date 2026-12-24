//! The params of what hangs off a task: tags, notes, checks, token counts,
//! dependencies, and the links and graph that connect it.

use super::{Row, REV};

pub(super) const ROWS: &[Row] = &[
    ("tag.add", &["ref", "tags"], false),
    ("tag.remove", &["ref", "tags"], false),
    ("annotation.add", &["ref", "body", REV], false),
    // D138: acceptance criteria. `ref` + a child id, the shape D113 settled
    // for annotations and for the same reason — naming it `check_id` says
    // which child row a `ref`-scoped call means.
    ("check.add", &["ref", "body"], false),
    // #624: `position` (1-based, the order `task.get` lists them) is the
    // alternative to `check_id`; exactly one of the two.
    (
        "check.set",
        &[
            "ref", "check_id", "position", "state", "evidence",
            // #639: the card panel's writes take `task.modify`'s guard.
            REV,
        ],
        false,
    ),
    ("check.remove", &["ref", "check_id", "position", REV], false),
    // D113: `id` alone would collide with every other method's `id`-shaped
    // reads this table already has (`memory.get`, `memory.remove`) — naming it
    // `annotation_id` says which child row a `ref`-scoped call means.
    ("annotation.remove", &["ref", "annotation_id", REV], false),
    // D211: `to` is the task ref the note goes to; `ref` is the task it is on.
    ("annotation.move", &["ref", "annotation_id", "to"], false),
    // D165: `expected_rev` is the TASK's rev — annotations carry none of
    // their own, and every write to a note already bumps the task's.
    (
        "annotation.update",
        &["ref", "annotation_id", "body", REV],
        false,
    ),
    (
        "token.add",
        &[
            "ref",
            "tool",
            "source",
            "model",
            "input_tokens",
            "output_tokens",
            "cache_read_tokens",
            "cache_creation_tokens",
            "total_tokens",
            "confidence",
            "idempotency_key",
            "actor",
            "correct",
        ],
        false,
    ),
    // The corrective half of `token.add` (#210): a measurement is deleted by
    // its own globally-unique id, so there is no `ref` to name.
    ("token.remove", &["measurement_id"], false),
    ("dependency.add", &["ref", "depends_on", REV], false),
    ("dependency.remove", &["ref", "depends_on", REV], false),
    // D160's explicit graph edges. `from`/`to` are NODE references, not task
    // refs — a link spans tasks, memory docs, annotations and projects — which
    // is why they are not spelled `ref`/`depends_on` like the pair above.
    (
        "link.add",
        &["from", "to", "relation", "metadata", REV],
        false,
    ),
    // By the link's own id, so there is no `ref` to name: the endpoints plus
    // the relation would identify it too, and naming three things where one
    // will do is three chances to name the wrong edge (`token.remove`'s shape).
    ("link.remove", &["id"], false),
    ("link.list", &["ref", "relation", "limit", "offset"], false),
    // D160's projection over everything above. `root` is a node reference like
    // a link's endpoints; the rest bound the walk (`depth`, `max_nodes`,
    // `max_edges`), narrow it (`node_types`, `relation_types`, `project`,
    // `status`, `tags`, the two dates) or widen it (`include_inferred`).
    (
        "graph.query",
        &[
            "root",
            "select",
            "depth",
            "node_types",
            "relation_types",
            "project",
            "status",
            "tags",
            "modified_after",
            "modified_before",
            "include_inferred",
            "max_nodes",
            "max_edges",
        ],
        false,
    ),
];
