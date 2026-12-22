//! Active tasks nobody made progress on (D359), read from the event log.
//!
//! Nothing here writes: tasqx points such a task out and leaves it, its claim
//! and its tracked time as they are.

use jiff::SignedDuration;

use super::list::MAX_TASK_LIST_LIMIT;
use super::*;

/// How long an active task may be silent before it is pointed out, when
/// nothing sets it (`tasks.stalled_after` in the CLI's settings).
pub const DEFAULT_STALLED_AFTER: SignedDuration = SignedDuration::from_hours(24);

/// How many stalled tasks are named; `total` counts them all.
const NAMED: usize = 3;

/// The ops that say nothing about progress: a lease that was prolonged or given
/// up, and what tasqx or a hook records by itself. Every other op on a task is
/// somebody working on it.
const NOT_PROGRESS: [&str; 9] = [
    "renew",
    "release",
    "briefed",
    "reminded",
    "import",
    "tag.normalize",
    "token.add",
    "token.remove",
    "tokens.attributed",
];

/// Every active task with when its clock started and its last progress. One
/// statement: `idx_tasks_status` finds the few active tasks and
/// `idx_events_entity_id` the log of each. The largest `ts` and not the last
/// `id`: an imported event may carry an id that says nothing about its time. As
/// text, `ts` sorts wrong only within one second (D59), far below any bound here.
fn last_progress_sql() -> String {
    format!(
        "SELECT t.id, t.active_since, \
             (SELECT MAX(e.ts) FROM events e \
              WHERE e.entity_id = t.id AND e.op NOT IN ('{}')) \
         FROM tasks t WHERE t.status = '{}'",
        NOT_PROGRESS.join("', '"),
        Status::Active.as_str()
    )
}

/// The later of two stored instants, as its own text. A task whose history did
/// not travel with it counts from when its clock started.
fn later(a: Option<String>, b: Option<String>) -> Option<(Timestamp, String)> {
    [a, b]
        .into_iter()
        .flatten()
        .filter_map(|text| Some((parse_ts(&text)?, text)))
        .max_by_key(|(at, _)| *at)
}

/// The stalled ones of `rows` (`task.list` rows with `stalled_since`), `None`
/// when no row is: how many, and the few to name, longest silent first.
///
/// A task under somebody else's live claim comes last and names its holder in
/// `claimed_by`; the caller's own claim is not somebody else's, so it is null.
#[must_use]
pub fn stalled_of(rows: &[Value], caller: &str) -> Option<Value> {
    let mut stalled: Vec<_> = rows
        .iter()
        .filter_map(|row| {
            let since = row["stalled_since"].as_str()?;
            let other = row["claimed_by"].as_str().filter(|who| *who != caller);
            Some((other.is_some(), parse_ts(since), row, other))
        })
        .collect();
    stalled.sort_by_key(|(theirs, since, row, _)| (*theirs, *since, row["short_id"].as_i64()));
    let named: Vec<Value> = stalled
        .iter()
        .take(NAMED)
        .map(|(_, _, row, other)| {
            json!({
                "short_id": row["short_id"], "title": row["title"],
                "stalled_since": row["stalled_since"], "claimed_by": other,
            })
        })
        .collect();
    (!named.is_empty()).then(|| json!({ "total": stalled.len(), "tasks": named }))
}

impl Engine {
    /// Read the bound from `after` instead of [`DEFAULT_STALLED_AFTER`]: `None`
    /// turns the whole thing off. A function, called when a read needs it, so a
    /// long-running daemon or MCP server follows a changed setting.
    #[must_use]
    pub fn with_stalled_after(mut self, after: fn() -> Option<SignedDuration>) -> Engine {
        self.stalled_after = after;
        self
    }

    /// The active tasks silent for longer than the setting, each with when its
    /// last progress was.
    fn stalled_tasks(&self, now: Timestamp) -> Result<HashMap<String, String>, ApiError> {
        let mut stmt = self.conn.prepare_cached(&last_progress_sql())?;
        let active = stmt
            .query_map([], |r| Ok((r.get(0)?, later(r.get(1)?, r.get(2)?))))?
            .collect::<Result<Vec<(String, _)>, _>>()?;
        if active.is_empty() {
            return Ok(HashMap::new());
        }
        let Some(after) = (self.stalled_after)() else {
            return Ok(HashMap::new());
        };
        Ok(active
            .into_iter()
            .filter_map(|(id, last)| last.map(|(at, text)| (id, at, text)))
            .filter(|(_, at, _)| now.duration_since(*at) > after)
            .map(|(id, _, text)| (id, text))
            .collect())
    }

    /// What a parsed filter needs from the store before it is evaluated: its
    /// project names checked, and the stalled tasks if it asks for them.
    pub(in crate::engine) fn settle_filter(
        &self,
        filter: &mut Filter,
        now: Timestamp,
    ) -> Result<(), ApiError> {
        validate_filter_projects(self.conn(), filter)?;
        if filter.mentions_stalled() {
            filter.set_stalled(self.stalled_tasks(now)?);
        }
        Ok(())
    }

    /// The same for the rows a list returns, which carry `stalled_since` unless
    /// `fields` leaves it out or no active task can match.
    pub(super) fn settle_rows(
        &self,
        filter: &mut Filter,
        fields: Option<&Vec<String>>,
        now: Timestamp,
    ) -> Result<(), ApiError> {
        let wanted = fields.is_none_or(|keys| keys.iter().any(|k| k == "stalled_since"));
        if wanted && !filter.knows_stalled() && filter.can_match_status(Status::Active) {
            filter.set_stalled(self.stalled_tasks(now)?);
        }
        Ok(())
    }

    /// `task.next`'s `stalled`: the stalled tasks in the caller's scope, `None`
    /// when there are none.
    pub(super) fn stalled_for_next(
        &self,
        scope: &str,
        caller: &str,
    ) -> Result<Option<Value>, ApiError> {
        if self.stalled_tasks(crate::clock::now())?.is_empty() {
            return Ok(None);
        }
        let filter = if scope.is_empty() {
            "@stalled".to_string()
        } else {
            format!("@stalled and ({scope})")
        };
        let listed = self.task_list(&json!({
            "filter": filter, "limit": MAX_TASK_LIST_LIMIT,
            "fields": ["short_id", "title", "stalled_since", "claimed_by"],
        }))?;
        let rows = listed["tasks"].as_array().map_or(&[][..], Vec::as_slice);
        Ok(stalled_of(rows, caller))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_quiet_op_is_one_this_engine_writes() {
        let known = |op: &str| {
            UNDOABLE_OPS.contains(&op) || NOT_UNDOABLE.iter().any(|(name, _)| *name == op)
        };
        for op in NOT_PROGRESS {
            assert!(known(op), "{op} is no op of the event log");
        }
    }

    #[test]
    fn the_read_finds_tasks_and_events_by_their_indexes() {
        let e = Engine::open_in_memory().unwrap();
        let sql = format!("EXPLAIN QUERY PLAN {}", last_progress_sql());
        let mut stmt = e.conn.prepare(&sql).unwrap();
        let plan: Vec<String> = stmt
            .query_map([], |r| r.get(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let plan = plan.join("\n");
        assert!(plan.contains("idx_tasks_status"), "{plan}");
        assert!(plan.contains("idx_events_entity"), "{plan}");
        assert!(!plan.contains("SCAN"), "{plan}");
    }
}
