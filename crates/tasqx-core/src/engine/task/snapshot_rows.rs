//! The rows and the SQL a snapshot load is built from.

use super::*;

/// A task row as the snapshot loader reads it: the task, its `spawned_from`
/// (D170) and its claim pair (D236), all from one statement.
type SnapshotRow = (Task, Option<String>, Option<(String, String)>);

/// What [`Engine::load_snapshot_base`] reads: the rows, each task's tags, and
/// the ids of the blocked tasks.
type SnapshotBase = (
    Vec<SnapshotRow>,
    HashMap<String, Vec<String>>,
    HashSet<String>,
);

/// ` {kw} <col is none of skip>`, or nothing when `skip` is empty.
///
/// Never `IN` the statuses kept: a stored status no variant spells is read as
/// `pending` (storage/task_row.rs), so only a named status may be left out.
///
/// Spelled as the ranges between the skipped names, not as `NOT IN (...)`
/// (#94). Both select the same rows: the column is `NOT NULL`, and any value
/// that is none of the names sorts below the first, between two, or above
/// the last, whatever its type. SQLite can search `idx_tasks_status` for each
/// range, where it plans `NOT IN` as a scan of every task, so a store's
/// closed history was stepped over on every `next`.
pub(super) fn not_skipped(skip: &[Status], kw: &str, col: &str) -> String {
    let mut names: Vec<&str> = skip.iter().map(|s| s.as_str()).collect();
    if names.is_empty() {
        return String::new();
    }
    // `BINARY` order, which is byte order: the names are bare lowercase ASCII
    // words (`Status::sql_in_list` asserts it), so they need no escaping.
    names.sort_unstable();
    names.dedup();
    let mut ranges = vec![format!("{col} < '{}'", names[0])];
    for pair in names.windows(2) {
        ranges.push(format!("({col} > '{}' AND {col} < '{}')", pair[0], pair[1]));
    }
    ranges.push(format!("{col} > '{}'", names[names.len() - 1]));
    format!(" {kw} ({})", ranges.join(" OR "))
}

/// The full task rows `where_clause` selects, with `spawned_from` and the
/// claim pair after `TASK_COLS`.
pub(super) fn snapshot_rows_sql(where_clause: &str) -> String {
    format!("SELECT {TASK_COLS}, spawned_from, claimed_by, claim_expires FROM tasks{where_clause}")
}

/// Every tag of every task whose stored status is not in `skip`, in
/// `task_id, name` order.
pub(super) fn tag_join_sql(skip: &[Status]) -> String {
    format!(
        "SELECT tt.task_id, t.name FROM task_tags tt \
         JOIN tags t ON t.id = tt.tag_id{} ORDER BY tt.task_id, t.name",
        match skip {
            [] => String::new(),
            _ => format!(
                " WHERE tt.task_id IN (SELECT id FROM tasks{})",
                not_skipped(skip, "WHERE", "status")
            ),
        },
    )
}

/// `(task_id, tag)` rows, already in `task_id, name` order, grouped per task.
fn group_tags(
    rows: impl Iterator<Item = rusqlite::Result<(String, String)>>,
) -> Result<HashMap<String, Vec<String>>, ApiError> {
    let mut tags: HashMap<String, Vec<String>> = HashMap::new();
    for row in rows {
        let (task_id, tag) = row?;
        tags.entry(task_id).or_default().push(tag);
    }
    Ok(tags)
}

impl Engine {
    /// The task rows and the blocked set, which every snapshot load reads
    /// ([`SnapshotParts::BASE_STATEMENTS`]), and the tags when `with_tags`,
    /// each leaving out the tasks whose stored status is in `skip`. Counts
    /// each statement it runs into `statements`.
    pub(super) fn load_snapshot_base(
        &self,
        now: Timestamp,
        skip: &[Status],
        with_tags: bool,
        statements: &mut usize,
    ) -> Result<SnapshotBase, ApiError> {
        // `spawned_from` (D170) rides on this statement rather than adding one:
        // it is a column of the same row, read after `TASK_COLS` so every
        // positional index `map_task_row_at` reads is untouched.
        // D236's claim pair rides on it the same way.
        *statements += 1;
        let tasks = self.snapshot_rows(&not_skipped(skip, "WHERE", "status"), [], now)?;

        let tags = if with_tags {
            *statements += 1;
            self.tag_join(skip)?
        } else {
            HashMap::new()
        };

        *statements += 1;
        let blocked = self.blocked_ids(skip)?;
        Ok((tasks, tags, blocked))
    }

    /// The full task rows `where_clause` selects, each with its
    /// `spawned_from` and claim pair, classified at `now`.
    pub(super) fn snapshot_rows(
        &self,
        where_clause: &str,
        params: impl rusqlite::Params,
        now: Timestamp,
    ) -> Result<Vec<SnapshotRow>, ApiError> {
        let ncols = TASK_COLS.split(',').count();
        let mut stmt = self.conn.prepare(&snapshot_rows_sql(where_clause))?;
        let rows = stmt.query_map(params, |r| {
            let by: Option<String> = r.get(ncols + 1)?;
            let until: Option<String> = r.get(ncols + 2)?;
            Ok((map_task_row_at(r, now)?, r.get(ncols)?, by.zip(until)))
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Every task's tags in name order, leaving out the tasks whose stored
    /// status is in `skip`.
    pub(super) fn tag_join(
        &self,
        skip: &[Status],
    ) -> Result<HashMap<String, Vec<String>>, ApiError> {
        let mut stmt = self.conn.prepare(&tag_join_sql(skip))?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        group_tags(rows)
    }

    /// The ids of the blocked tasks, leaving out the tasks whose stored status
    /// is in `skip`.
    pub(super) fn blocked_ids(&self, skip: &[Status]) -> Result<HashSet<String>, ApiError> {
        // The same predicate the per-task readers take — literally, from
        // `unmet_blocker_source` (D145) — so a dependent already
        // `done`/`cancelled` is never blocked here either, no matter what
        // its blocker's status is. What differs is the SELECT: one
        // statement classifying every task at once, because a query per
        // row is the D70 cost this snapshot exists to avoid, which is why
        // this reader appends its own `SELECT DISTINCT` rather than
        // calling `unmet_blockers` per task.
        let mut stmt = self.conn.prepare(&format!(
            "SELECT DISTINCT d.task_id {}{}",
            Self::unmet_blocker_source(),
            not_skipped(skip, "AND", "self.status")
        ))?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut blocked = HashSet::new();
        for row in rows {
            blocked.insert(row?);
        }
        Ok(blocked)
    }

    /// The tags of the tasks `ids` names, per task id and in name order: the
    /// same rows the snapshot load's tag join gives those tasks, in one
    /// statement (#13).
    pub(super) fn tags_of<'a>(
        &self,
        ids: impl Iterator<Item = &'a str>,
    ) -> Result<HashMap<String, Vec<String>>, ApiError> {
        let ids = serde_json::to_string(&ids.collect::<Vec<_>>())
            .map_err(|e| ApiError::internal(e.to_string()))?;
        let mut stmt = self.conn.prepare(
            "SELECT tt.task_id, t.name FROM task_tags tt \
             JOIN tags t ON t.id = tt.tag_id \
             WHERE tt.task_id IN (SELECT value FROM json_each(?1)) \
             ORDER BY tt.task_id, t.name",
        )?;
        let rows = stmt.query_map([ids], |row| Ok((row.get(0)?, row.get(1)?)))?;
        group_tags(rows)
    }
}
