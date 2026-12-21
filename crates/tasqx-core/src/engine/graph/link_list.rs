//! `link.list` and `link.remove`.

use super::*;

/// `link.list`'s page when the caller names no `limit`, and the ceiling on one
/// they do — `task.list`'s pair of numbers, for its reasons.
const LINK_LIST_LIMIT: u64 = 100;

const LINK_LIST_MAX: u64 = 1000;

impl Engine {
    /// `link.remove` — delete one link by its own id. Params: `id`.
    ///
    /// By the link's id and not by its endpoints: the endpoints plus the
    /// relation do identify it, but a caller who has just listed the links is
    /// holding the id, and naming three things where one will do is three
    /// chances to name the wrong edge.
    ///
    /// An unknown id is `not_found`, including the second removal of a link
    /// this call already took: there is nothing left to remove either way, and
    /// answering ok would be the unfalsifiable write D33 refuses — the reasoning
    /// `tag.remove` applies to a tag the task never had.
    ///
    /// The event names the edge as well as the id (D197): another store may
    /// hold the same edge under an id of its own (D181's twin), and a merge
    /// that carries this removal finds that row by its ends and relation.
    pub fn link_remove(&self, p: &Value) -> Result<Value, ApiError> {
        let id = req_str(p, "id")?;
        let tx = self.begin_mutation()?;
        let edge: Option<(String, String, String)> = tx
            .query_row(
                "SELECT from_type || ':' || from_id, to_type || ':' || to_id, relation \
                 FROM links WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let removed = tx.execute("DELETE FROM links WHERE id = ?1", params![id])?;
        if removed == 0 {
            return Err(ApiError::not_found(
                format!(
                    "no link with id {id} — `link.list` names the links a node carries; nothing \
                     was removed."
                ),
                Some(json!({ "id": id })),
            ));
        }
        let (from, to, relation) = edge.unwrap_or_default();
        insert_event(
            &tx,
            Entity::Link,
            &id,
            "link.remove",
            &json!({ "id": id, "from": from, "to": to, "relation": relation }),
        )?;
        tx.commit()?;
        Ok(json!({ "id": id, "removed": true }))
    }

    /// `link.list` — the links a node carries, newest first. Params: `ref?`
    /// (a node reference), `relation?`, `limit?`, `offset?`.
    ///
    /// **Both directions.** A node's neighbourhood is what points AT it as much
    /// as what it points at, and a caller holding one id should not have to ask
    /// twice and merge the answers — so `ref` matches either endpoint. An
    /// omitted `ref` lists the store's links, which is what makes a bare call
    /// the way to see whether a store holds any at all.
    ///
    /// Ordered by `id` DESC, which is newest first because the ids are UUIDv7:
    /// unlike `memory.list`, no column here moves after the insert (a link is
    /// written once and deleted, never updated), so the id is both the
    /// tie-break and the recency key. Paged in the `task.list`/`memory.list`
    /// shape (D70): `total` is what matched before the window, `next_offset` is
    /// null once nothing is left.
    pub fn link_list(&self, p: &Value) -> Result<Value, ApiError> {
        let relation = opt_str_nonempty(p, "relation")?;
        if let Some(r) = &relation {
            if !LINK_RELATIONS.contains(&r.as_str()) {
                return Err(ApiError::bad_request(format!(
                    "relation must be one of {} (got {r:?})",
                    LINK_RELATIONS.join(", ")
                )));
            }
        }
        let offset = opt_u64(p, "offset")?.unwrap_or(0);
        let offset_i64 = i64::try_from(offset).map_err(|_| {
            ApiError::bad_request(format!(
                "`offset` must be at most {}, or omitted for the default",
                i64::MAX
            ))
        })?;
        // Clamped rather than refused, exactly as `task.list` clamps its own
        // page: an oversized `limit` is a caller asking for everything, and the
        // useful answer to that is the biggest page this method will serve.
        let limit = opt_u64(p, "limit")?
            .unwrap_or(LINK_LIST_LIMIT)
            .min(LINK_LIST_MAX) as i64;
        // Resolved against the live store, so `link.list {ref: 9999}` is a
        // `not_found` rather than an empty page — D27's collapse, where a typo
        // and a genuinely empty neighbourhood read identically.
        let node = match p.get("ref").filter(|v| !v.is_null()) {
            Some(r) => Some(self.parse_node_ref_on(&self.conn, r)?),
            None => None,
        };

        let mut conds: Vec<&str> = Vec::new();
        if node.is_some() {
            conds.push(
                "((from_type = :type AND from_id = :id) OR (to_type = :type AND to_id = :id))",
            );
        }
        if relation.is_some() {
            conds.push("relation = :relation");
        }
        let where_clause = match conds.is_empty() {
            true => String::new(),
            false => format!("WHERE {}", conds.join(" AND ")),
        };

        let (node_type, node_uuid) = match &node {
            Some((ty, id)) => (ty.as_str(), id.as_str()),
            None => ("", ""),
        };
        let mut named: Vec<(&str, &dyn rusqlite::ToSql)> = Vec::new();
        if node.is_some() {
            named.push((":type", &node_type));
            named.push((":id", &node_uuid));
        }
        if let Some(r) = &relation {
            named.push((":relation", r));
        }

        let total: i64 = self.conn.query_row(
            &format!("SELECT COUNT(*) FROM links {where_clause}"),
            named.as_slice(),
            |r| r.get(0),
        )?;

        let mut row_params = named.clone();
        row_params.push((":limit", &limit));
        row_params.push((":offset", &offset_i64));
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {LINK_COLS} FROM links {where_clause} \
             ORDER BY id DESC LIMIT :limit OFFSET :offset"
        ))?;
        let links: Vec<Value> = stmt
            .query_map(row_params.as_slice(), link_row)?
            .collect::<Result<_, _>>()?;

        let next_offset = match offset + links.len() as u64 {
            reached if !links.is_empty() && (reached as i64) < total => json!(reached),
            _ => Value::Null,
        };
        Ok(json!({
            "count": links.len(),
            "total": total,
            "next_offset": next_offset,
            "links": links,
        }))
    }
}
