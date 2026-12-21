//! The lean read of `task.list`: scan few columns, then read the page (D272).

use super::lease::lease_is_live;
use super::list::unmatchable_stored_statuses;
use super::list_window::{live_claim_pair, sort_window, ListRow, ListScope};
use super::snapshot_rows::not_skipped;
use super::*;

/// The sort keys the lean `task.list` scan orders by (D272): each reads a
/// field the scan already holds as a number or reads anyway for urgency. Any
/// other key, a `depends_on` projection or a token sort takes the full read.
pub(super) const LEAN_SORT_KEYS: [&str; 4] = ["urgency", "short_id", "priority", "due"];

/// Column `i` as text read in place, `None` for SQL NULL. Any other type is
/// the error `Row::get::<_, Option<String>>` gives.
fn text_at<'r>(row: &'r rusqlite::Row<'_>, i: usize) -> rusqlite::Result<Option<&'r str>> {
    let value = row.get_ref(i)?;
    value.as_str_or_null().map_err(|_| {
        let name = row.as_ref().column_name(i).unwrap_or_default().to_string();
        rusqlite::Error::InvalidColumnType(i, name, value.data_type())
    })
}

/// [`text_at`] for a NOT NULL column: NULL is the error `Row::get::<_, String>`
/// gives.
fn required_text_at<'r>(row: &'r rusqlite::Row<'_>, i: usize) -> rusqlite::Result<&'r str> {
    text_at(row, i)?.ok_or_else(|| {
        let name = row.as_ref().column_name(i).unwrap_or_default().to_string();
        rusqlite::Error::InvalidColumnType(i, name, rusqlite::types::Type::Null)
    })
}

/// A `Task` carrying only what the lean sort keys and the final tiebreak read
/// (`urgency`, `short_id`, `priority`, `due`), so the scan orders candidates
/// with `compare_by` itself. Every other field is empty and never read: the
/// rows `task.list` returns are read whole afterwards.
fn sort_skeleton(
    short_id: i64,
    priority: Option<Priority>,
    due: Option<String>,
    urgency: f64,
) -> Task {
    Task {
        id: String::new(),
        short_id,
        title: String::new(),
        status: Status::Pending,
        status_raw: None,
        priority,
        project: None,
        due,
        scheduled: None,
        wait: None,
        estimate: None,
        recurrence: None,
        urgency,
        active_since: None,
        tracked_seconds: 0,
        rev: 0,
        created: String::new(),
        modified: String::new(),
        completed: None,
        remind: None,
        budget_tokens: None,
        delivered_annotation_id: None,
        tracked_adjustment_seconds: 0,
    }
}

/// What the lean scan hands `task.list`'s page read: the returned short ids in
/// order, how many rows matched, and the blocked set it classified them by.
pub(super) struct LeanWindow {
    page: Vec<i64>,
    pub(super) total: usize,
    blocked: HashSet<String>,
}

/// One scanned row decided the way the full read decides it: the stored
/// status through `effective_status` (an unreadable one reads as `pending`),
/// urgency from `score_at`, the live claim from `lease_is_live`, then D236's
/// choosing rule and the filter. A match yields its sort skeleton.
fn lean_match(
    row: &rusqlite::Row<'_>,
    scope: &ListScope<'_>,
    tags: &HashMap<String, Vec<String>>,
    blocked: &HashSet<String>,
    want_due: bool,
) -> Result<Option<Task>, ApiError> {
    let id = required_text_at(row, 0)?;
    let short_id: i64 = row.get(1)?;
    let stored = Status::parse(required_text_at(row, 2)?).unwrap_or(Status::Pending);
    let priority = text_at(row, 3)?.and_then(Priority::parse);
    let due = text_at(row, 5)?;
    let status = effective_status(stored, text_at(row, 7)?, text_at(row, 6)?, scope.now);
    let created = required_text_at(row, 8)?;
    let claimed_by = text_at(row, 11)?
        .zip(text_at(row, 12)?)
        .filter(|(_, until)| lease_is_live(until, scope.now))
        .map(|(by, _)| by);
    if scope
        .choosing_for
        .is_some_and(|caller| claimed_by.is_some_and(|by| by != caller))
    {
        return Ok(None);
    }
    let ctx = MatchCtx {
        status,
        priority,
        project: text_at(row, 4)?,
        tags: tags.get(id).map_or(&[], Vec::as_slice),
        due,
        completed: text_at(row, 9)?,
        blocked: blocked.contains(id),
        title: required_text_at(row, 10)?,
    };
    if !scope
        .filter
        .matches_with_claims(&ctx, &ClaimCtx { claimed_by })
    {
        return Ok(None);
    }
    let urgency = urgency::score_at(priority, due, created, scope.now);
    let due = if want_due {
        due.map(str::to_string)
    } else {
        None
    };
    Ok(Some(sort_skeleton(short_id, priority, due, urgency)))
}

/// The 13 columns `lean_match` reads, from every task whose stored status is
/// not in `skip` (D272).
pub(super) fn lean_scan_sql(skip: &[Status]) -> String {
    format!(
        "SELECT id, short_id, status, priority, project, due, scheduled, wait, created, \
         completed, title, claimed_by, claim_expires FROM tasks{}",
        not_skipped(skip, "WHERE", "status")
    )
}

impl Engine {
    /// D272: `task.list`'s window without a `Task` per candidate. One pass
    /// reads the columns the filter, the claim rule and urgency need, in place,
    /// and keeps a sort skeleton for each matching row; only the window is
    /// sorted, and only its rows are read whole ([`Engine::lean_page`]).
    pub(super) fn lean_window(
        &self,
        scope: &ListScope<'_>,
        sort_keys: &[SortKey],
        offset: usize,
        limit: usize,
    ) -> Result<LeanWindow, ApiError> {
        let skip = unmatchable_stored_statuses(scope.filter);
        let tags = if scope.filter.mentions_tags() {
            self.tag_join(&skip)?
        } else {
            HashMap::new()
        };
        let blocked = self.blocked_ids(&skip)?;
        let want_due = sort_keys.iter().any(|k| k.key == "due");
        let mut stmt = self.conn.prepare(&lean_scan_sql(&skip))?;
        let mut rows = stmt.query([])?;
        let mut matched: Vec<Task> = Vec::new();
        while let Some(row) = rows.next()? {
            if let Some(skeleton) = lean_match(row, scope, &tags, &blocked, want_due)? {
                matched.push(skeleton);
            }
        }
        let total = matched.len();
        sort_window(&mut matched, offset, limit, |a, b| {
            compare_by(a, b, 0, 0, sort_keys)
        });
        Ok(LeanWindow {
            page: matched.iter().map(|t| t.short_id).collect(),
            total,
            blocked,
        })
    }

    /// The rows `window.page` names, read whole and in that order, as
    /// `task.list` returns them: urgency at `now`, the page's tags, the blocked
    /// flag the scan used, and the live claim.
    ///
    /// `want_tags` false leaves every row's tags empty and the tag join unrun:
    /// for a `fields` projection that does not name `tags` (D275), which the
    /// chart scopes ask of every task in the store.
    pub(super) fn lean_page(
        &self,
        window: &LeanWindow,
        now: Timestamp,
        want_tags: bool,
    ) -> Result<Vec<ListRow>, ApiError> {
        let ids =
            serde_json::to_string(&window.page).map_err(|e| ApiError::internal(e.to_string()))?;
        let rows = self.snapshot_rows(
            " WHERE short_id IN (SELECT value FROM json_each(?1))",
            [ids],
            now,
        )?;
        let mut tags = if want_tags {
            self.tags_of(rows.iter().map(|(t, _, _)| t.id.as_str()))?
        } else {
            HashMap::new()
        };
        let mut by_short_id: HashMap<i64, TaskSnapshot> = rows
            .into_iter()
            .map(|(mut task, spawned_from, claim)| {
                task.urgency =
                    urgency::score_at(task.priority, task.due.as_deref(), &task.created, now);
                let snapshot = TaskSnapshot {
                    spawned_from,
                    claim,
                    read_at: now,
                    tags: tags.remove(&task.id).unwrap_or_default(),
                    blocked: window.blocked.contains(&task.id),
                    depends_on: Vec::new(),
                    annotations: Vec::new(),
                    checks: Vec::new(),
                    tokens: Vec::new(),
                    task,
                };
                (snapshot.task.short_id, snapshot)
            })
            .collect();
        Ok(window
            .page
            .iter()
            .filter_map(|sid| by_short_id.remove(sid))
            .map(|snapshot| {
                let claim = live_claim_pair(&snapshot);
                (snapshot, crate::tokens::TokenTotals::default(), claim)
            })
            .collect())
    }
}
