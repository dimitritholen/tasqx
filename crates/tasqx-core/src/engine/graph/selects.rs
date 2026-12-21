//! The whole-store sets `graph.query`'s `select` names: blocked and orphans.

use super::node::Node;
use super::projection::{structural_edge, GraphEdge, GraphFilters, GraphNode};
use super::*;

impl Engine {
    /// `select: "blocked"` — every open task with an unmet blocker, those
    /// blockers, and the `depends_on` edges between them (D225).
    ///
    /// The predicate is [`Self::unmet_blocker_source`], the one `task.get`'s
    /// `blocked` flag reads, so this scan and a task's own answer cannot
    /// disagree. A blocker that is itself waiting is a blocked task too, which
    /// is what makes the blocker chain complete without a walk. Blocked tasks
    /// sit at depth 0 and blockers that block nothing open at depth 1, so a
    /// `max_nodes` cut keeps the work that is waiting before the work it waits
    /// on.
    ///
    /// ponytail: reads every unmet edge and loads every node on it before the
    /// filters and the cap apply, so the cost is the number of blocked tasks;
    /// only the answer is bounded. A store with tens of thousands of blocked
    /// tasks wants a filter pushed into the SQL.
    pub(super) fn graph_blocked(
        &self,
        filters: &GraphFilters,
    ) -> Result<(Vec<GraphNode>, Vec<GraphEdge>), ApiError> {
        if !filters.allows("depends_on") {
            return Ok((Vec::new(), Vec::new()));
        }
        let mut stmt = self.conn.prepare(&format!(
            "SELECT d.task_id, d.depends_on_id {}",
            Self::unmet_blocker_source()
        ))?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut edges = Vec::new();
        let mut blocked: Vec<Node> = Vec::new();
        let mut blockers: Vec<Node> = Vec::new();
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
            blocked.push(from);
            blockers.push(to);
        }
        blocked.sort();
        blocked.dedup();
        blockers.sort();
        blockers.dedup();
        blockers.retain(|n| blocked.binary_search(n).is_err());
        let mut nodes = self.load_graph_nodes(&blocked, 0)?;
        nodes.extend(self.load_graph_nodes(&blockers, 1)?);
        nodes.retain(|n| filters.keeps(n));
        Ok((nodes, edges))
    }

    /// `select: "orphans"` — every task, document and project with no edge of
    /// a relation the walk crosses (D225). Draws no edges, by definition.
    ///
    /// An annotation is never one: it exists as a note on a task. Which
    /// relations count follows `relation_types`, so naming only `depends_on`
    /// asks for the nodes no dependency touches. The connected set is built from
    /// one statement per table and the candidates are loaded in batches, so the
    /// cost is the size of the store's id columns plus the orphans themselves.
    pub(super) fn graph_orphans(
        &self,
        filters: &GraphFilters,
    ) -> Result<(Vec<GraphNode>, Vec<GraphEdge>), ApiError> {
        let mut connected: HashSet<Node> = HashSet::new();
        let pairs = |sql: &str| -> Result<Vec<(String, String)>, ApiError> {
            let mut stmt = self.conn.prepare(sql)?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.collect::<Result<_, _>>()?)
        };
        if filters.allows("depends_on") {
            for (a, b) in pairs("SELECT task_id, depends_on_id FROM dependencies")? {
                connected.insert((NodeType::Task, a));
                connected.insert((NodeType::Task, b));
            }
        }
        if filters.allows("has_annotation") {
            for (task, _) in pairs(
                "SELECT DISTINCT task_id, id FROM annotations WHERE removed IS NULL \
                 GROUP BY task_id",
            )? {
                connected.insert((NodeType::Task, task));
            }
        }
        if filters.allows("belongs_to_project") {
            for (sql, ty) in [
                (
                    "SELECT t.id, p.id FROM tasks t JOIN projects p ON p.name = t.project",
                    NodeType::Task,
                ),
                (
                    "SELECT d.id, p.id FROM docs d JOIN projects p ON p.name = d.project",
                    NodeType::Memory,
                ),
            ] {
                for (member, project) in pairs(sql)? {
                    connected.insert((ty, member));
                    connected.insert((NodeType::Project, project));
                }
            }
        }
        let mut stmt = self
            .conn
            .prepare("SELECT from_type, from_id, to_type, to_id, relation FROM links")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?;
        for row in rows {
            let (from_type, from_id, to_type, to_id, relation) = row?;
            if let (true, Some(ft), Some(tt)) = (
                filters.allows(&relation),
                NodeType::parse(&from_type),
                NodeType::parse(&to_type),
            ) {
                connected.insert((ft, from_id));
                connected.insert((tt, to_id));
            }
        }

        let mut candidates: Vec<Node> = Vec::new();
        for (table, ty) in [
            ("tasks", NodeType::Task),
            ("docs", NodeType::Memory),
            ("projects", NodeType::Project),
        ] {
            // `table` is one of three literals chosen by this loop.
            let mut stmt = self.conn.prepare(&format!("SELECT id FROM {table}"))?;
            let ids = stmt.query_map([], |r| r.get::<_, String>(0))?;
            for id in ids {
                let node = (ty, id?);
                if !connected.contains(&node) {
                    candidates.push(node);
                }
            }
        }
        candidates.sort();
        let mut nodes = self.load_graph_nodes(&candidates, 0)?;
        nodes.retain(|n| filters.keeps(n));
        Ok((nodes, Vec::new()))
    }
}
