//! `task.triage_list`: the proposals waiting for a decision (D238).

use super::list::resolve_task_list_limit;
use super::*;

impl Engine {
    /// `task.triage_list` — the triage inbox (D238), in one read: every
    /// proposal oldest first with the tool its `add` event names (`client`)
    /// and the task its `derived_from` link points at (`discovered_from`).
    /// Params: `limit` (default and ceiling as `task.list`'s), `offset`.
    /// Answers `{tasks, total, next_offset}`; `next_offset` is null on the
    /// last page.
    pub fn task_triage_list(&self, p: &Value) -> Result<Value, ApiError> {
        let limit = resolve_task_list_limit(p)?;
        let offset = opt_u64(p, "offset")?.unwrap_or(0);
        let total: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM tasks WHERE status = 'triage'",
            [],
            |r| r.get(0),
        )?;
        let mut stmt = self.conn.prepare(
            "SELECT t.short_id, t.title, t.created, \
                 (SELECT e.payload FROM events e \
                   WHERE e.entity_id = t.id AND e.op = 'add' ORDER BY e.id LIMIT 1), \
                 o.short_id, o.title \
             FROM tasks t \
             LEFT JOIN links l ON l.id = \
                 (SELECT l2.id FROM links l2 WHERE l2.from_type = 'task' AND l2.from_id = t.id \
                   AND l2.to_type = 'task' AND l2.relation = 'derived_from' ORDER BY l2.id LIMIT 1) \
             LEFT JOIN tasks o ON o.id = l.to_id \
             WHERE t.status = 'triage' \
             ORDER BY t.short_id LIMIT ?1 OFFSET ?2",
        )?;
        let rows = stmt.query_map(params![limit as i64, offset as i64], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<i64>>(4)?,
                r.get::<_, Option<String>>(5)?,
            ))
        })?;
        let mut tasks = Vec::new();
        for row in rows {
            let (short_id, title, created, add, origin_id, origin_title) = row?;
            let client = add
                .and_then(|a| serde_json::from_str::<Value>(&a).ok())
                .and_then(|a| a["client"].as_str().map(str::to_string));
            let discovered_from = origin_id
                .map(|id| json!({ "short_id": id, "title": origin_title }))
                .unwrap_or(Value::Null);
            tasks.push(json!({
                "short_id": short_id,
                "title": title,
                "created": created,
                "client": client,
                "discovered_from": discovered_from,
            }));
        }
        let shown = offset as i64 + tasks.len() as i64;
        Ok(json!({
            "tasks": tasks,
            "total": total,
            "next_offset": if shown < total { json!(shown) } else { Value::Null },
        }))
    }
}
