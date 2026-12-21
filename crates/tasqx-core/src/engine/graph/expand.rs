//! One hop of the walk: the edges on a frontier and the nodes behind them.

use super::load::{placeholders, GRAPH_SQL_CHUNK};
use super::node::Node;
use super::projection::{structural_edge, GraphEdge, GraphFilters, GraphNode};
use super::*;

impl Engine {
    /// One BFS level: every structural edge touching `frontier`, and every node
    /// at the other end of one.
    ///
    /// Batched by kind — one statement per table per chunk of ids, never one
    /// per node. A per-node query is the failure this shape exists to avoid,
    /// and it is the thing the 1,200-task test in `tests/graph/query_limits.rs` measures.
    pub(super) fn expand_graph(
        &self,
        frontier: &[GraphNode],
        filters: &GraphFilters,
    ) -> Result<(Vec<Node>, Vec<GraphEdge>), ApiError> {
        let ids_of = |ty: NodeType| -> Vec<String> {
            frontier
                .iter()
                .filter(|n| n.node.0 == ty)
                .map(|n| n.node.1.clone())
                .collect()
        };
        let tasks = ids_of(NodeType::Task);
        let notes = ids_of(NodeType::Annotation);
        let mut found: Vec<Node> = Vec::new();
        let mut edges: Vec<GraphEdge> = Vec::new();

        // `depends_on`, both ways. The edge always points from the dependent to
        // the blocker, whichever end of it the frontier is standing on: an edge
        // that flipped direction depending on where the walk started would make
        // two projections of one store disagree about which task waits.
        if filters.allows("depends_on") && !tasks.is_empty() {
            for chunk in tasks.chunks(GRAPH_SQL_CHUNK) {
                let ph = placeholders(chunk.len());
                let mut stmt = self.conn.prepare(&format!(
                    "SELECT task_id, depends_on_id FROM dependencies \
                     WHERE task_id IN ({ph}) OR depends_on_id IN ({ph})"
                ))?;
                let binds = chunk.iter().chain(chunk.iter());
                let rows = stmt.query_map(rusqlite::params_from_iter(binds), |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })?;
                for row in rows {
                    let (dependent, blocker) = row?;
                    let from = (NodeType::Task, dependent);
                    let to = (NodeType::Task, blocker);
                    edges.push(structural_edge(
                        format!("dep:{}:{}", node_id(&from), node_id(&to)),
                        &from,
                        &to,
                        "depends_on",
                        "dependencies",
                    ));
                    found.push(from);
                    found.push(to);
                }
            }
        }

        // `has_annotation`, both ways: a task reaches its live notes, and a note
        // reaches the task it is on. A tombstone (D113) is skipped — its body is
        // gone, so the node would be a label nobody can read.
        if filters.allows("has_annotation") {
            for (ids, column) in [(&tasks, "task_id"), (&notes, "id")] {
                for chunk in ids.chunks(GRAPH_SQL_CHUNK) {
                    let ph = placeholders(chunk.len());
                    let mut stmt = self.conn.prepare(&format!(
                        "SELECT id, task_id FROM annotations \
                         WHERE removed IS NULL AND {column} IN ({ph})"
                    ))?;
                    let rows = stmt.query_map(rusqlite::params_from_iter(chunk), |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                    })?;
                    for row in rows {
                        let (note, task) = row?;
                        let from = (NodeType::Task, task);
                        let to = (NodeType::Annotation, note);
                        edges.push(structural_edge(
                            format!("ann:{}", to.1),
                            &from,
                            &to,
                            "has_annotation",
                            "annotations",
                        ));
                        found.push(from);
                        found.push(to);
                    }
                }
            }
        }

        if filters.allows("belongs_to_project") {
            self.expand_projects(frontier, &mut found, &mut edges)?;
        }

        // Explicit links, in whichever direction they were written. Skipped
        // entirely when `relation_types` names none of the five, so a caller
        // asking only about dependencies does not pay for the links table.
        if LINK_RELATIONS.iter().any(|r| filters.allows(r)) {
            for ty in NodeType::ALL {
                let ids = ids_of(ty);
                for chunk in ids.chunks(GRAPH_SQL_CHUNK) {
                    let ph = placeholders(chunk.len());
                    let mut stmt = self.conn.prepare(&format!(
                        "SELECT id, from_type, from_id, to_type, to_id, relation FROM links \
                         WHERE (from_type = ? AND from_id IN ({ph})) \
                            OR (to_type = ? AND to_id IN ({ph}))"
                    ))?;
                    let name = ty.as_str();
                    let mut binds: Vec<&dyn rusqlite::ToSql> = Vec::new();
                    for _ in 0..2 {
                        binds.push(&name);
                        binds.extend(chunk.iter().map(|id| id as &dyn rusqlite::ToSql));
                    }
                    let rows = stmt.query_map(binds.as_slice(), |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, String>(3)?,
                            r.get::<_, String>(4)?,
                            r.get::<_, String>(5)?,
                        ))
                    })?;
                    for row in rows {
                        let (id, from_type, from_id, to_type, to_id, relation) = row?;
                        if !filters.allows(&relation) {
                            continue;
                        }
                        let (Some(ft), Some(tt)) =
                            (NodeType::parse(&from_type), NodeType::parse(&to_type))
                        else {
                            continue;
                        };
                        let from = (ft, from_id);
                        let to = (tt, to_id);
                        edges.push(structural_edge(
                            format!("link:{id}"),
                            &from,
                            &to,
                            &relation,
                            "links",
                        ));
                        found.push(from);
                        found.push(to);
                    }
                }
            }
        }

        Ok((found, edges))
    }

    /// The `belongs_to_project` half of [`Engine::expand_graph`], both
    /// directions, split out because it is the only expansion that reads two
    /// tables and joins them on a NAME rather than an id (a task stores its
    /// project's name, not its uuid — see `Task::project`).
    fn expand_projects(
        &self,
        frontier: &[GraphNode],
        found: &mut Vec<Node>,
        edges: &mut Vec<GraphEdge>,
    ) -> Result<(), ApiError> {
        let filed: Vec<&GraphNode> = frontier
            .iter()
            .filter(|n| matches!(n.node.0, NodeType::Task | NodeType::Memory))
            .filter(|n| n.project.is_some())
            .collect();
        let mut names: Vec<String> = filed.iter().filter_map(|n| n.project.clone()).collect();
        names.sort();
        names.dedup();
        let mut by_name: HashMap<String, String> = HashMap::new();
        for chunk in names.chunks(GRAPH_SQL_CHUNK) {
            let mut stmt = self.conn.prepare(&format!(
                "SELECT id, name FROM projects WHERE name IN ({})",
                placeholders(chunk.len())
            ))?;
            let rows = stmt.query_map(rusqlite::params_from_iter(chunk), |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (id, name) = row?;
                by_name.insert(name, id);
            }
        }
        for node in filed {
            let Some(id) = node.project.as_ref().and_then(|n| by_name.get(n)) else {
                continue;
            };
            let to = (NodeType::Project, id.clone());
            edges.push(structural_edge(
                format!("member:{}", node_id(&node.node)),
                &node.node,
                &to,
                "belongs_to_project",
                graph_member_source(node.node.0),
            ));
            found.push(to);
        }

        // The other way: a project node reaches everything filed under it. This
        // is the one expansion whose fan-out is a whole table, which is exactly
        // why `max_nodes` is enforced as the frontier grows rather than at the
        // end — the rows come back, but nothing past the cap is ever expanded.
        let mut owners: HashMap<String, String> = HashMap::new();
        for node in frontier.iter().filter(|n| n.node.0 == NodeType::Project) {
            owners.insert(node.label.clone(), node.node.1.clone());
        }
        if owners.is_empty() {
            return Ok(());
        }
        let labels: Vec<String> = owners.keys().cloned().collect();
        for (table, ty) in [("tasks", NodeType::Task), ("docs", NodeType::Memory)] {
            for chunk in labels.chunks(GRAPH_SQL_CHUNK) {
                // `table` is one of two literals chosen by this loop, never
                // caller text; the project names are bound.
                let mut stmt = self.conn.prepare(&format!(
                    "SELECT id, project FROM {table} WHERE project IN ({})",
                    placeholders(chunk.len())
                ))?;
                let rows = stmt.query_map(rusqlite::params_from_iter(chunk), |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })?;
                for row in rows {
                    let (id, project) = row?;
                    let Some(owner) = owners.get(&project) else {
                        continue;
                    };
                    let from = (ty, id);
                    let to = (NodeType::Project, owner.clone());
                    edges.push(structural_edge(
                        format!("member:{}", node_id(&from)),
                        &from,
                        &to,
                        "belongs_to_project",
                        graph_member_source(ty),
                    ));
                    found.push(from);
                }
            }
        }
        Ok(())
    }
}

/// Which column a `belongs_to_project` edge was read from — the two kinds of
/// node that carry a project name keep their own `source`, so a reader can see
/// which table said so.
fn graph_member_source(ty: NodeType) -> &'static str {
    match ty {
        NodeType::Memory => "docs.project",
        _ => "tasks.project",
    }
}
