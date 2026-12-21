//! The nodes and edges of one projection, and the filters it is walked with.

use super::node::Node;
use super::*;

/// One node of a projection, as the walk carries it: the resolved node, the hop
/// it was reached at, and everything the answer or a filter needs — read once,
/// in a batch, so no later step has to go back to the store for a label.
#[derive(Clone)]
pub(super) struct GraphNode {
    pub(super) node: Node,
    pub(super) depth: i64,
    pub(super) label: String,
    pub(super) summary: Option<String>,
    pub(super) project: Option<String>,
    pub(super) status: Option<String>,
    pub(super) modified: Option<String>,
    pub(super) short_id: Option<i64>,
    /// The owning task's node id, on an annotation and nothing else.
    pub(super) task: Option<String>,
    /// A task's tags, for the `tags` filter and for `shared_tag`. Never
    /// published: a node carries its label, and the tags are on the task.
    pub(super) tags: Vec<String>,
}

impl GraphNode {
    /// The total order every node list of `graph.query` is sorted by: depth, then
    /// kind in [`NodeType::ALL`]'s order, then id. Deterministic for equal
    /// inputs is a contract here (D160), and it is what makes `max_nodes` a
    /// prefix of a stable list rather than a sample.
    pub(super) fn order(&self) -> (i64, NodeType, &str) {
        (self.depth, self.node.0, self.node.1.as_str())
    }
}

/// One edge of a projection.
///
/// `kind` is `"structural"` for an edge read out of a table and `"inferred"`
/// for one computed here, and `confidence` is `None` on the first — a stored
/// fact has no confidence to report, and a number on it would invite a reader
/// to weigh the two together.
pub(super) struct GraphEdge {
    pub(super) id: String,
    pub(super) from: String,
    pub(super) to: String,
    pub(super) relation: String,
    pub(super) kind: &'static str,
    pub(super) confidence: Option<f64>,
    pub(super) source: String,
}

/// The node and relation filters one `graph.query` applies as it walks.
pub(super) struct GraphFilters {
    pub(super) types: Vec<NodeType>,
    pub(super) relations: Vec<String>,
    pub(super) project: Option<String>,
    pub(super) status: Option<String>,
    pub(super) tags: Vec<String>,
    pub(super) after: Option<Timestamp>,
    pub(super) before: Option<Timestamp>,
}

impl GraphFilters {
    /// Does this node belong in the projection?
    ///
    /// Each filter narrows the kind of node it is ABOUT and leaves the rest
    /// alone. A note has no status, a project carries no tags and neither is
    /// filed under a project, so applying those three to them would answer an
    /// empty graph for a live store — the collapse D27 names, where a filter
    /// that cannot be satisfied and a neighbourhood that is really empty read
    /// identically.
    pub(super) fn keeps(&self, n: &GraphNode) -> bool {
        if !self.types.is_empty() && !self.types.contains(&n.node.0) {
            return false;
        }
        if let Some(want) = &self.project {
            if matches!(n.node.0, NodeType::Task | NodeType::Memory)
                && n.project.as_deref() != Some(want.as_str())
            {
                return false;
            }
        }
        if let Some(want) = &self.status {
            if n.node.0 == NodeType::Task && n.status.as_deref() != Some(want.as_str()) {
                return false;
            }
        }
        if !self.tags.is_empty()
            && n.node.0 == NodeType::Task
            && !n.tags.iter().any(|t| self.tags.contains(t))
        {
            return false;
        }
        // A node with no date at all — a project — is outside the window's
        // subject rather than outside the window.
        if let Some(at) = n.modified.as_deref().and_then(parse_ts) {
            if self.after.is_some_and(|a| at < a) || self.before.is_some_and(|b| at > b) {
                return false;
            }
        }
        true
    }

    /// May the walk cross this relation? An omitted `relation_types` crosses
    /// every one, which is what makes the filter additive rather than a list a
    /// caller has to keep complete.
    pub(super) fn allows(&self, relation: &str) -> bool {
        self.relations.is_empty() || self.relations.iter().any(|r| r == relation)
    }
}

/// One edge read out of a table, with the table as its provenance.
pub(super) fn structural_edge(
    id: String,
    from: &Node,
    to: &Node,
    relation: &str,
    source: &'static str,
) -> GraphEdge {
    GraphEdge {
        id,
        from: node_id(from),
        to: node_id(to),
        relation: relation.to_string(),
        kind: "structural",
        confidence: None,
        source: source.to_string(),
    }
}
