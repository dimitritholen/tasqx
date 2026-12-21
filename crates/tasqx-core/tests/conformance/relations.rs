//! `dependency.*`, `link.*` and `graph.*`: the frozen answers.

use crate::vocabulary::{nul, req, req_of, Field, Shape, Ty};

pub(super) const R_DEPENDENCY: Shape = &[&[
    req("short_id", Ty::Int),
    req("depends_on", Ty::Array),
    req("blocked", Ty::Bool),
]];

// Finding #9 (audit-2026-09): `dependency.add` additionally reports whether
// the edge was actually inserted, so a re-run on an existing edge can be told
// apart from a genuinely new one. `dependency.remove` keeps the base shape —
// its own idempotence is a documented no-op, not something the CLI renders
// differently today.
pub(super) const R_DEPENDENCY_ADD: Shape = &[&[
    req("short_id", Ty::Int),
    req("depends_on", Ty::Array),
    req("blocked", Ty::Bool),
    req("inserted", Ty::Bool),
]];

/// One explicit link (D160), as `link.list` pages it.
///
/// `metadata` is nullable and never absent, for the reason every nullable key
/// in this file is: a key that appears and disappears makes a client branch on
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
pub(super) const R_LINK_ADD: Shape = &[LINK_ROW, &[req("created", Ty::Bool)]];
pub(super) const R_LINK_REMOVE: Shape = &[&[req("id", Ty::Str), req("removed", Ty::Bool)]];
pub(super) const R_LINK_LIST: Shape = &[&[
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
pub(super) const R_GRAPH_QUERY: Shape = &[&[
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
pub(super) const R_GRAPH_ORPHANS: Shape = &[&[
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
