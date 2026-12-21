//! `graph.query`: the bounded walk from a root.

use super::answer::{graph_answer, GraphHeader};
use super::graph_params::{graph_bound, graph_filters, graph_select, GraphSelect};
use super::node::Node;
use super::node_ref::required_node_ref;
use super::projection::{GraphEdge, GraphNode};
use super::*;

/// `graph.query`'s bounds (D160): the default when the caller names none, and
/// the ceiling on one they do.
///
/// Two hops is the neighbourhood a person can read in one picture, four the
/// most this method will walk at all; 250 nodes and 750 edges render, 1,000 and
/// 5,000 are what a client that means it may ask for. The ceilings are refused
/// rather than clamped — see [`graph_bound`].
const GRAPH_DEPTH_DEFAULT: i64 = 2;

const GRAPH_DEPTH_MAX: i64 = 4;

const GRAPH_NODES_DEFAULT: i64 = 250;

const GRAPH_NODES_MAX: i64 = 1000;

const GRAPH_EDGES_DEFAULT: i64 = 750;

const GRAPH_EDGES_MAX: i64 = 5000;

impl Engine {
    /// `graph.query` — one bounded, deterministically ordered projection of the
    /// knowledge graph around `root` (D160). Params: `root`, `depth?`,
    /// `node_types?`, `relation_types?`, `project?`, `status?`, `tags?`,
    /// `modified_after?`, `modified_before?`, `include_inferred?`, `max_nodes?`,
    /// `max_edges?`.
    ///
    /// **Bounded in three different places, and each one is deliberate.**
    /// `depth` bounds how far the walk goes and is checked before a row is
    /// read. The filters bound the frontier AS it expands — a node they drop is
    /// neither returned nor expanded — so `node_types: ["task"]` never loads a
    /// document, and the cost of a narrow question is small rather than merely
    /// the answer. `max_nodes` is applied while the frontier grows, not only at
    /// the end: nodes are ordered by (depth, type, id), so a node discovered
    /// past the cap can never rise into the answer and neither can anything
    /// only that node would have reached — which is what keeps a depth-4 query
    /// out of a ten-thousand-task project. `max_edges` is applied last, after
    /// the edges whose endpoints did not survive are gone, because an edge to a
    /// node nobody kept is not an edge anybody can draw.
    ///
    /// **The root survives its own filters.** It is the position the caller
    /// named, and answering `nodes: []` to `graph.query {root: 42, status:
    /// "done"}` would be a projection with nothing to project from.
    ///
    /// **Nothing inferred is stored.** `include_inferred` adds `search_match`
    /// and `shared_tag` edges computed for this call only, each carrying a
    /// `confidence` and the `source` that produced it, so a derived edge can
    /// never be mistaken for one the store was told about.
    pub fn graph_query(&self, p: &Value) -> Result<Value, ApiError> {
        let depth = graph_bound(p, "depth", GRAPH_DEPTH_DEFAULT, 0, GRAPH_DEPTH_MAX)?;
        let max_nodes =
            graph_bound(p, "max_nodes", GRAPH_NODES_DEFAULT, 1, GRAPH_NODES_MAX)? as usize;
        let max_edges =
            graph_bound(p, "max_edges", GRAPH_EDGES_DEFAULT, 1, GRAPH_EDGES_MAX)? as usize;
        let include_inferred = opt_bool(p, "include_inferred")?.unwrap_or(false);
        let filters = graph_filters(p)?;
        let select = graph_select(p)?;
        let has_root = p.get("root").is_some_and(|v| !v.is_null());
        if let Some(select) = select {
            if has_root {
                return Err(ApiError::bad_request(
                    "`root` and `select` are two different questions — name a root to walk \
                     from one node, or a select to scan the whole store, not both",
                ));
            }
            if opt_i64(p, "depth")?.is_some() {
                return Err(ApiError::bad_request(
                    "`depth` counts hops from a `root`, and a `select` has none — omit it",
                ));
            }
            let (kept, edges) = match select {
                GraphSelect::Blocked => self.graph_blocked(&filters)?,
                GraphSelect::Orphans => self.graph_orphans(&filters)?,
            };
            return Ok(graph_answer(
                GraphHeader {
                    root: Value::Null,
                    depth: 0,
                    select: json!(select.as_str()),
                },
                kept,
                edges,
                Vec::new(),
                0,
                (&filters, include_inferred, max_nodes, max_edges),
            ));
        }
        // Resolved last of the parameters, so a malformed `depth` is answered
        // without a store read, and first of the work, so a missing root is
        // `not_found` before anything is walked.
        if !has_root {
            return Err(ApiError::bad_request(format!(
                "missing required field: root (or `select`, one of {})",
                GraphSelect::accepted()
            )));
        }
        let root = self.parse_node_ref_on(&self.conn, required_node_ref(p, "root")?)?;

        let mut kept = self.load_graph_nodes(std::slice::from_ref(&root), 0)?;
        let root_node = kept
            .first()
            .cloned()
            .ok_or_else(|| ApiError::internal(format!("{} resolved to no row", node_id(&root))))?;
        let mut seen: HashSet<Node> = HashSet::new();
        seen.insert(root.clone());
        // Keyed by edge id so the same dependency, found once from each end,
        // is one edge rather than two.
        let mut edges: HashMap<String, GraphEdge> = HashMap::new();
        let mut omitted_nodes = 0usize;

        for hop in 0..depth {
            // Cloned rather than borrowed: the loop pushes the level it is
            // discovering onto the same vector it is reading the frontier from.
            let frontier: Vec<GraphNode> =
                kept.iter().filter(|n| n.depth == hop).cloned().collect();
            if frontier.is_empty() {
                break;
            }
            let (found, crossed) = self.expand_graph(&frontier, &filters)?;
            for edge in crossed {
                edges.entry(edge.id.clone()).or_insert(edge);
            }
            let mut fresh: Vec<Node> = found
                .into_iter()
                .filter(|n| seen.insert(n.clone()))
                .collect();
            // (type, id) here and (depth, type, id) overall: every node of this
            // level shares one depth, so sorting the level is sorting the whole
            // list, and the cap below can therefore be a prefix rule.
            fresh.sort();
            for node in self.load_graph_nodes(&fresh, hop + 1)? {
                if !filters.keeps(&node) {
                    continue;
                }
                match kept.len() < max_nodes {
                    true => kept.push(node),
                    false => omitted_nodes += 1,
                }
            }
        }

        // The last level is kept but its own hop never runs, so an edge
        // between two of ITS members — both already in `seen` — was never
        // crossed by the loop above: the walk's boundary is a node cut, not
        // an edge cut, and a leaf that is not expanded still has edges to its
        // siblings. One more pass over that level finds them; anything it
        // would reach that is not already in `seen` is a new node the walk
        // chose not to add, so it is discarded rather than counted.
        if depth > 0 {
            let last_level: Vec<GraphNode> =
                kept.iter().filter(|n| n.depth == depth).cloned().collect();
            if !last_level.is_empty() {
                let seen_ids: HashSet<String> = seen.iter().map(node_id).collect();
                let (_, crossed) = self.expand_graph(&last_level, &filters)?;
                for edge in crossed {
                    if seen_ids.contains(&edge.from) && seen_ids.contains(&edge.to) {
                        edges.entry(edge.id.clone()).or_insert(edge);
                    }
                }
            }
        }

        let mut inferred: Vec<GraphEdge> = Vec::new();
        if include_inferred && filters.allows("search_match") {
            let (hits, matched) = self.graph_search_match(&root_node, &filters, &seen)?;
            kept.extend(hits);
            inferred.extend(matched);
        }

        Ok(graph_answer(
            GraphHeader {
                root: json!(node_id(&root)),
                depth,
                select: Value::Null,
            },
            kept,
            edges.into_values().collect(),
            inferred,
            omitted_nodes,
            (&filters, include_inferred, max_nodes, max_edges),
        ))
    }
}
