//! `task.list`: a filtered, sorted page of tasks.

use std::sync::Arc;

use super::list_ask::{list_ask, ListAsk};
use super::list_full::FullWindow;
use super::list_lean::LEAN_SORT_KEYS;
use super::list_window::{ListRow, ListScope, ListWindow};
use super::stalled::StalledTasks;
use super::*;

/// How many tasks [`Engine::task_list`] returns when the caller names no
/// `limit` at all (D110).
///
/// Matches the MCP server's own `LIST_PAGE` — same number, same reasoning —
/// but this is now the ONE place the default is decided. `mcp.rs`'s transport
/// used to be the only surface bounding an unbounded `task.list`, which meant
/// the CLI and `tasqx api` — a shell one-liner and the ambient socket, not an
/// exotic path — answered the entire store on every unfiltered read: measured
/// at 10,000 tasks, 4.55 MB and roughly 1.1M tokens for one response, with no
/// elision and nothing saying anything had been left out. That is D63's
/// `task.get` failure again, one relation over, on the two surfaces the fix
/// never reached.
pub const DEFAULT_TASK_LIST_LIMIT: u64 = 100;

/// The ceiling an explicitly-named `limit` is clamped to (D110), on D43's
/// precedent ("a user-supplied count is bounded where it is parsed"). Without
/// it `limit: 999999999` asked for the default page's protection to be turned
/// off by naming a number instead of omitting the field — the same escape a
/// clamp closes elsewhere in this file's neighbourhood.
pub const MAX_TASK_LIST_LIMIT: u64 = 10_000;

pub(super) fn resolve_task_list_limit(p: &Value) -> Result<u64, ApiError> {
    Ok(opt_u64(p, "limit")?
        .unwrap_or(DEFAULT_TASK_LIST_LIMIT)
        .min(MAX_TASK_LIST_LIMIT))
}

/// The stored statuses `filter` proves no row can match (#13), which
/// `task.list` leaves unread. The filter speaks about the EFFECTIVE status, so
/// `backlog` and `pending` stand or fall together: the clock moves a row
/// between them in both directions on the way out of the store (D29,
/// `effective_status`), and every other status is read as stored.
pub(super) fn unmatchable_stored_statuses(filter: &Filter) -> Vec<Status> {
    Status::ALL
        .into_iter()
        .filter(|&stored| {
            let reads_as: &[Status] = match stored {
                Status::Backlog | Status::Pending => &[Status::Backlog, Status::Pending],
                other => &[other],
            };
            !reads_as.iter().any(|&s| filter.can_match_status(s))
        })
        .collect()
}

/// A read transaction for one `task.list` (D272): a savepoint, so it nests
/// inside a caller's transaction and starts a deferred one otherwise, and is
/// released when dropped, error paths included.
pub(super) struct ReadScope<'c>(&'c rusqlite::Connection);

impl<'c> ReadScope<'c> {
    pub(super) fn open(conn: &'c rusqlite::Connection) -> Result<Self, ApiError> {
        conn.execute_batch("SAVEPOINT task_list")?;
        Ok(Self(conn))
    }
}

impl Drop for ReadScope<'_> {
    fn drop(&mut self) {
        // A read-only savepoint has nothing to commit; a failed release
        // leaves nothing the next statement depends on.
        let _ = self.0.execute_batch("RELEASE task_list");
    }
}

impl Engine {
    /// `task.list` — the main read. Params: `filter` (the [`crate::filter`]
    /// grammar), `sort` (a key from [`SORT_KEYS`], `-` for descending, default
    /// `-urgency`), `limit`, `fields` (a subset of [`TASK_FIELDS`]).
    ///
    /// Urgency is recomputed per row rather than read from the stored column:
    /// the due-proximity and age terms both move with the clock, so the
    /// persisted value is only as fresh as the last write.
    pub fn task_list(&self, p: &Value) -> Result<Value, ApiError> {
        self.task_list_knowing(p, None)
    }

    /// [`Engine::task_list`] for a caller that has looked up the stalled tasks
    /// (D359): `task.next` reads several lists and the event log once.
    pub(super) fn task_list_knowing(
        &self,
        p: &Value,
        stalled: Option<&StalledTasks>,
    ) -> Result<Value, ApiError> {
        // D35's one recorded exception, and it is a decision, not an oversight:
        // D27 ruled the empty filter matches everything — no filter means no
        // filtering — so `""` here is a genuine empty value rather than an
        // absent one. The CLI sends exactly this on every unfiltered read, so a
        // blanket refusal would break the tool. Same at `report.*` and
        // `store.export`, which is why all four spell it identically.
        let filter_str = opt_str(p, "filter")?.unwrap_or_default();
        // THE operation's clock: the filter's relative dates, every row's
        // wait/schedule release, and the recomputed urgencies below all
        // resolve against this one instant.
        let now = crate::clock::now();
        let mut filter = Filter::parse(&filter_str, now).map_err(ApiError::bad_request)?;
        if let Some(known) = stalled {
            filter.set_stalled(Arc::clone(known));
        }
        // D272: every read below shares one snapshot, because the lean path
        // reads the returned rows in a second pass. The project check and the
        // archive lookup are reads too (#92): taken before the scope, a
        // project archived between them and the scan put its tasks beside
        // rows written after the archive.
        let _snapshot = ReadScope::open(&self.conn)?;
        self.settle_filter(&mut filter, now)?;
        let ask = list_ask(p)?;
        if filter.mentions_working() {
            filter.shelve(self.shelved_projects(&filter)?);
        }
        self.settle_rows(&mut filter, ask.fields.as_ref(), now)?;
        let scope = ListScope {
            filter: &filter,
            choosing_for: ask.caller.as_deref().filter(|_| filter.mentions_working()),
            now,
        };
        let (rows, total, short_ids) = self.list_window(&scope, &ask)?;
        let shown = rows.len();
        let tasks = self.list_rows(&scope, &ask, &rows, &short_ids)?;
        let mut answer = json!({
            "count": shown,
            "total": total,
            "next_offset": list_next_offset(ask.limit, ask.offset, shown, total),
            // Whether the STORE (not this filter) has ever held a task — the
            // fact `list`/`next`/`agenda` need to tell "nothing yet" from
            // "nothing matched" apart (#233), which an empty `tasks` array
            // alone cannot say.
            "store_empty": self.store_is_empty()?,
        });
        // Moved in, not interpolated (D275): `json!` takes an expression by
        // reference and serialises it, so `"tasks": out` deep-copied every
        // row the page holds — the whole store, for an agenda or a burndown.
        answer["tasks"] = Value::Array(tasks);
        Ok(answer)
    }

    /// The rows the window `ask` names, by the lean read where the sort keys and
    /// the projection allow it (D272).
    fn list_window(&self, scope: &ListScope<'_>, ask: &ListAsk) -> Result<ListWindow, ApiError> {
        let (want_deps, want_tokens) = (ask.want_deps(), ask.want_tokens());
        let want_tags = ask.want_tags();
        let limit = ask.limit as usize;
        let lean_keys = |k: &SortKey| LEAN_SORT_KEYS.contains(&k.key.as_str());
        if !want_deps && !want_tokens && ask.sort_keys.iter().all(lean_keys) {
            let window = self.lean_window(scope, &ask.sort_keys, ask.offset, limit)?;
            let page = self.lean_page(&window, scope.now, want_tags)?;
            return Ok((page, window.total, HashMap::new()));
        }
        let window = FullWindow {
            want_deps,
            want_tokens,
            want_tags,
            offset: ask.offset,
            limit,
        };
        self.full_window(scope, &ask.sort_keys, &window)
    }

    /// `rows` as the answer holds them: whole, or cut to the projected fields.
    fn list_rows(
        &self,
        scope: &ListScope<'_>,
        ask: &ListAsk,
        rows: &[ListRow],
        short_ids: &HashMap<String, i64>,
    ) -> Result<Vec<Value>, ApiError> {
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let (snapshot, totals, claim) = row;
            let deps = ask.want_deps().then(|| edge_short_ids(snapshot, short_ids));
            let tokens = ask.names("tokens").then(|| tokens::bucket_json(totals));
            let starter = match ask.fields.is_none() || ask.names("started_by") {
                true => self.stalled_starter(scope.filter, row)?,
                false => None,
            };
            out.push(list_row_json(
                &RowFacts {
                    t: &snapshot.task,
                    tags: &snapshot.tags,
                    blocked: snapshot.blocked,
                    claim: claim
                        .as_ref()
                        .map(|(by, until)| (by.as_str(), until.as_str())),
                    depends_on: deps.as_deref(),
                    tokens: tokens.as_ref(),
                    stalled_since: scope.filter.stalled_since(&snapshot.task.id),
                    started_by: starter.as_deref(),
                    now: scope.now,
                },
                ask.fields.as_ref(),
            ));
        }
        Ok(out)
    }

    /// D215: the working set is what to do next, and a shelved project is
    /// not: the archived projects `filter` does not name. Their tasks stay in
    /// every other read; `@working` and the reminder of `task.next` (D359)
    /// leave them out.
    pub(super) fn shelved_projects(&self, filter: &Filter) -> Result<Vec<String>, ApiError> {
        let named = filter.project_names();
        let mut stmt = self
            .conn
            .prepare("SELECT name FROM projects WHERE archived = 1")?;
        let names = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut shelved = names.collect::<Result<Vec<_>, _>>()?;
        shelved.retain(|name| !named.contains(&name.as_str()));
        Ok(shelved)
    }
}

/// The short ids `snapshot` waits on, ascending.
fn edge_short_ids(snapshot: &TaskSnapshot, short_ids: &HashMap<String, i64>) -> Vec<i64> {
    let mut v: Vec<i64> = snapshot
        .depends_on
        .iter()
        .filter_map(|id| short_ids.get(id).copied())
        .collect();
    v.sort_unstable();
    v
}

/// `task.list`'s `next_offset`: where the next page starts, or null when
/// nothing is left.
///
/// Nullable, never absent: a key that comes and goes makes every client branch
/// on presence, and this one would flip on the last page of every walk (D63's
/// rule for `annotations_next_offset`).
///
/// `limit: 0` is the one width `offset + shown` cannot describe: it returns to
/// the exact offset the caller just sent, so a pager walking `while next_offset
/// != null: offset = next_offset` would spin forever with `total` still
/// outstanding. Zero rows requested can never advance the walk, so it answers
/// `null`, the same as reaching the end.
fn list_next_offset(limit: u64, offset: usize, shown: usize, total: usize) -> Value {
    if limit == 0 {
        Value::Null
    } else {
        match offset + shown {
            reached if reached < total => json!(reached),
            _ => Value::Null,
        }
    }
}
