//! The edges between things: dependencies, links and the graph.

use super::{f, n, FieldDoc, MethodShape};

/// `dependency.add`'s result.
pub const R_DEPENDENCY_ADD: &[FieldDoc] = &[
    f(
        "short_id",
        "integer",
        "The task's short id — the small number every `ref` accepts and the CLI prints.",
    ),
    f(
        "depends_on",
        "array",
        "Every short id this task now waits on.",
    ),
    f(
        "blocked",
        "boolean",
        "Whether the task is blocked after the call.",
    ),
    f(
        "inserted",
        "boolean",
        "False when the edge was already there — a re-run told apart from a new edge.",
    ),
];

/// `dependency.remove`'s result.
pub(crate) const R_DEPENDENCY_REMOVE: &[FieldDoc] = &[
    f(
        "short_id",
        "integer",
        "The task's short id — the small number every `ref` accepts and the CLI prints.",
    ),
    f(
        "depends_on",
        "array",
        "Every short id this task still waits on.",
    ),
    f(
        "blocked",
        "boolean",
        "Whether the task is still blocked — whether it is actionable now.",
    ),
];

/// One explicit link, as `link.list` pages it (D160).
///
/// The endpoints are ids and not objects: a link spans four kinds of node, and
/// embedding each end's row would make one list answer with four shapes.
/// `graph.query` is where a node's label and summary come from.
pub const LINK_ROW: &[FieldDoc] = &[
    f("id", "string", "The link's uuid — what `link.remove` takes."),
    f("from", "string", "The node the link starts at, as `<type>:<uuid>`: `task:`, `memory:`, `annotation:` or `project:`."),
    f("to", "string", "The node the link points at, spelled the same way."),
    f("relation", "string", "What the link asserts: `references`, `supersedes`, `implements_decision`, `derived_from`, `contradicts`, `duplicates` (D238) or `pins` (D246)."),
    n("metadata", "object", "The caller's own object, stored verbatim and never interpreted, or null."),
    f("created_at", "string", "When the link was written. Named `created_at` because `link.add` answers with a boolean `created` beside it."),
];

/// `link.add`'s result: the link, plus whether this call is what created it.
pub const R_LINK_ADD: &[FieldDoc] = &[
    f("id", "string", "The link's uuid. On a duplicate this is the id the first call minted, not a new one."),
    f("from", "string", "The node the link starts at, as `<type>:<uuid>` — the resolved form of whatever reference was sent."),
    f("to", "string", "The node the link points at, spelled the same way."),
    f("relation", "string", "The relation as stored, one of the five D160 fixes."),
    n("metadata", "object", "The metadata this link carries, or null. On a duplicate it is what the FIRST call stored — a repeat never overwrites."),
    f("created_at", "string", "When the link was written."),
    f("created", "boolean", "False when the link was already there, so a re-run is told apart from a new edge. Adding the same from/to/relation twice is idempotent, never an error."),
];

/// `link.remove`'s result.
pub const R_LINK_REMOVE: &[FieldDoc] = &[
    f("id", "string", "The link that is gone."),
    f(
        "removed",
        "boolean",
        "Always true on success. Removing a link that is not there is `not_found`, not a no-op.",
    ),
];

/// `link.list`'s result — the same paging shape as `task.list` (D70).
pub const R_LINK_LIST: &[FieldDoc] = &[
    f("count", "integer", "How many links came back in this page."),
    f("total", "integer", "How many matched before `limit` and `offset` cut the page."),
    n("next_offset", "integer", "The offset that keeps walking, or null once nothing is left."),
    f("links", "array", "The links themselves, newest first. A `ref` matches EITHER endpoint, so a node's neighbourhood is one call."),
];

/// One node of a `graph.query` projection (D160).
///
/// `short_id` and `task` are null on the kinds of node that do not have one
/// rather than absent: a key that appears and disappears by node type makes a
/// renderer branch on presence four ways to lay out one table, and "this node
/// has no short id" is exactly what null says.
pub const GRAPH_NODE: &[FieldDoc] = &[
    f("id", "string", "The node's stable id, `<type>:<uuid>` — the same spelling a link's endpoints use, and what a follow-up `graph.query` takes as its `root`."),
    f("type", "string", "Which kind of node: `task`, `memory`, `annotation` or `project`."),
    f("label", "string", "The one line to draw in the box: a task's title, a document's title, a note's first line (cut to 80 characters) or a project's name."),
    n("summary", "string", "The second line: `#<short_id> · <status> · <priority>` for a task, the source for a document, the owning task for a note, the description for a project. Null when a project has no description."),
    n("project", "string", "The project this node is filed under, or null — including on a project node, which is not filed under itself."),
    n("status", "string", "A task's status, read the way every other surface reads it (a future `wait` shows `backlog`). Null on every other kind of node."),
    n("modified", "string", "When the node last changed: `modified` for a task or a document, `created` for a note, which carries no modified time, so an edit does not move it. Null for a project, which carries no such column — so the date window cannot exclude one."),
    n("short_id", "integer", "The small number a human types for a task. Null on every other kind of node."),
    n("task", "string", "The node id of the task a note is written on. Null on every other kind of node."),
];

/// One edge of a projection.
pub const GRAPH_EDGE: &[FieldDoc] = &[
    f("id", "string", "The edge's id, stable for the same edge across calls: `dep:`, `ann:`, `member:` or `link:` for a stored one, `search:` or `tag:` for a computed one."),
    f("from", "string", "The node id the edge starts at. A `depends_on` edge always points from the task that waits to the one it waits on, whichever end the walk reached it from."),
    f("to", "string", "The node id the edge points at."),
    f("relation", "string", "What the edge asserts: `depends_on`, `has_annotation`, `belongs_to_project`, one of the five link relations, or `search_match`/`shared_tag` when `include_inferred` asked for them."),
    f("kind", "string", "`structural` for an edge read out of a table, `inferred` for one computed for this call and never stored."),
    n("confidence", "number", "How strong a computed edge is, 0 to 1 within this answer. Null on a structural edge: a stored fact has no confidence to report."),
    f("source", "string", "Where the edge came from: the table (`dependencies`, `annotations`, `tasks.project`, `docs.project`, `links`) or what computed it (`memory.search: <words>`, `tags: <shared>`)."),
];

/// `graph.query`'s result.
pub const R_GRAPH_QUERY: &[FieldDoc] = &[
    n("root", "string", "The node the projection is anchored at, resolved to its stable `<type>:<uuid>` id. Null on a whole-store `select`, which has no anchor."),
    f("depth", "integer", "How many hops were walked — the `depth` that was asked for, or 2. Always 0 on a whole-store `select`, which walks nothing."),
    n("select", "string", "The whole-store set that was asked for (`blocked` or `orphans`), or null on a walk from a `root`."),
    f("nodes", "array", "The nodes, ordered by depth, then kind, then id. Deterministic: the same call twice is the same list."),
    f("edges", "array", "The edges, ordered by relation, then `from`, then `to`. Only edges with both endpoints among the nodes above."),
    f("node_count", "integer", "How many nodes came back — the length of `nodes`, always present so a caller need not count."),
    f("edge_count", "integer", "How many edges came back."),
    f("truncated", "boolean", "Whether a cap bit, i.e. whether either omitted figure below is non-zero. A client that cannot tell a graph that ends from one that was cut draws the wrong picture."),
    f("omitted_nodes", "integer", "How many nodes the walk found and `max_nodes` cut."),
    f("omitted_edges", "integer", "How many edges `max_edges` cut, after the ones whose endpoints were cut had already gone."),
    f("include_inferred", "boolean", "Whether the computed edges were asked for, echoed so a cached answer says which kind of graph it is."),
];

/// The shape of each method documented here.
pub(super) const SHAPES: &[MethodShape] = &[
    ("dependency.add", &[("result", R_DEPENDENCY_ADD)]),
    ("dependency.remove", &[("result", R_DEPENDENCY_REMOVE)]),
    ("link.add", &[("result", R_LINK_ADD)]),
    ("link.remove", &[("result", R_LINK_REMOVE)]),
    (
        "link.list",
        &[("result", R_LINK_LIST), ("result.links[]", LINK_ROW)],
    ),
    (
        "graph.query",
        &[
            ("result", R_GRAPH_QUERY),
            ("result.nodes[]", GRAPH_NODE),
            ("result.edges[]", GRAPH_EDGE),
        ],
    ),
];
