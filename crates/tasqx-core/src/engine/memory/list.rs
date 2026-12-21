//! `memory.list`: the docs, newest-modified first.

use super::search_params::include_unscoped_flag;
use super::*;

impl Engine {
    /// `memory.list` — browse memory docs without already knowing a literal
    /// word inside one (#133). Params: `limit`, `offset`, optional `project`
    /// (#134), optional `standing` (#101). Newest-modified-first by default —
    /// the recency a caller browsing "what's in here" wants, and the same axis
    /// `memory.update` moves a doc along.
    ///
    /// Same `{count, total, next_offset}` shape as `task.list` (D70):
    /// `total` is matched rows before the window, `next_offset` is the value
    /// to pass back to keep walking and is `null` once nothing is left. This
    /// is the browse counterpart to `memory.search` — that one requires a
    /// query, this one requires none.
    pub fn memory_list(&self, p: &Value) -> Result<Value, ApiError> {
        let project = opt_str_nonempty(p, "project")?;
        // #101/D156: omitted lists every doc, `true` only the standing ones,
        // `false` only the rest — a filter, not a sort, so "what is standing
        // here?" is one call whose answer does not depend on recency.
        let standing = opt_bool(p, "standing")?;
        // D250: `include_unscoped` adds the no-project docs to one project's;
        // `unscoped_only` lists only them. Omitted `project` stays whole-store.
        let unscoped_only = opt_bool(p, "unscoped_only")?.unwrap_or(false);
        if unscoped_only && project.is_some() {
            return Err(ApiError::bad_request(
                "`unscoped_only` lists documents that have no project, so it cannot be \
                 combined with `project`",
            ));
        }
        if unscoped_only && opt_bool(p, "include_unscoped")?.unwrap_or(false) {
            return Err(ApiError::bad_request(
                "`unscoped_only` cannot be combined with `include_unscoped`",
            ));
        }
        let include_unscoped = include_unscoped_flag(p, project.is_some())?;
        let offset = opt_u64(p, "offset")?.unwrap_or(0);
        let offset_i64 = i64::try_from(offset).map_err(|_| {
            ApiError::bad_request(format!(
                "`offset` must be at most {}, or omitted for the default",
                i64::MAX
            ))
        })?;
        let limit = opt_u64(p, "limit")?;
        let limit_i64 = match limit {
            Some(n) => Some(i64::try_from(n).map_err(|_| {
                ApiError::bad_request(format!(
                    "`limit` must be at most {}, or omitted for the default",
                    i64::MAX
                ))
            })?),
            None => None,
        };

        // Two independent narrowings, so the clause is assembled from
        // whichever were given rather than enumerated as four cases. The
        // `standing` half is a literal and not a bound param: it is already a
        // decided bool here, and binding it would put the flag in the param
        // list of every statement, including the calls that name none.
        let mut conds: Vec<&str> = Vec::new();
        if project.is_some() {
            conds.push(if include_unscoped {
                "(project = :project OR project IS NULL)"
            } else {
                "project = :project"
            });
        }
        if unscoped_only {
            conds.push("project IS NULL");
        }
        if let Some(flag) = standing {
            conds.push(if flag { "standing = 1" } else { "standing = 0" });
        }
        let where_clause = if conds.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", conds.join(" AND "))
        };
        let count_sql = format!("SELECT COUNT(*) FROM docs {where_clause}");
        // Newest-modified first (D115 #133), `id DESC` as the tiebreak two
        // docs written the same instant still need so they list in one
        // deterministic order (UUIDv7 ids sort chronologically, so it is
        // also a secondary recency signal, not an arbitrary one) — the same
        // reasoning `task.list`'s `compare_by` always ends on a tiebreak.
        // It settles tie order only: a doc updated between two OFFSET pages
        // still moves across the boundary, as on any offset-paged list.
        //
        // The key is `modified` with its `Z` stripped, not the column itself
        // (D144). `util::now` prints a variable-length fractional second —
        // trailing zeros trimmed, absent at a whole second — and under
        // BINARY collation `'Z'` sorts above `'.'` and every digit, so
        // `...10Z` > `...10.9Z` and `...10.12Z` > `...10.123Z`: an older doc
        // above a newer one. Without the terminator a trimmed decimal
        // fraction compares correctly as a plain prefix string (`10` <
        // `10.9`, `10.12` < `10.123`). `id` alone cannot replace it, unlike
        // D142's annotations: `modified` moves on `memory.update` and on an
        // import that replaces by source, and this list promises to show
        // that.
        let row_sql = format!(
            "SELECT id, title, source, project, created, modified, rev, \
                    substr(body, 1, 160) AS preview, length(body) AS body_len, standing \
             FROM docs {where_clause} \
             ORDER BY rtrim(modified, 'Z') DESC, id DESC \
             LIMIT :limit OFFSET :offset"
        );

        let named: Vec<(&str, &dyn rusqlite::ToSql)> = match &project {
            Some(proj) => vec![(":project", proj)],
            None => vec![],
        };
        let total: i64 = self
            .conn
            .query_row(&count_sql, named.as_slice(), |r| r.get(0))?;

        let mut row_params = named.clone();
        // `LIMIT -1` is SQLite's own "unlimited" spelling, used because the
        // param binder needs a concrete value: `limit` omitted must return
        // everything from `offset` on, mirroring `task.list`'s `Option<u64>`
        // without a limit clause at all — sending 0 or a negative literal
        // instead would either answer nothing or (per `memory_search`'s own
        // comment above) answer everything for the wrong reason.
        let limit_bound: i64 = limit_i64.unwrap_or(-1);
        row_params.push((":limit", &limit_bound));
        row_params.push((":offset", &offset_i64));

        let mut stmt = self.conn.prepare(&row_sql)?;
        let rows = stmt.query_map(row_params.as_slice(), |r| {
            let body_len: i64 = r.get(8)?;
            let preview: String = r.get(7)?;
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "title": r.get::<_, String>(1)?,
                "source": r.get::<_, Option<String>>(2)?,
                "project": r.get::<_, Option<String>>(3)?,
                "created": r.get::<_, String>(4)?,
                "modified": r.get::<_, String>(5)?,
                "_rev": r.get::<_, i64>(6)?,
                "body_preview": preview,
                "body_truncated": body_len > 160,
                // #101: every row says so, filtered or not — a browse page
                // that carried the flag only when it was asked to filter on
                // it could not show which of a mixed page is standing.
                "standing": r.get::<_, i64>(9)? != 0,
            }))
        })?;
        let docs: Vec<Value> = rows.collect::<Result<_, _>>()?;

        let next_offset = if limit_i64 == Some(0) {
            Value::Null
        } else {
            match offset + docs.len() as u64 {
                reached if (reached as i64) < total => json!(reached),
                _ => Value::Null,
            }
        };

        Ok(json!({
            "count": docs.len(),
            "total": total,
            "next_offset": next_offset,
            "docs": docs,
        }))
    }
}
