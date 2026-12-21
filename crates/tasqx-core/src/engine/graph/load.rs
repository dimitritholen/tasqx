//! The rows behind a set of nodes, read in batches.

use super::node::Node;
use super::projection::GraphNode;
use super::*;

/// An annotation's label is its first line, cut to this many characters with an
/// ellipsis standing for the rest — a note is prose and a graph node is a box.
const GRAPH_LABEL_CHARS: usize = 80;

/// How many ids one `IN (…)` list carries.
///
/// SQLite's bound-parameter limit has been 999 on builds older than 3.32, and
/// one expansion here is a whole project's membership — so every batched lookup
/// runs in chunks rather than betting on the library's ceiling.
pub(super) const GRAPH_SQL_CHUNK: usize = 500;

impl Engine {
    /// Read the rows behind `want` and build the node objects, one statement
    /// per kind per chunk. Returns them in (type, id) order, and silently drops
    /// a reference whose row is gone — a removed annotation is discovered by an
    /// expansion that ran before it was scrubbed.
    pub(super) fn load_graph_nodes(
        &self,
        want: &[Node],
        depth: i64,
    ) -> Result<Vec<GraphNode>, ApiError> {
        let ids_of = |ty: NodeType| -> Vec<String> {
            want.iter()
                .filter(|(t, _)| *t == ty)
                .map(|(_, id)| id.clone())
                .collect()
        };
        let mut out: Vec<GraphNode> = Vec::new();

        let tasks = ids_of(NodeType::Task);
        for chunk in tasks.chunks(GRAPH_SQL_CHUNK) {
            // `map_task_row` and not a column list of this method's own: it is
            // what applies `effective_status`, so a task parked behind a future
            // `wait` reads `backlog` here exactly as it does in `task.list`.
            let mut stmt = self.conn.prepare(&format!(
                "SELECT {TASK_COLS} FROM tasks WHERE id IN ({})",
                placeholders(chunk.len())
            ))?;
            let rows = stmt.query_map(rusqlite::params_from_iter(chunk), map_task_row)?;
            for task in rows {
                let task = task?;
                let status = task
                    .status_raw
                    .clone()
                    .unwrap_or_else(|| task.status.as_str().to_string());
                let summary = match task.priority {
                    Some(priority) => {
                        format!("#{} · {status} · {}", task.short_id, priority.as_str())
                    }
                    None => format!("#{} · {status}", task.short_id),
                };
                out.push(GraphNode {
                    node: (NodeType::Task, task.id),
                    depth,
                    label: task.title,
                    summary: Some(summary),
                    project: task.project,
                    status: Some(status),
                    modified: Some(task.modified),
                    short_id: Some(task.short_id),
                    task: None,
                    tags: Vec::new(),
                });
            }
        }
        // One statement for every task's tags, not one per task: the tags are
        // read for the `tags` filter and again for `shared_tag`, and a per-node
        // query here is what the scale test would catch.
        let mut tags: HashMap<String, Vec<String>> = HashMap::new();
        for chunk in tasks.chunks(GRAPH_SQL_CHUNK) {
            let mut stmt = self.conn.prepare(&format!(
                "SELECT tt.task_id, g.name FROM task_tags tt JOIN tags g ON g.id = tt.tag_id \
                 WHERE tt.task_id IN ({}) ORDER BY g.name",
                placeholders(chunk.len())
            ))?;
            let rows = stmt.query_map(rusqlite::params_from_iter(chunk), |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (task, tag) = row?;
                tags.entry(task).or_default().push(tag);
            }
        }
        for node in out.iter_mut() {
            if let Some(names) = tags.remove(&node.node.1) {
                node.tags = names;
            }
        }

        for chunk in ids_of(NodeType::Memory).chunks(GRAPH_SQL_CHUNK) {
            let mut stmt = self.conn.prepare(&format!(
                "SELECT id, title, source, project, modified FROM docs WHERE id IN ({})",
                placeholders(chunk.len())
            ))?;
            let rows = stmt.query_map(rusqlite::params_from_iter(chunk), |r| {
                Ok(GraphNode {
                    node: (NodeType::Memory, r.get(0)?),
                    depth,
                    label: r.get(1)?,
                    // A document's summary is where it came from — the one line
                    // that tells an imported ADR from a note somebody typed.
                    summary: r.get(2)?,
                    project: r.get(3)?,
                    status: None,
                    modified: r.get(4)?,
                    short_id: None,
                    task: None,
                    tags: Vec::new(),
                })
            })?;
            for row in rows {
                out.push(row?);
            }
        }

        for chunk in ids_of(NodeType::Annotation).chunks(GRAPH_SQL_CHUNK) {
            let mut stmt = self.conn.prepare(&format!(
                "SELECT id, task_id, body, created FROM annotations \
                 WHERE removed IS NULL AND id IN ({})",
                placeholders(chunk.len())
            ))?;
            let rows = stmt.query_map(rusqlite::params_from_iter(chunk), |r| {
                let owner = node_id(&(NodeType::Task, r.get::<_, String>(1)?));
                let body: String = r.get(2)?;
                Ok(GraphNode {
                    node: (NodeType::Annotation, r.get(0)?),
                    depth,
                    label: graph_first_line(&body),
                    summary: Some(owner.clone()),
                    project: None,
                    status: None,
                    // Annotations carry no modified time, so `created` is the
                    // only date a note has and the one the date window reads;
                    // an edit does not move it.
                    modified: r.get(3)?,
                    short_id: None,
                    task: Some(owner),
                    tags: Vec::new(),
                })
            })?;
            for row in rows {
                out.push(row?);
            }
        }

        for chunk in ids_of(NodeType::Project).chunks(GRAPH_SQL_CHUNK) {
            let mut stmt = self.conn.prepare(&format!(
                "SELECT id, name, description FROM projects WHERE id IN ({})",
                placeholders(chunk.len())
            ))?;
            let rows = stmt.query_map(rusqlite::params_from_iter(chunk), |r| {
                Ok(GraphNode {
                    node: (NodeType::Project, r.get(0)?),
                    depth,
                    label: r.get(1)?,
                    summary: r.get(2)?,
                    // Null, not its own name: `project` says what a node is
                    // filed under, and a project is not filed under itself.
                    project: None,
                    status: None,
                    // A project row carries no `modified` column at all, which
                    // is why the date window cannot exclude one.
                    modified: None,
                    short_id: None,
                    task: None,
                    tags: Vec::new(),
                })
            })?;
            for row in rows {
                out.push(row?);
            }
        }

        out.sort_by(|a, b| (a.node.0, &a.node.1).cmp(&(b.node.0, &b.node.1)));
        Ok(out)
    }
}

/// `?,?,?` for an `IN (…)` list of `n` bound values.
pub(super) fn placeholders(n: usize) -> String {
    vec!["?"; n].join(",")
}

/// An annotation's first line, cut to [`GRAPH_LABEL_CHARS`].
///
/// By CHARACTER and not by byte: a note is prose, prose is UTF-8, and slicing
/// one mid-codepoint panics.
fn graph_first_line(body: &str) -> String {
    let line = body.lines().next().unwrap_or("").trim();
    if line.chars().count() <= GRAPH_LABEL_CHARS {
        return line.to_string();
    }
    let kept: String = line.chars().take(GRAPH_LABEL_CHARS - 1).collect();
    format!("{kept}…")
}
