//! Active tasks nobody made progress on (D359), read from the event log.
//!
//! Nothing here writes: tasqx points such a task out and leaves it, its claim
//! and its tracked time as they are.

use std::sync::Arc;

use jiff::SignedDuration;

use super::holder::shown_starter;
use super::list::ReadScope;
use super::list_window::{ListRow, ListScope};
use super::*;

/// How long an active task may be silent before it is pointed out, when
/// nothing sets it (`tasks.stalled_after` in the CLI's settings).
pub const DEFAULT_STALLED_AFTER: SignedDuration = SignedDuration::from_hours(24);

/// The keys a list row has only when its task is stalled.
const STALLED_KEYS: [&str; 2] = ["stalled_since", "started_by"];

/// How many stalled tasks are named; `total` counts them all.
const NAMED: usize = 3;

/// The ops that say nothing about progress: a lease that was prolonged or given
/// up, and what tasqx or a hook records by itself. Every other op on a task is
/// somebody working on it.
const NOT_PROGRESS: [&str; 11] = [
    "renew",
    "release",
    "briefed",
    "reminded",
    "git.ref",
    "import",
    "tag.normalize",
    "token.add",
    "token.correct",
    "token.remove",
    "tokens.attributed",
];

/// The stalled tasks of a store by id, each with when its last progress was.
/// Shared, so the reads of one call use one answer.
pub(crate) type StalledTasks = Arc<HashMap<String, String>>;

/// Every active task with when its clock started, once per event that shows
/// progress. One statement: `idx_tasks_status` finds the few active tasks and
/// `idx_events_entity_id` the log of each.
///
/// The times are compared as instants after the read and not by SQL: an import
/// keeps the text it was given, with any offset or none that can be read, and
/// neither `ts` as text nor the order of `id` is the order of time.
fn progress_sql() -> String {
    format!(
        "SELECT t.id, t.active_since, e.ts FROM tasks t \
         LEFT JOIN events e ON e.entity_id = t.id AND e.op NOT IN ('{}') \
         WHERE t.status = '{}'",
        NOT_PROGRESS.join("', '"),
        Status::Active.as_str()
    )
}

/// The instant in column `i`, `None` when there is none that can be read.
fn instant_at(row: &rusqlite::Row<'_>, i: usize) -> Option<Timestamp> {
    parse_ts(row.get_ref(i).ok()?.as_str().ok()?)
}

/// Whose a stalled task is to settle, in the order they are named.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Standing {
    /// The caller's: its live claim, or no live claim and its clock.
    Own,
    /// Nobody holds it, and the caller cannot be shown to have started the clock.
    Loose,
    /// Under somebody else's live claim.
    Theirs,
}

/// [`Standing`] of a `task.list` row. A row without `started_by` has a clock
/// whose start is not in the log, and that is nobody's own.
fn standing(row: &Value, caller: &str) -> Standing {
    match row["claimed_by"].as_str() {
        Some(who) if who == caller => Standing::Own,
        Some(_) => Standing::Theirs,
        None if row["started_by"] == caller => Standing::Own,
        None => Standing::Loose,
    }
}

/// The stalled ones of `rows` (`task.list` rows with `stalled_since`), `None`
/// when no row is: how many, and the few to name. The caller's own come first,
/// then those nobody holds, then those under somebody else's live claim; within
/// each the longest silent.
///
/// `own` says whether the caller may settle the task. `claimed_by` is somebody
/// ELSE's live claim. `started_by` is who started the clock, null when a claim
/// says whose the task is or the log does not hold that start. `_rev` is the
/// revision all of this was read at, for the call that settles the task.
#[must_use]
pub fn stalled_of(rows: &[Value], caller: &str) -> Option<Value> {
    let mut stalled: Vec<_> = rows
        .iter()
        .filter_map(|row| {
            let since = parse_ts(row["stalled_since"].as_str()?)?;
            Some((standing(row, caller), since, row["short_id"].as_i64(), row))
        })
        .collect();
    stalled.sort_by_key(|(standing, since, short_id, _)| (*standing, *since, *short_id));
    let named: Vec<Value> = stalled.iter().take(NAMED).map(named_row).collect();
    (!named.is_empty()).then(|| json!({ "total": stalled.len(), "tasks": named }))
}

fn named_row((standing, _, _, row): &(Standing, Timestamp, Option<i64>, &Value)) -> Value {
    let claimed_by = match standing {
        Standing::Theirs => &row["claimed_by"],
        _ => &Value::Null,
    };
    json!({
        "short_id": row["short_id"], "title": row["title"],
        "stalled_since": row["stalled_since"], "own": *standing == Standing::Own,
        "claimed_by": claimed_by, "started_by": row["started_by"],
        "_rev": row["_rev"],
    })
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
    /// last progress was. The setting comes first: off reads no history.
    pub(super) fn stalled_tasks(&self, now: Timestamp) -> Result<StalledTasks, ApiError> {
        let Some(after) = (self.stalled_after)() else {
            return Ok(StalledTasks::default());
        };
        let silent = self.last_progress()?.into_iter();
        let silent = silent.filter(|(_, last)| now.duration_since(*last) > after);
        Ok(Arc::new(
            silent.map(|(id, last)| (id, last.to_string())).collect(),
        ))
    }

    /// When every active task last made progress. One whose history did not
    /// travel with it counts from when its clock started.
    fn last_progress(&self) -> Result<HashMap<String, Timestamp>, ApiError> {
        let mut stmt = self.conn.prepare_cached(&progress_sql())?;
        let mut rows = stmt.query([])?;
        let mut last: HashMap<String, Timestamp> = HashMap::new();
        while let Some(row) = rows.next()? {
            let seen = instant_at(row, 2).max(instant_at(row, 1));
            let (Some(seen), id) = (seen, row.get_ref(0)?) else {
                continue;
            };
            let id = id.as_str().map_err(rusqlite::Error::from)?;
            match last.get_mut(id) {
                Some(at) => *at = seen.max(*at),
                None => {
                    last.insert(id.to_string(), seen);
                }
            }
        }
        Ok(last)
    }

    /// What a parsed filter needs from the store before it is evaluated: its
    /// project names checked, and the stalled tasks if it asks for them and was
    /// not handed them.
    pub(in crate::engine) fn settle_filter(
        &self,
        filter: &mut Filter,
        now: Timestamp,
    ) -> Result<(), ApiError> {
        validate_filter_projects(self.conn(), filter)?;
        if filter.mentions_stalled() && !filter.knows_stalled() {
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
        let named = |k: &String| STALLED_KEYS.contains(&k.as_str());
        let wanted = fields.is_none_or(|keys| keys.iter().any(named));
        if wanted && !filter.knows_stalled() && filter.can_match_status(Status::Active) {
            filter.set_stalled(self.stalled_tasks(now)?);
        }
        Ok(())
    }

    /// The `started_by` of a stalled row under no live claim ([`shown_starter`]):
    /// `None` for any other row.
    pub(super) fn stalled_starter(
        &self,
        filter: &Filter,
        (snapshot, _, claim): &ListRow,
    ) -> Result<Option<String>, ApiError> {
        let id = &snapshot.task.id;
        if claim.is_some() || filter.stalled_since(id).is_none() {
            return Ok(None);
        }
        shown_starter(&self.conn, id)
    }

    /// `task.next`'s `stalled`: the stalled tasks in the caller's scope, `None`
    /// when there are none. All of them are ranked and counted, and an archived
    /// project's are left out as the working set leaves them out (D215).
    pub(super) fn stalled_for_next(
        &self,
        scope: &str,
        caller: &str,
        stalled: &StalledTasks,
    ) -> Result<Option<Value>, ApiError> {
        if stalled.is_empty() {
            return Ok(None);
        }
        let text = match scope {
            "" => "@stalled".to_string(),
            scope => format!("@stalled and ({scope})"),
        };
        let now = crate::clock::now();
        let mut filter = Filter::parse(&text, now).map_err(ApiError::bad_request)?;
        filter.set_stalled(Arc::clone(stalled));
        let _snapshot = ReadScope::open(&self.conn)?;
        let shelved = self.shelved_projects(&filter)?;
        filter.shelve(shelved.clone());
        let scope = ListScope {
            filter: &filter,
            choosing_for: None,
            now,
        };
        let window = self.lean_window(&scope, &[], 0, usize::MAX)?;
        let mut rows = self.lean_page(&window, now, false)?;
        rows.retain(|(s, ..)| s.task.project.as_ref().is_none_or(|p| !shelved.contains(p)));
        let rows = rows.iter().map(|row| self.reminder_row(&filter, row));
        Ok(stalled_of(&rows.collect::<Result<Vec<_>, _>>()?, caller))
    }

    /// The keys of a list row [`stalled_of`] reads.
    fn reminder_row(&self, filter: &Filter, row: &ListRow) -> Result<Value, ApiError> {
        let (snapshot, _, claim) = row;
        let task = &snapshot.task;
        Ok(json!({
            "short_id": task.short_id, "title": task.title, "_rev": task.rev,
            "stalled_since": filter.stalled_since(&task.id),
            "claimed_by": claim.as_ref().map(|(by, _)| by),
            "started_by": self.stalled_starter(filter, row)?,
        }))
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
        let sql = format!("EXPLAIN QUERY PLAN {}", progress_sql());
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
