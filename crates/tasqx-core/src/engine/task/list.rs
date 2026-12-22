//! `task.list`: a filtered, sorted page of tasks.

use super::list_full::FullWindow;
use super::list_lean::LEAN_SORT_KEYS;
use super::list_window::ListScope;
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
struct ReadScope<'c>(&'c rusqlite::Connection);

impl<'c> ReadScope<'c> {
    fn open(conn: &'c rusqlite::Connection) -> Result<Self, ApiError> {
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
        let now_ts = crate::clock::now();
        let mut filter = Filter::parse(&filter_str, now_ts).map_err(ApiError::bad_request)?;
        // D272: every read below shares one snapshot, because the lean path
        // reads the returned rows in a second pass. The project check and the
        // archive lookup are reads too (#92): taken before the scope, a
        // project archived between them and the scan put its tasks beside
        // rows written after the archive.
        let _snapshot = ReadScope::open(&self.conn)?;
        self.settle_filter(&mut filter, now_ts)?;
        // D236: a list chooses work — and leaves out what someone ELSE holds
        // a live claim on — only when it names its `actor` AND asks for
        // `@working`. Every other list (`@claimed`, `status:active`, any
        // filter without `@working`, any list with no actor) is a view.
        let caller = opt_str_nonempty(p, "actor")?;
        let choosing = filter.mentions_working();

        // Fetch the rows the filter can match (#13: a status pre-filter on the
        // read, from `Filter::can_match_status`), then evaluate the filter in
        // Rust: the §12-D8 grammar (or/parens) and instant `due` comparison
        // are evaluated on the loaded task + its tags + its blocked flag (see
        // filter/matching.rs).
        // Filter inputs only: the projection below emits the task columns, its
        // tags and `blocked`, and `TASK_FIELDS` has no key sourced from the
        // dependency or annotation tables. Loading those here meant every
        // `tasqx list` scanned both end to end and discarded the result.
        // Read before the load: projecting `depends_on` (or `tokens`, #215)
        // is the one thing that makes this reader need a side table, so the
        // gate is decided here rather than by loading everything and hoping.
        // `sort` is parsed up front for the same reason: `-tokens` needs the
        // same side table as the `tokens` field, and the gate has to see both
        // asks before the snapshot load, not just the one `fields` names.
        let fields = parse_fields(p)?;
        let sort_keys = parse_sort(p)?;
        let want_deps = crate::engine::fields_want_depends_on(fields.as_ref());
        // Field projection AND sort both need the same measurements, but only
        // the field projection means the row promises to CARRY them — sorting
        // by spend is silent about the numbers themselves, same as sorting by
        // `priority` never puts a priority rank in the row.
        let want_tokens_field = crate::engine::fields_want_tokens(fields.as_ref());
        let want_tokens = want_tokens_field || sort_keys.iter().any(|k| k.key == "tokens");
        // Window: offset first, then limit. Both are optional and the pair is
        // meaningless without the stable tiebreak `compare_by` ends on — a
        // page walked over an order that varies between calls shows a row
        // twice or skips it, and nothing about the response would say so.
        let offset = opt_u64(p, "offset")?.unwrap_or(0) as usize;
        // D110: a caller naming no `limit` gets [`DEFAULT_TASK_LIST_LIMIT`],
        // not the whole store — the same protection `mcp.rs`'s transport gave
        // only its own callers, now uniform across the CLI, `tasqx api` and
        // MCP (whose own default-insertion still runs first and so never
        // observes this fallback, but shares the same number by construction).
        // An explicit `limit` is clamped to [`MAX_TASK_LIST_LIMIT`] rather than
        // honoured as named, so a caller cannot opt back into an unbounded
        // response just by spelling a large number instead of omitting the
        // field.
        let limit = resolve_task_list_limit(p)?;
        self.shelve_archived(&mut filter)?;
        self.settle_rows(&mut filter, fields.as_ref(), now_ts)?;
        let scope = ListScope {
            filter: &filter,
            choosing_for: caller.as_deref().filter(|_| choosing),
            now: now_ts,
        };
        let lean = !want_deps
            && !want_tokens
            && sort_keys
                .iter()
                .all(|k| LEAN_SORT_KEYS.contains(&k.key.as_str()));
        // D275: a projection that does not name `tags` never reads the page's
        // tags, on either path.
        let want_tags = fields
            .as_ref()
            .is_none_or(|f| f.iter().any(|k| k == "tags"));
        let (tasks, total, short_ids) = if lean {
            let window = self.lean_window(&scope, &sort_keys, offset, limit as usize)?;
            let page = self.lean_page(&window, now_ts, want_tags)?;
            (page, window.total, HashMap::new())
        } else {
            let window = FullWindow {
                want_deps,
                want_tokens,
                want_tags,
                offset,
                limit: limit as usize,
            };
            self.full_window(&scope, &sort_keys, &window)?
        };
        // Nullable, never absent: a key that comes and goes makes every client
        // branch on presence, and this one would flip on the last page of
        // every walk (D63's rule for `annotations_next_offset`).
        //
        // `limit: 0` is the one width `offset + tasks.len()` cannot describe:
        // it returns to the exact offset the caller just sent, so a pager
        // walking `while next_offset != null: offset = next_offset` would spin
        // forever with `total` still outstanding. Zero rows requested can
        // never advance the walk, so it answers `null` — "nothing more will
        // ever come from this call shape" — the same as reaching the end.
        let next_offset = list_next_offset(limit, offset, tasks.len(), total);

        // Field projection (whole row when `fields` absent). Validated above,
        // so an unknown key fails before any of this rather than quietly
        // yielding a narrower row.
        let mut out = Vec::with_capacity(tasks.len());
        for (snapshot, totals, claim) in &tasks {
            let deps: Option<Vec<i64>> = want_deps.then(|| edge_short_ids(snapshot, &short_ids));
            let token_field: Option<Value> = want_tokens_field.then(|| tokens::bucket_json(totals));
            out.push(list_row_json(
                &RowFacts {
                    t: &snapshot.task,
                    tags: &snapshot.tags,
                    blocked: snapshot.blocked,
                    claim: claim
                        .as_ref()
                        .map(|(by, until)| (by.as_str(), until.as_str())),
                    depends_on: deps.as_deref(),
                    tokens: token_field.as_ref(),
                    stalled_since: filter.stalled_since(&snapshot.task.id),
                    now: now_ts,
                },
                fields.as_ref(),
            ));
        }

        let mut answer = json!({
            "count": out.len(),
            "total": total,
            "next_offset": next_offset,
            // Whether the STORE (not this filter) has ever held a task — the
            // fact `list`/`next`/`agenda` need to tell "nothing yet" from
            // "nothing matched" apart (#233), which an empty `tasks` array
            // alone cannot say.
            "store_empty": self.store_is_empty()?,
        });
        // Moved in, not interpolated (D275): `json!` takes an expression by
        // reference and serialises it, so `"tasks": out` deep-copied every
        // row the page holds — the whole store, for an agenda or a burndown.
        answer["tasks"] = Value::Array(out);
        Ok(answer)
    }

    /// D215: the working set is what to do next, and a shelved project is
    /// not. Its tasks stay in every other read; `@working` leaves them out
    /// unless the filter names the project.
    fn shelve_archived(&self, filter: &mut Filter) -> Result<(), ApiError> {
        if filter.mentions_working() {
            let named = filter.project_names();
            let mut stmt = self
                .conn
                .prepare("SELECT name FROM projects WHERE archived = 1")?;
            let names = stmt.query_map([], |r| r.get::<_, String>(0))?;
            let mut v = Vec::new();
            for n in names {
                let n = n?;
                if !named.contains(&n.as_str()) {
                    v.push(n);
                }
            }
            filter.shelve(v);
        }
        Ok(())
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
/// nothing is left or `limit: 0` could never advance the walk.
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
