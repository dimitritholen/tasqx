//! The answer of `graph.query`: the cut to its caps, and the JSON.

use super::inferred::graph_shared_tags;
use super::projection::{GraphEdge, GraphFilters, GraphNode};
use super::*;

/// The three fields of an answer that say what was asked.
pub(super) struct GraphHeader {
    pub(super) root: Value,
    pub(super) depth: i64,
    pub(super) select: Value,
}

/// The cut and the JSON, shared by the rooted walk and the whole-store selects
/// so the two cannot disagree about order, caps or what `truncated` means.
pub(super) fn graph_answer(
    head: GraphHeader,
    mut kept: Vec<GraphNode>,
    edges: Vec<GraphEdge>,
    mut inferred: Vec<GraphEdge>,
    mut omitted_nodes: usize,
    (filters, include_inferred, max_nodes, max_edges): (&GraphFilters, bool, usize, usize),
) -> Value {
    kept.sort_by(|a, b| a.order().cmp(&b.order()));
    if kept.len() > max_nodes {
        omitted_nodes += kept.len() - max_nodes;
        kept.truncate(max_nodes);
    }
    let kept_ids: HashSet<String> = kept.iter().map(|n| node_id(&n.node)).collect();

    // After the node cut, so a pair is only drawn between two tasks that
    // are really in the answer.
    if include_inferred && filters.allows("shared_tag") {
        inferred.extend(graph_shared_tags(&kept));
    }

    let mut drawn: Vec<GraphEdge> = edges
        .into_iter()
        .chain(inferred)
        .filter(|e| kept_ids.contains(&e.from) && kept_ids.contains(&e.to))
        .collect();
    drawn.sort_by(|a, b| (&a.relation, &a.from, &a.to).cmp(&(&b.relation, &b.from, &b.to)));
    let omitted_edges = drawn.len().saturating_sub(max_edges);
    drawn.truncate(max_edges);

    json!({
        "root": head.root,
        "depth": head.depth,
        "select": head.select,
        "nodes": kept.iter().map(graph_node_json).collect::<Vec<_>>(),
        "edges": drawn.iter().map(graph_edge_json).collect::<Vec<_>>(),
        "node_count": kept.len(),
        "edge_count": drawn.len(),
        "truncated": omitted_nodes > 0 || omitted_edges > 0,
        "omitted_nodes": omitted_nodes,
        "omitted_edges": omitted_edges,
        "include_inferred": include_inferred,
    })
}

/// One node, as `graph.query` publishes it.
fn graph_node_json(n: &GraphNode) -> Value {
    json!({
        "id": node_id(&n.node),
        "type": n.node.0.as_str(),
        "label": n.label,
        "summary": n.summary,
        "project": n.project,
        "status": n.status,
        "modified": n.modified,
        "short_id": n.short_id,
        "task": n.task,
    })
}

/// One edge, as `graph.query` publishes it.
fn graph_edge_json(e: &GraphEdge) -> Value {
    json!({
        "id": e.id,
        "from": e.from,
        "to": e.to,
        "relation": e.relation,
        "kind": e.kind,
        "confidence": e.confidence,
        "source": e.source,
    })
}
