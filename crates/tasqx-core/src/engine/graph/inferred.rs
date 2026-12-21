//! The edges computed for one call and never stored: `search_match` and
//! `shared_tag`.

use super::node::Node;
use super::projection::{GraphEdge, GraphFilters, GraphNode};
use super::*;

/// How many `search_match` hits one projection may pull in. Bounded per CALL
/// and not per node, because the hits come from one FTS query run on the root.
const GRAPH_SEARCH_HITS: u64 = 10;

impl Engine {
    /// The `search_match` half of the inferred layer: the documents and notes
    /// the ROOT's own title finds.
    ///
    /// From the root and nowhere else, because each one is an FTS query and a
    /// projection of 250 nodes would be 250 of them. `memory.search` is CALLED
    /// rather than copied — the ranking, the phrase escaping D41 needs and the
    /// doc/annotation union are one implementation, so a change to how tasqx
    /// searches cannot leave the graph searching the old way.
    pub(super) fn graph_search_match(
        &self,
        root: &GraphNode,
        filters: &GraphFilters,
        seen: &HashSet<Node>,
    ) -> Result<(Vec<GraphNode>, Vec<GraphEdge>), ApiError> {
        // A title of punctuation and nothing else has no searchable word, and
        // `memory.search` would refuse it. Nothing is inferred instead.
        let words: Vec<&str> = root
            .label
            .split_whitespace()
            .filter(|w| w.chars().any(char::is_alphanumeric))
            .collect();
        if words.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }
        let query = words.join(" ");
        // The all-words search, without D193's any-word fallback: an edge
        // here claims the title's words appear in that entry, and a hit that
        // holds one word of a five-word title does not back that claim.
        let answer = self.memory_search_excluding(
            &json!({ "query": query, "limit": GRAPH_SEARCH_HITS }),
            None,
            // Words alone (D196): an edge claims the entry holds them, which
            // a hit found by meaning does not back.
            None,
        )?;

        let mut ranks: HashMap<Node, f64> = HashMap::new();
        let mut wanted: Vec<Node> = Vec::new();
        for hit in answer["hits"].as_array().into_iter().flatten() {
            let (Some(kind), Some(id), Some(rank)) = (
                hit["kind"].as_str(),
                hit["id"].as_str(),
                hit["rank"].as_f64(),
            ) else {
                continue;
            };
            let ty = match kind {
                "doc" => NodeType::Memory,
                "annotation" => NodeType::Annotation,
                _ => continue,
            };
            let node = (ty, id.to_string());
            // Already in the projection: the structural walk got there first,
            // and an edge to a node the graph already holds would say only that
            // the title matches itself.
            if seen.contains(&node) || ranks.contains_key(&node) {
                continue;
            }
            ranks.insert(node.clone(), rank);
            wanted.push(node);
        }
        let nodes: Vec<GraphNode> = self
            .load_graph_nodes(&wanted, 1)?
            .into_iter()
            .filter(|n| filters.keeps(n))
            .collect();

        // A hit's `rank` is LOWER-is-better and its scale depends on the
        // search (D154; the negated fused score since D196, over the words
        // list alone here), so it is not a confidence. Normalised across the hits this
        // call is emitting — best 1.0, worst 0.0 — which makes the number a
        // ranking within one answer and says so in `source`.
        let scores: Vec<f64> = nodes
            .iter()
            .filter_map(|n| ranks.get(&n.node))
            .copied()
            .collect();
        let best = scores.iter().copied().fold(f64::INFINITY, f64::min);
        let worst = scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let span = worst - best;
        let from = node_id(&root.node);
        let edges = nodes
            .iter()
            .map(|n| {
                let score = ranks.get(&n.node).copied().unwrap_or(best);
                let confidence = match span > 0.0 {
                    true => (worst - score) / span,
                    false => 1.0,
                };
                let to = node_id(&n.node);
                GraphEdge {
                    id: format!("search:{from}:{to}"),
                    from: from.clone(),
                    to,
                    relation: "search_match".to_string(),
                    kind: "inferred",
                    confidence: Some(confidence),
                    source: format!("memory.search: {query}"),
                }
            })
            .collect();
        Ok((nodes, edges))
    }
}

/// The `shared_tag` half of the inferred layer: every pair of kept tasks that
/// share at least one tag, scored by how much of their two tag sets is common
/// ground.
///
/// Over the tags already loaded with the nodes, so this adds no query at all —
/// and over the KEPT tasks, after the node cap, so a pair is never drawn
/// between a node in the answer and one that was cut.
///
/// ponytail: O(n²) over the kept tasks, and n is `max_nodes` — at most 1,000
/// by contract, so half a million set comparisons in the worst case anybody can
/// ask for. An index would be a structure to keep, for a loop that does not
/// touch the store.
pub(super) fn graph_shared_tags(kept: &[GraphNode]) -> Vec<GraphEdge> {
    let tasks: Vec<(&GraphNode, String)> = kept
        .iter()
        .filter(|n| n.node.0 == NodeType::Task && !n.tags.is_empty())
        .map(|n| (n, node_id(&n.node)))
        .collect();
    let mut out = Vec::new();
    for (i, (a, a_id)) in tasks.iter().enumerate() {
        for (b, b_id) in &tasks[i + 1..] {
            let shared: Vec<&String> = a.tags.iter().filter(|t| b.tags.contains(t)).collect();
            if shared.is_empty() {
                continue;
            }
            let union = a.tags.len() + b.tags.len() - shared.len();
            // One direction per pair, lower id first, so the same two tasks are
            // one edge however the walk reached them.
            let (from, to) = match a_id <= b_id {
                true => (a_id, b_id),
                false => (b_id, a_id),
            };
            out.push(GraphEdge {
                id: format!("tag:{from}:{to}"),
                from: from.clone(),
                to: to.clone(),
                relation: "shared_tag".to_string(),
                kind: "inferred",
                confidence: Some(shared.len() as f64 / union as f64),
                source: format!(
                    "tags: {}",
                    shared
                        .iter()
                        .map(|t| t.as_str())
                        .collect::<Vec<_>>()
                        .join(",")
                ),
            });
        }
    }
    out
}
