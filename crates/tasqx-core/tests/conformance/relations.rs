//! `dependency.*`, `link.*` and `graph.*`: the frozen answers.

use crate::case::{case, plain_task, Case};
use crate::vocabulary::{nul, req, req_of, Field, Shape, Ty};
use serde_json::json;
use tasqx_core::Engine;

const R_DEPENDENCY: Shape = &[&[
    req("short_id", Ty::Int),
    req("depends_on", Ty::Array),
    req("blocked", Ty::Bool),
]];

// Finding #9 (audit-2026-09): `dependency.add` additionally reports whether
// the edge was actually inserted, so a re-run on an existing edge can be told
// apart from a genuinely new one. `dependency.remove` keeps the base shape —
// its own idempotence is a documented no-op, not something the CLI renders
// differently today.
const R_DEPENDENCY_ADD: Shape = &[&[
    req("short_id", Ty::Int),
    req("depends_on", Ty::Array),
    req("blocked", Ty::Bool),
    req("inserted", Ty::Bool),
]];

/// One explicit link (D160), as `link.list` pages it.
///
/// `metadata` is nullable and never absent, for the reason every nullable key
/// in this suite is: a key that appears and disappears makes a client branch on
/// presence to ask an ordinary question, and most links carry none.
pub(super) const LINK_ROW: &[Field] = &[
    req("id", Ty::Str),
    req("from", Ty::Str),
    req("to", Ty::Str),
    req("relation", Ty::Str),
    nul("metadata", Ty::Object),
    req("created_at", Ty::Str),
];

/// `link.add` answers with the link plus `created`, which is `dependency.add`'s
/// `inserted` under the name this family reads better with. The timestamp is
/// `created_at` and not `created` precisely because the boolean took that word:
/// one object cannot carry two keys of one name meaning different things.
const R_LINK_ADD: Shape = &[LINK_ROW, &[req("created", Ty::Bool)]];
const R_LINK_REMOVE: Shape = &[&[req("id", Ty::Str), req("removed", Ty::Bool)]];
const R_LINK_LIST: Shape = &[&[
    req("count", Ty::Int),
    req("total", Ty::Int),
    nul("next_offset", Ty::Int),
    req_of("links", Ty::Array, &[LINK_ROW]),
]];

/// One node of a `graph.query` projection (D160).
///
/// `short_id` and `task` are nullable rather than optional although only one
/// kind of node carries each: a key that appears and disappears by node type
/// makes a renderer branch on presence four ways to lay out one table, and the
/// answer "this node has no short id" is exactly what `null` says.
const GRAPH_NODE: &[Field] = &[
    req("id", Ty::Str),
    req("type", Ty::Str),
    req("label", Ty::Str),
    nul("summary", Ty::Str),
    nul("project", Ty::Str),
    nul("status", Ty::Str),
    nul("modified", Ty::Str),
    nul("short_id", Ty::Int),
    nul("task", Ty::Str),
];

/// One edge of a projection. `confidence` is `Num` and not `Int` for the reason
/// `urgency` is: it is a computed fraction, and a run that happened to produce
/// exactly 1 must not read as a type change.
const GRAPH_EDGE: &[Field] = &[
    req("id", Ty::Str),
    req("from", Ty::Str),
    req("to", Ty::Str),
    req("relation", Ty::Str),
    req("kind", Ty::Str),
    nul("confidence", Ty::Num),
    req("source", Ty::Str),
];

/// The counts and the omitted figures are always present, including on an
/// untruncated answer: a client cannot tell a graph that ends from one that was
/// cut unless both answers carry the same keys.
///
/// `root` is null and `select` a string on a whole-store select; the other way
/// round on a walk (task #809).
const R_GRAPH_QUERY: Shape = &[&[
    nul("root", Ty::Str),
    req("depth", Ty::Int),
    nul("select", Ty::Str),
    req_of("nodes", Ty::Array, &[GRAPH_NODE]),
    req_of("edges", Ty::Array, &[GRAPH_EDGE]),
    req("node_count", Ty::Int),
    req("edge_count", Ty::Int),
    req("truncated", Ty::Bool),
    req("omitted_nodes", Ty::Int),
    req("omitted_edges", Ty::Int),
    req("include_inferred", Ty::Bool),
]];

/// `select: "orphans"`'s answer: [`R_GRAPH_QUERY`] with an `edges` array that is
/// always empty, because an orphan has no edge — so its row shape has no row to
/// check, and the case would otherwise trip the guard against an empty frozen
/// array.
const R_GRAPH_ORPHANS: Shape = &[&[
    nul("root", Ty::Str),
    req("depth", Ty::Int),
    nul("select", Ty::Str),
    req_of("nodes", Ty::Array, &[GRAPH_NODE]),
    req("edges", Ty::Array),
    req("node_count", Ty::Int),
    req("edge_count", Ty::Int),
    req("truncated", Ty::Bool),
    req("omitted_nodes", Ty::Int),
    req("omitted_edges", Ty::Int),
    req("include_inferred", Ty::Bool),
]];

/// A root task with an edge of every kind the walk below asks for: a
/// dependency, a note, its project and a linked doc.
fn seed_graph(e: &Engine) {
    e.project_create(&json!({ "name": "work" }))
        .expect("project");
    e.task_add(&json!({
        "title": "the root task",
        "project": "work",
        "priority": "H",
        "tags": ["alpha"],
    }))
    .expect("task");
    e.task_add(&json!({ "title": "the blocker", "project": "work", "tags": ["alpha"] }))
        .expect("task");
    e.dependency_add(&json!({ "ref": 1, "depends_on": 2 }))
        .expect("dependency");
    e.annotation_add(&json!({ "ref": 1, "body": "the opening note" }))
        .expect("note");
    let doc = e
        .memory_add(&json!({
            "title": "the root task",
            "body": "the ruling behind it",
            "project": "work",
        }))
        .expect("doc");
    e.link_add(&json!({
        "from": 1,
        "to": format!("memory:{}", doc["id"].as_str().expect("id")),
        "relation": "references",
    }))
    .expect("link");
}

pub(super) const CASES: &[Case] = &[
    case(
        "dependency.add",
        "the edge, the full dependency list, and the derived blocked flag",
        |e| {
            plain_task(e);
            plain_task(e);
            json!({ "ref": 2, "depends_on": 1 })
        },
        R_DEPENDENCY_ADD,
    ),
    case(
        "dependency.remove",
        "the same shape as add, so a client reads one answer",
        |e| {
            plain_task(e);
            plain_task(e);
            e.dependency_add(&json!({ "ref": 2, "depends_on": 1 }))
                .expect("dep");
            json!({ "ref": 2, "depends_on": 1 })
        },
        R_DEPENDENCY,
    ),
    case(
        "link.add",
        "a fresh link between a task and a memory doc, with metadata",
        |e| {
            plain_task(e);
            let doc = e
                .memory_add(&json!({ "title": "the ruling", "body": "links are D160" }))
                .expect("doc");
            json!({
                "from": 1,
                "to": format!("memory:{}", doc["id"].as_str().expect("id")),
                "relation": "references",
                "metadata": { "why": "the design note" },
            })
        },
        R_LINK_ADD,
    ),
    case(
        "link.remove",
        "an existing link, by its own id",
        |e| {
            plain_task(e);
            plain_task(e);
            let link = e
                .link_add(&json!({ "from": 1, "to": 2, "relation": "references" }))
                .expect("link");
            json!({ "id": link["id"] })
        },
        R_LINK_REMOVE,
    ),
    case(
        "link.list",
        "one node's links, from both directions",
        |e| {
            plain_task(e);
            plain_task(e);
            e.link_add(&json!({ "from": 1, "to": 2, "relation": "references" }))
                .expect("link");
            json!({ "ref": 1, "limit": 10, "offset": 0 })
        },
        R_LINK_LIST,
    ),
    case(
        "graph.query",
        "a task root reaching a dependency, a note, its project and a linked doc",
        |e| {
            seed_graph(e);
            // Every optional param at once, so the frozen shape is pinned
            // on the answer a client that sends all of them receives — an
            // inferred edge included, which is the only way `confidence`
            // is seen on its non-null branch.
            json!({
                "root": 1,
                "depth": 2,
                "node_types": ["task", "memory", "annotation", "project"],
                "relation_types": [
                    "depends_on", "has_annotation", "belongs_to_project",
                    "references", "search_match", "shared_tag",
                ],
                "project": "work",
                "status": "pending",
                "tags": ["alpha"],
                "modified_after": "2000-01-01T00:00:00Z",
                "modified_before": "2099-01-01T00:00:00Z",
                "include_inferred": true,
                "max_nodes": 100,
                "max_edges": 100,
            })
        },
        R_GRAPH_QUERY,
    ),
    // The whole-store mode: `root` is null and `select` is a string, the
    // two fields a walk fills the other way round.
    case(
        "graph.query",
        "select blocked: the open tasks with an unmet blocker, root null",
        |e| {
            plain_task(e);
            plain_task(e);
            e.dependency_add(&json!({ "ref": 1, "depends_on": 2 }))
                .expect("dependency");
            json!({ "root": null, "select": "blocked" })
        },
        R_GRAPH_QUERY,
    ),
    case(
        "graph.query",
        "select orphans: the nodes no edge touches, root left out",
        |e| {
            plain_task(e);
            json!({ "select": "orphans" })
        },
        R_GRAPH_ORPHANS,
    ),
];
