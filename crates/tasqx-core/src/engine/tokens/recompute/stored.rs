//! What the store holds before a recompute: the log-parse rows, and the order
//! their tasks banked in.

use rusqlite::Row;

use super::*;
use crate::tokens::{SOURCE_LOG_PARSE, SOURCE_SELF_REPORT};

/// One stored log-parse measurement row, as [`Engine::token_recompute`] reads
/// it back for the before/after report and the unchanged check. Carries its
/// own `id` (#220) so the `channel_conflict` and `downgraded` write arms —
/// neither of which mints a fresh measurement row — can still name exactly
/// which row they touched in the audit event, the way the `recomputed` arm's
/// freshly-inserted row always could.
pub(super) struct StoredLogParse {
    pub(super) id: String,
    pub(super) tool: String,
    pub(super) input: i64,
    pub(super) output: i64,
    pub(super) cache_read: i64,
    pub(super) cache_creation: i64,
    pub(super) confidence: String,
}

impl StoredLogParse {
    /// Map a [`TOKEN_COLS`] row starting at column `base`, the way
    /// [`measurement_from_row`] does.
    fn from_row(row: &Row, base: usize) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(base)?,
            tool: row.get(base + 1)?,
            input: row.get(base + 4)?,
            output: row.get(base + 5)?,
            cache_read: row.get(base + 6)?,
            cache_creation: row.get(base + 7)?,
            confidence: row.get(base + 8)?,
        })
    }
}

/// Whether one `tokens.attributed` marker payload recorded a MEASUREMENT —
/// the bank instant [`Engine::token_recompute`]'s replay orders on — as
/// opposed to an empty (found=false) `{"samples": 0}` marker or a recompute
/// downgrade note. Every current banking shape carries the measurement row id
/// in `measurement`; older shapes at least carried non-zero `totals`, so both
/// spellings count.
fn marker_banked_measurement(payload: &str) -> bool {
    let Ok(v) = serde_json::from_str::<Value>(payload) else {
        return false;
    };
    if v.get("measurement").is_some_and(|m| !m.is_null()) {
        return true;
    }
    v.get("totals").is_some_and(|t| {
        [
            "input_tokens",
            "output_tokens",
            "cache_read_tokens",
            "cache_creation_tokens",
        ]
        .iter()
        .any(|k| t.get(k).and_then(Value::as_i64).unwrap_or(0) > 0)
    })
}

/// A task id mapped to one `events` rowid.
type RowidByTask = HashMap<String, i64>;

impl Engine {
    /// Every task's stored log-parse rows, oldest first per task — by `id`,
    /// the UUIDv7 that is creation order, never by the `created` text (D142).
    pub(super) fn stored_log_parse_rows(
        &self,
    ) -> Result<HashMap<String, Vec<StoredLogParse>>, ApiError> {
        let mut stored: HashMap<String, Vec<StoredLogParse>> = HashMap::new();
        let mut stmt = self.conn.prepare(&format!(
            "SELECT task_id, {TOKEN_COLS} FROM token_usage \
                 WHERE source = ?1 ORDER BY id"
        ))?;
        let rows = stmt.query_map(params![SOURCE_LOG_PARSE], |r| {
            Ok((r.get::<_, String>(0)?, StoredLogParse::from_row(r, 1)?))
        })?;
        for r in rows {
            let (task_id, row) = r?;
            stored.entry(task_id).or_default().push(row);
        }
        Ok(stored)
    }

    /// Per task, the rowid of the earliest `tokens.attributed` marker that
    /// banked a measurement, and of the earliest marker of any kind.
    pub(super) fn first_marker_rowids(&self) -> Result<(RowidByTask, RowidByTask), ApiError> {
        let mut first_bank: HashMap<String, i64> = HashMap::new();
        let mut first_marker: HashMap<String, i64> = HashMap::new();
        let mut stmt = self.conn.prepare(
            "SELECT entity_id, rowid, payload FROM events \
             WHERE op = 'tokens.attributed' ORDER BY rowid",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, Option<String>>(2)?,
            ))
        })?;
        for r in rows {
            let (task_id, rowid, payload) = r?;
            first_marker.entry(task_id.clone()).or_insert(rowid);
            if payload.as_deref().is_some_and(marker_banked_measurement) {
                first_bank.entry(task_id).or_insert(rowid);
            }
        }
        Ok((first_bank, first_marker))
    }

    /// The distinct `task_id`s `sql` selects with the self-report source as
    /// its `?1`.
    pub(super) fn task_ids_by_source(&self, sql: &str) -> Result<HashSet<String>, ApiError> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(params![SOURCE_SELF_REPORT], |r| r.get::<_, String>(0))?;
        let mut ids = HashSet::new();
        for r in rows {
            ids.insert(r?);
        }
        Ok(ids)
    }
}
