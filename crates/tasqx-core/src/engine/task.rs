//! Task domain methods for Engine.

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

fn resolve_task_list_limit(p: &Value) -> Result<u64, ApiError> {
    Ok(opt_u64(p, "limit")?
        .unwrap_or(DEFAULT_TASK_LIST_LIMIT)
        .min(MAX_TASK_LIST_LIMIT))
}

/// How much of a task's opening note `task.next` carries as its summary (D213).
const NEXT_SUMMARY_CHARS: usize = 400;
/// A task's live notes, newest first, paged (`Engine::annotations_page`).
const ANNOTATIONS_PAGE_SQL: &str = "SELECT id, body, created FROM annotations \
     WHERE task_id = ?1 AND removed IS NULL ORDER BY id DESC LIMIT ?2 OFFSET ?3";

/// A task's oldest live note (`Engine::opening_paragraph`).
const OPENING_PARAGRAPH_SQL: &str = "SELECT a.body FROM annotations a \
     JOIN tasks t ON t.id = a.task_id \
     WHERE t.short_id = ?1 AND a.removed IS NULL ORDER BY a.id ASC LIMIT 1";

/// `task.next`'s resume rows: every task still in play with its newest LIVE
/// note (#30: a removed note keeps its row with an empty body, D113). Done,
/// cancelled and triage tasks are not resumed; the set comes from `Status`
/// (D145) so a new status cannot be forgotten here.
fn resume_rows_sql() -> String {
    format!(
        "SELECT t.id, t.short_id, t.title, t.status, t.active_since, a.body, a.created \
         FROM tasks t \
         LEFT JOIN annotations a ON a.id = \
             (SELECT MAX(a2.id) FROM annotations a2 \
              WHERE a2.task_id = t.id AND a2.removed IS NULL) \
         WHERE t.status NOT IN ({}) \
         ORDER BY a.id DESC",
        Status::sql_in_list(|s| s.is_terminal() || s == Status::Triage)
    )
}

/// How much of a task's newest note `task.next`'s resume rows carry (D213).
const RESUME_NOTE_CHARS: usize = 200;
/// How many recently annotated open tasks `task.next`'s resume names (D213).
const RESUME_RECENT: usize = 5;
/// D236: a claim's lease when the caller names none — long enough for one
/// unit of agent work, short enough that a crashed holder frees it soon.
pub(crate) const DEFAULT_LEASE_SECS: i64 = 30 * 60;
/// D236: the longest lease one call may ask for. A longer job renews.
pub(crate) const MAX_LEASE_SECS: i64 = 24 * 60 * 60;

/// D236: the claim holder a call naming no `actor` is — the shell. One
/// spelling for every comparison and every surface that names it.
pub const SHELL_HOLDER: &str = "user";

/// D236: the ONE resolver of who a call is, as a claim holder: `holder`
/// (the CLI's `--holder` on `start`), else D140's `actor`, else
/// [`SHELL_HOLDER`]. Every claim decision — start, claim, release, stop, done,
/// cancel, modify, next, and a list or pick choosing work — goes through it.
fn identity(holder: Option<&str>, actor: Option<&str>) -> String {
    holder.or(actor).unwrap_or(SHELL_HOLDER).to_string()
}

/// [`identity`] for a call that takes `actor` and no `holder`.
fn claim_holder(p: &Value) -> Result<String, ApiError> {
    Ok(identity(None, opt_str_nonempty(p, "actor")?.as_deref()))
}

/// `now + secs`, the instant a lease granted at `now` runs out.
fn lease_end(now: Timestamp, secs: i64) -> Result<Timestamp, ApiError> {
    now.checked_add(jiff::SignedDuration::from_secs(secs))
        .map_err(|_| ApiError::bad_request("lease end out of range"))
}

/// A `lease` param in `estimate`'s duration grammar, as whole seconds (D236):
/// greater than zero, a fixed length (no months or years, which have none),
/// and at most [`MAX_LEASE_SECS`].
fn parse_lease(raw: &str) -> Result<i64, ApiError> {
    let bad = || {
        ApiError::bad_request(format!(
            "could not parse lease: {raw:?} (try e.g. 30m, 2h, or ISO PT30M)"
        ))
    };
    let zero = || ApiError::bad_request("a lease must be greater than zero");
    let Some(iso) = datetime::duration_if_positive(raw).map_err(|_| bad())? else {
        return Err(zero());
    };
    // ISO's date part: `Y` and `M` before the `T` are calendar units with no
    // fixed length; `D` and `W` are fixed (the human form never makes either).
    if iso
        .split('T')
        .next()
        .is_some_and(|date| date.contains(['Y', 'M']))
    {
        return Err(ApiError::bad_request("a lease must be a fixed duration"));
    }
    let secs = crate::datetime::duration_secs(&iso).ok_or_else(bad)?;
    if secs <= 0 {
        return Err(zero());
    }
    if secs > MAX_LEASE_SECS {
        return Err(ApiError::bad_request(format!(
            "a lease is at most {}, got {raw}: renew it instead of asking for longer",
            crate::datetime::human_duration(MAX_LEASE_SECS)
        )));
    }
    Ok(secs)
}

/// The holder's own fresh start renews its live lease to at least
/// [`DEFAULT_LEASE_SECS`] from `now`, never shortening it (D236), inside the
/// start's own rev bump. A start of a task already running writes nothing;
/// renewing there is an explicit `task.claim`.
fn renew_on_start(
    tx: &rusqlite::Transaction,
    task: &Task,
    holder: &str,
    until: Timestamp,
    now: Timestamp,
) -> Result<(), ApiError> {
    let renewed = lease_end(now, DEFAULT_LEASE_SECS)?;
    if renewed > until {
        write_claim(
            tx,
            task,
            holder,
            &renewed.to_string(),
            &ClaimOp::Renew,
            false,
        )?;
    }
    Ok(())
}

/// The live claim on `task_id` as `(holder, expiry)`, or `None` when there is
/// none or it has run out at `now` (D236).
fn live_claim_on(
    conn: &rusqlite::Connection,
    task_id: &str,
    now: Timestamp,
) -> Result<Option<(String, Timestamp)>, ApiError> {
    Ok(Engine::claim_on(conn, task_id)?
        .filter(|(_, until)| lease_is_live(until, now))
        .and_then(|(by, until)| parse_ts(&until).map(|u| (by, u))))
}

/// What [`claim_close_guard`] found: the holder a `force_claim` overrode,
/// and the claim as stored (live or not), which a close records so `undo`
/// can put it back.
struct ClosedClaim {
    forced: Option<String>,
    stored: Option<(String, String)>,
}

/// What a `task.modify` `set` object asks for, validated against the task
/// it modifies.
struct ModifyPlan {
    priority: Option<Priority>,
    due: Option<String>,
    scheduled: Option<String>,
    wait: Option<String>,
    remind_effective: Option<String>,
    assignments: Vec<(&'static str, Value)>,
    cancelling: bool,
    project_target: Option<String>,
    new_tracked_seconds: Option<i64>,
}

/// D236: stopping or closing (stop, done, cancel, a modify to cancelled) a
/// task under another holder's live claim is `conflict` unless
/// `force_claim`. One read of the claim serves the check and the event.
fn claim_close_guard(
    tx: &rusqlite::Transaction,
    task: &Task,
    actor: Option<&str>,
    force_claim: bool,
) -> Result<ClosedClaim, ApiError> {
    let caller = identity(None, actor);
    let stored = Engine::claim_on(tx, &task.id)?;
    let live = stored
        .as_ref()
        .filter(|(_, until)| lease_is_live(until, crate::clock::now()));
    let forced = match live {
        Some((by, _)) if by == &caller => None,
        Some((by, until)) if !force_claim => {
            return Err(ApiError::conflict(format!(
                "#{} is claimed by {by} until {until}; act as that holder (`actor`, or --holder \
                 on the CLI), or force_claim:true (--force-claim) to override it — the event \
                 records whose claim it overrode (D236)",
                task.short_id
            )))
        }
        Some((by, _)) => Some(by.clone()),
        None => None,
    };
    Ok(ClosedClaim { forced, stored })
}

/// Whether a stored claim expiry is still in the future at `now` (D236,
/// read-time liveness in D29's manner). An unreadable expiry is not live. The
/// one liveness rule: every reader of `claim_expires`, in this crate and out
/// of it, asks this.
pub fn lease_is_live(expires: &str, now: Timestamp) -> bool {
    parse_ts(expires).is_some_and(|t| t > now)
}

/// What a claim write is, and the event it logs (D236).
enum ClaimOp {
    Claim,
    Renew,
    /// Another holder's expired lease, named.
    Takeover(String),
}

impl ClaimOp {
    /// The event op and `task.claim`'s `op` answer.
    const fn name(&self) -> &'static str {
        match self {
            ClaimOp::Claim => "claim",
            ClaimOp::Renew => "renew",
            ClaimOp::Takeover(_) => "takeover",
        }
    }
}

/// Write `holder`'s lease and its event, the holder as the event's actor.
/// A takeover names who it took the expired lease from. `bump` writes this
/// call's one rev increment; a caller that bumps the rev itself
/// (`task.start`) passes false.
fn write_claim(
    tx: &rusqlite::Transaction,
    task: &Task,
    holder: &str,
    expires: &str,
    op: &ClaimOp,
    bump: bool,
) -> Result<(), ApiError> {
    if bump {
        tx.execute(
            "UPDATE tasks SET claimed_by = ?1, claim_expires = ?2, rev = ?3, modified = ?4 \
             WHERE id = ?5",
            params![holder, expires, task.rev + 1, now(), task.id],
        )?;
    } else {
        tx.execute(
            "UPDATE tasks SET claimed_by = ?1, claim_expires = ?2 WHERE id = ?3",
            params![holder, expires, task.id],
        )?;
    }
    let mut payload = json!({ "holder": holder, "expires": expires });
    // One literal per op: the undo vocabulary guard (tests/engine.rs) reads
    // each `insert_event` op as a string literal.
    crate::storage::as_actor(Some(holder.to_string()), || match op {
        ClaimOp::Claim => insert_event(tx, Entity::Task, &task.id, "claim", &payload),
        ClaimOp::Renew => insert_event(tx, Entity::Task, &task.id, "renew", &payload),
        ClaimOp::Takeover(from) => {
            payload["from"] = json!(from);
            insert_event(tx, Entity::Task, &task.id, "takeover", &payload)
        }
    })
}

/// A task's latest `start` event payload, if it has one.
fn latest_start(conn: &rusqlite::Connection, task_id: &str) -> Result<Option<Value>, ApiError> {
    let payload: Option<String> = conn
        .query_row(
            "SELECT payload FROM events WHERE entity_id = ?1 AND op = 'start' \
             ORDER BY rowid DESC LIMIT 1",
            params![task_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(payload.and_then(|p| serde_json::from_str::<Value>(&p).ok()))
}

/// Who a running task's clock names (D236): the identity its latest start
/// recorded (`holder`), else that start's `actor` (a start older than the
/// field); `None` for an anonymous start, the shell's.
fn clock_named(conn: &rusqlite::Connection, task_id: &str) -> Result<Option<String>, ApiError> {
    let start = latest_start(conn, task_id)?;
    let field = |k: &str| start.as_ref().and_then(|v| payload_field(v, k));
    Ok(field("holder").or_else(|| field("actor")))
}

/// Whose clock a running task is (D236): [`clock_named`], else the shell.
/// Claims, the auto-stop and `undo` all read it.
pub(crate) fn clock_owner(conn: &rusqlite::Connection, task_id: &str) -> Result<String, ApiError> {
    Ok(clock_named(conn, task_id)?.unwrap_or_else(|| SHELL_HOLDER.to_string()))
}

/// The `conflict` a live lease held by someone else answers, naming both.
fn claimed_elsewhere(short_id: i64, holder: &str, expires: &str) -> ApiError {
    ApiError::conflict(format!(
        "#{short_id} is claimed by {holder} until {expires}; wait for the lease to expire or \
         ask its holder to release it (D236)"
    ))
}

/// `s` on one line: every run of whitespace becomes a single space.
fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `s` cut to `max` characters on a character boundary, with `…` after a cut.
fn cut_chars(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

/// A note's opening summary: its first paragraph — up to the first blank
/// line, `\r\n` or `\n` alike — on one line and cut at
/// [`NEXT_SUMMARY_CHARS`]. `task.next`'s summary, and D237's description.
///
/// The same text as `cut_chars(&one_line(paragraph), NEXT_SUMMARY_CHARS)`,
/// built in one pass that stops at the cut: D237 takes it for every open
/// task on every add.
pub(super) fn opening_summary(body: &str) -> String {
    let words = body
        .lines()
        .skip_while(|l| l.trim().is_empty())
        .take_while(|l| !l.trim().is_empty())
        .flat_map(str::split_whitespace);
    let mut out = String::new();
    let mut chars = 0;
    for word in words {
        let space = (!out.is_empty()).then_some(' ');
        for c in space.into_iter().chain(word.chars()) {
            if chars == NEXT_SUMMARY_CHARS {
                out.push('…');
                return out;
            }
            out.push(c);
            chars += 1;
        }
    }
    out
}

/// Which optional side tables a bulk snapshot load should read.
///
/// The bulk loader exists so no reader drifts back to point queries, but
/// "everything, always" made the cheapest reader pay for the most expensive
/// one: `task.list` — the hottest read in the tool, behind every `tasqx list`,
/// the TUI and the HTML report — used the tasks/tags/blocked triple and threw
/// the dependency edge list and every annotation away, after materialising a
/// `serde_json` object per annotation row. That cost scales with a
/// monotonically growing log, not with the page the caller asked for.
///
/// `tasks` and the `blocked` set are NOT gateable: all three bulk readers
/// build a [`MatchCtx`] from them to evaluate the filter, so a variant without
/// them cannot answer the question it was asked. `tags` is, for one reader:
/// `task.list` drops it when its filter names no tag and reads the tags of the
/// page it returns instead (#13), because the tag join over every candidate
/// was the largest single cost of a `next`. `blocked` and the edge list are
/// separate gates on purpose — they are separate statements, and `task.list`
/// needs only the yes/no.
///
/// CAVEAT a follow-up should close: a gated-away part arrives as an EMPTY
/// collection, indistinguishable from a task that genuinely has none. Making
/// that unrepresentable means changing `TaskSnapshot` itself (it lives in
/// `engine.rs`), so for now the rule is enforced by call site: only pass a
/// narrow variant from a reader that never touches the gated fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SnapshotParts {
    /// Each task's tags. Every constant below reads them; only
    /// [`SnapshotParts::without_tags`] turns them off (#13).
    tags: bool,
    /// Each task's full dependency edge list (`store.export` trims edges
    /// leaving the exported set, so the yes/no `blocked` flag is not enough).
    depends_on: bool,
    /// Each task's annotations, as the exported `[{id, body, created}]`.
    annotations: bool,
    /// Each task's token measurements, as the exported `[{id, tool, …}]`.
    ///
    /// Gated for the same reason `annotations` is, and it is the same cost
    /// shape: `token_usage` grows with every attributed turn while the page a
    /// caller asked for does not, and `TASK_FIELDS` has no key sourced from it,
    /// so `task.list` built one `serde_json` object per measurement in the
    /// store and dropped the lot. Both readers that ask for the whole relation
    /// — `store.export` and `report.summary` — do consume it.
    tokens: bool,
}

impl SnapshotParts {
    /// Statements run regardless of the gates: tasks, blocked.
    const BASE_STATEMENTS: usize = 2;

    /// Everything a filter needs and nothing else — `task.list`.
    pub(super) const FILTERS_ONLY: Self = Self {
        tags: true,
        depends_on: false,
        annotations: false,
        tokens: false,
    };

    /// `task.list` when the caller PROJECTS `depends_on` — the filter inputs
    /// plus the edge list, and nothing else. One statement more than
    /// [`Self::FILTERS_ONLY`], paid only by the call that asked for it.
    pub(super) const FILTERS_AND_DEPENDENCIES: Self = Self {
        tags: true,
        depends_on: true,
        annotations: false,
        tokens: false,
    };

    /// `task.list` when the caller projects `tokens` or sorts by `-tokens`
    /// (#215) — the filter inputs plus one task's own measurements, no edge
    /// list. Same shape as [`Self::REPORT_SUMMARY`], named separately because
    /// the two readers ask for it for different reasons and each constant
    /// here documents its own call site.
    pub(super) const FILTERS_AND_TOKENS: Self = Self {
        tags: true,
        depends_on: false,
        annotations: false,
        tokens: true,
    };

    /// `task.list` when the caller wants BOTH `depends_on` and `tokens`
    /// projected (or `-tokens` sort together with a `depends_on` projection)
    /// — the edge list and the measurements, still no annotations.
    pub(super) const FILTERS_DEPENDENCIES_AND_TOKENS: Self = Self {
        tags: true,
        depends_on: true,
        annotations: false,
        tokens: true,
    };

    /// The whole task relation — `store.export`, the one reader that emits
    /// every gated part.
    pub(super) const EVERYTHING: Self = Self {
        tags: true,
        depends_on: true,
        annotations: true,
        tokens: true,
    };

    /// The aggregation inputs and nothing else — `report.summary`, which sums
    /// the token buckets but never reads an annotation or the edge list. It
    /// loaded [`Self::EVERYTHING`] anyway, so every `tasqx report` scanned the
    /// annotations table end to end and materialised an object per note —
    /// exactly the log-shaped cost this struct was built to keep off
    /// `task.list`, paid by the other reader that also never asked for it.
    pub(super) const REPORT_SUMMARY: Self = Self {
        tags: true,
        depends_on: false,
        annotations: false,
        tokens: true,
    };

    /// How many statements a load with these parts runs. Kept next to the
    /// gates themselves so adding a part cannot silently leave the O(1)
    /// statement contract unpinned.
    pub(super) const fn statement_count(self) -> usize {
        Self::BASE_STATEMENTS
            + self.tags as usize
            + self.depends_on as usize
            // D138: the `annotations` gate opens TWO statements now — the notes
            // and the checks — because both are the whole-relation reads only
            // `store.export` wants, and splitting the gate would let a future
            // caller ask for one and silently pay for the other.
            + (self.annotations as usize) * 2
            + self.tokens as usize
    }
}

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

/// The stored statuses `filter` proves no row can match (#13), which
/// `task.list` leaves unread. The filter speaks about the EFFECTIVE status, so
/// `backlog` and `pending` stand or fall together: the clock moves a row
/// between them in both directions on the way out of the store (D29,
/// `effective_status`), and every other status is read as stored.
fn unmatchable_stored_statuses(filter: &Filter) -> Vec<Status> {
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

/// Sort `rows` by `cmp` and keep the window `offset..offset + limit` (#13).
///
/// Only the rows that can land in the window are sorted: `next` asks for one
/// row of thousands. `cmp` must be a total order (`compare_by` ends on a
/// tiebreak that never calls two tasks equal), so selecting the first
/// `offset + limit` and sorting those is the same window a full sort gives.
fn sort_window<T>(
    rows: &mut Vec<T>,
    offset: usize,
    limit: usize,
    mut cmp: impl FnMut(&T, &T) -> std::cmp::Ordering,
) {
    let end = offset.saturating_add(limit);
    if end < rows.len() {
        rows.select_nth_unstable_by(end, &mut cmp);
        rows.truncate(end);
    }
    rows.sort_by(&mut cmp);
    rows.drain(..offset.min(rows.len()));
    rows.truncate(limit);
}

/// The sort keys the lean `task.list` scan orders by (D272): each reads a
/// field the scan already holds as a number or reads anyway for urgency. Any
/// other key, a `depends_on` projection or a token sort takes the full read.
const LEAN_SORT_KEYS: [&str; 4] = ["urgency", "short_id", "priority", "due"];

/// A row `task.list` returns: the snapshot, its token totals, its live claim.
type ListRow = (
    TaskSnapshot,
    crate::tokens::TokenTotals,
    Option<(String, String)>,
);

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
struct LeanWindow {
    page: Vec<i64>,
    total: usize,
    blocked: HashSet<String>,
}

/// A `task.list` window: the returned rows, how many rows matched, and the
/// id → short id map a `depends_on` projection names edges by (empty otherwise).
type ListWindow = (Vec<ListRow>, usize, HashMap<String, i64>);

/// What the full `task.list` read needs beyond its [`ListScope`].
#[derive(Clone, Copy)]
struct FullWindow {
    want_deps: bool,
    want_tokens: bool,
    /// False for a `fields` projection that does not name `tags` (D275): the
    /// page's late tag read is then skipped. A filter naming a tag still reads
    /// them, because the filter needs them.
    want_tags: bool,
    offset: usize,
    limit: usize,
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

/// The facts `task.list` decides a row by, beside the filter itself.
struct ListScope<'a> {
    filter: &'a Filter,
    /// The caller when the list chooses work (an `actor` and `@working`).
    choosing_for: Option<&'a str>,
    now: Timestamp,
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

/// A snapshot's live claim as the owned `(holder, expiry)` pair a listed row
/// carries (D236).
fn live_claim_pair(snapshot: &TaskSnapshot) -> Option<(String, String)> {
    snapshot
        .live_claim()
        .zip(snapshot.live_claim_expires())
        .map(|(by, until)| (by.to_string(), until.to_string()))
}

/// ` {kw} <col is none of skip>`, or nothing when `skip` is empty.
///
/// Never `IN` the statuses kept: a stored status no variant spells is read as
/// `pending` (storage.rs), so only a named status may be left out.
///
/// Spelled as the ranges between the skipped names, not as `NOT IN (...)`
/// (#94). Both select the same rows: the column is `NOT NULL`, and any value
/// that is none of the names sorts below the first, between two, or above
/// the last, whatever its type. SQLite can search `idx_tasks_status` for each
/// range, where it plans `NOT IN` as a scan of every task, so a store's
/// closed history was stepped over on every `next`.
fn not_skipped(skip: &[Status], kw: &str, col: &str) -> String {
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
fn snapshot_rows_sql(where_clause: &str) -> String {
    format!("SELECT {TASK_COLS}, spawned_from, claimed_by, claim_expires FROM tasks{where_clause}")
}

/// Every tag of every task whose stored status is not in `skip`, in
/// `task_id, name` order.
fn tag_join_sql(skip: &[Status]) -> String {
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

/// The 13 columns `lean_match` reads, from every task whose stored status is
/// not in `skip` (D272).
fn lean_scan_sql(skip: &[Status]) -> String {
    format!(
        "SELECT id, short_id, status, priority, project, due, scheduled, wait, created, \
         completed, title, claimed_by, claim_expires FROM tasks{}",
        not_skipped(skip, "WHERE", "status")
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

/// The pre-existing whole-relation count stays the authority for the widest
/// variant, so `task_snapshot_statement_count_is_independent_of_task_count`
/// keeps testing the same contract it always did.
const _: () = assert!(SnapshotParts::EVERYTHING.statement_count() == SNAPSHOT_QUERY_COUNT);

/// #141: `wait`/`scheduled` set later than `due` hides a task past its own
/// deadline — every default surface (`@working`, `next`, `pick`) excludes
/// `backlog`, so a task that only leaves `backlog` after its own `due` has
/// passed is invisible until it is already overdue, with no signal anywhere.
/// Called with the EFFECTIVE (post-merge) values, so `task.add` and
/// `task.modify` share one rule regardless of which fields a given call
/// actually named.
///
/// Strict `>` only: `wait`/`scheduled` equal to `due` still releases the task
/// before it is overdue, not after, so that boundary is left alone.
fn check_dates_not_inverted(
    due: Option<&str>,
    scheduled: Option<&str>,
    wait: Option<&str>,
) -> Result<(), ApiError> {
    let Some(due_ts) = due.and_then(parse_ts) else {
        return Ok(());
    };
    for (field, val) in [("wait", wait), ("scheduled", scheduled)] {
        if let Some(v) = val {
            if v.parse::<Timestamp>().is_ok_and(|ts| ts > due_ts) {
                return Err(ApiError::bad_request(format!(
                    "{field} ({v}) is after due ({}) — the task would be hidden \
                     until after its own deadline",
                    due.expect("due_ts came from this same Option")
                )));
            }
        }
    }
    Ok(())
}

/// #142: a `due`-anchored offset `remind` (`-1h`, `+15m`, …) on a task with no
/// `due` has nothing to anchor to and can never fire — worse than not setting
/// one at all, because the caller believes they are covered. An ABSOLUTE
/// remind (a resolved instant) needs no anchor and is unaffected. Called with
/// the EFFECTIVE (post-merge) `remind`/`due`, so `task.modify` catches this
/// whichever field the caller changed — setting an offset remind with no
/// `due`, or clearing `due` out from under an existing offset remind.
fn check_remind_has_anchor(remind: Option<&str>, due: Option<&str>) -> Result<(), ApiError> {
    if due.is_some() {
        return Ok(());
    }
    let Some(r) = remind else { return Ok(()) };
    if matches!(remind::parse_spec(r), Some(remind::Remind::Offset(_))) {
        return Err(ApiError::bad_request(format!(
            "remind:{r} is measured from `due`, and this task has none — \
             set due:, or give remind: an absolute date"
        )));
    }
    Ok(())
}

/// "a" or "an" for a status name in a transition-conflict message
/// (`"cannot {verb} a {status} task"`). #229 item 15: `active` is the one
/// status in the set that starts with a vowel, so every one of these
/// machine-assembled messages read "a active task" the moment the task
/// actually reached this branch in that status — reachable in practice from
/// `task_reopen` (only `done`/`cancelled -> pending`, so any of
/// backlog/pending/active can land here), and defended against everywhere
/// else it could ever become reachable too, since "does the vowel rule hold"
/// is not a property any one call site should have to re-derive.
fn article_for_status(status: Status) -> &'static str {
    if status.as_str().starts_with(['a', 'e', 'i', 'o', 'u']) {
        "an"
    } else {
        "a"
    }
}

/// One dependency still keeping a task blocked, as D150's refusal names it.
///
/// A struct rather than the `Value` row [`Engine::unmet_blockers`] yields,
/// because this one is read THREE ways off a single query — into the refusal
/// message, into the done event as bare short_ids, and into the response as
/// `{short_id, title}` — and a tuple would leave each of those three sites
/// spelling `.0`/`.1`/`.2` for itself.
/// D239: what a merge's completion found inside its transaction.
pub(super) enum MergeDone {
    /// Completed, with `task.done`'s answer.
    Completed(Value),
    /// What holds it back, worded (checks not passed, open blockers).
    Held(String),
    /// No longer open: done or cancelled.
    NotOpen(Status),
    /// Completable, but there is no live delivery note to pin yet.
    NeedsNote,
}

pub(super) struct OpenBlocker {
    pub(super) short_id: i64,
    title: String,
    /// The blocker's status as every other read resolves it, so "how far off
    /// is it" is part of the answer: `#623 (pending)` and `#623 (active)` mean
    /// very different things to somebody deciding whether to override.
    status: String,
}

#[derive(Clone, Copy)]
enum DepDirection {
    DependsOn,
    Blocks,
}

/// D148: write one annotation row's `body`, cut to `cap` BYTES and marked when
/// it did not fit. `None` is no cap.
///
/// It takes the body rather than reading it back off the row for a mechanical
/// reason worth knowing: `util`'s source scan bans `.get("…").and_then(as_…)`
/// anywhere under `engine/`, because that shape cannot tell an absent param
/// from a wrong-typed one. This is a row this function is BUILDING and not a
/// param at all, but a source scan cannot see the difference — and a guard with
/// a per-site exception is a guard nobody trusts. Passing the value in is also
/// simply the honest signature.
///
/// A row that already fits is left exactly as it was — same `body`, and neither
/// new key — so the frozen v1 answer is unchanged for every ordinary note and a
/// reader asks "was this cut?" by presence rather than by comparing a boolean
/// on every row of every response.
///
/// **The cut walks back to a `char` boundary.** `&body[..cap]` panics inside a
/// codepoint, and the bodies this project stores are prose full of em dashes
/// and accents, so an arbitrary byte cap lands mid-character routinely: the
/// naive version turns a READ of a perfectly good task into a 500. Walking down
/// takes at most three steps (UTF-8 is at most four bytes per character) and
/// yields the LONGEST prefix that is both within the cap and valid UTF-8 — a
/// cap of 0, or one shorter than the first character, yields an empty body,
/// which is the degenerate end of the same rule rather than a special case.
///
/// `body_bytes` is the ORIGINAL length, because it is the one fact the reader
/// cannot recover from what arrived, and the renderer needs it to name the
/// exact call that reads the note whole.
pub(super) fn put_body(row: &mut Map<String, Value>, body: String, cap: Option<u64>) {
    let original = body.len();
    let cap = match cap {
        Some(c) => usize::try_from(c).unwrap_or(usize::MAX),
        None => usize::MAX,
    };
    if original <= cap {
        row.insert("body".to_string(), json!(body));
        return;
    }
    let mut end = cap;
    while end > 0 && !body.is_char_boundary(end) {
        end -= 1;
    }
    row.insert("body".to_string(), json!(&body[..end]));
    row.insert("body_bytes".to_string(), json!(original));
    row.insert("body_truncated".to_string(), json!(true));
}

/// #621 (D169): this door stores a title verbatim and parses none of the CLI's
/// inline sugar, so a title carrying `+bug due:friday` gets an additive
/// `warnings` entry naming those words. Absent, not empty, when there are none
/// — the `spawned`/`tokens_hint` convention for a conditional key.
fn with_title_warning(out: &mut Value, title: &str) {
    if let Some(w) = crate::sugar::title_sugar_warning(title) {
        out["warnings"] = json!([w]);
    }
}
/// `task.add`'s params, each parsed and normalized before anything is
/// written, so a bad spec fails the add cleanly (see [`Engine::task_add`]).
struct AddParams<'p> {
    title: String,
    explicit_project: Option<String>,
    priority: Option<Priority>,
    due: Option<String>,
    scheduled: Option<String>,
    wait: Option<String>,
    estimate: Option<String>,
    tags: Vec<String>,
    checks: Vec<String>,
    dep_refs: &'p [Value],
    recurrence: Option<String>,
    remind: Option<String>,
    budget_tokens: Option<i64>,
    triage: bool,
    discovered_from: Option<&'p Value>,
    client: Option<String>,
    /// D291: the task's first note, written in the adding transaction.
    annotation: Option<String>,
}

/// Parse `task.add`'s params into [`AddParams`].
fn parse_add_params(p: &Value, now_ts: jiff::Timestamp) -> Result<AddParams<'_>, ApiError> {
    let title = req_str(p, "title")?;
    // Gap fix A1: with no explicit project, inherit the default set by
    // `project.create` (init). An explicit project always wins.
    // D23: the selected project is validated below, inside the transaction.
    // This covers explicit input and the inherited default alike.
    // D35: `project: ""` used to read as "no project given" and INHERIT the
    // default — the caller who named a project got a different one. D18
    // refused the same string on `task.modify`; `add` never did.
    let explicit_project = opt_str_nonempty(p, "project")?;
    let priority = match opt_str_nonempty(p, "priority")? {
        Some(s) => Some(Priority::parse(&s).ok_or_else(|| {
            ApiError::bad_request(format!(
                "invalid priority: {s} (expected one of: {})",
                Priority::accepted()
            ))
        })?),
        None => None,
    };
    let due = opt_when(p, "due", now_ts)?;
    let scheduled = opt_when(p, "scheduled", now_ts)?;
    let wait = opt_when(p, "wait", now_ts)?;
    let estimate = match opt_str_nonempty(p, "estimate")? {
        Some(s) => Some(datetime::parse_duration(&s)?),
        None => None,
    };
    let tags = normalize_tags(opt_str_array(p, "tags")?)?;
    let checks = opt_str_array(p, "checks")?;
    if checks.iter().any(|c| c.trim().is_empty()) {
        return Err(ApiError::bad_request("a check cannot be blank"));
    }
    let dep_refs = opt_array(p, "depends_on")?.map_or(&[][..], |v| v.as_slice());
    // Recurrence rule (optional). Validate + normalize before storing so a
    // bad rule fails the add cleanly and the stored form is canonical.
    let recurrence = match opt_str_nonempty(p, "recurrence")? {
        Some(s) => Some(recur::rule_to_string(&recur::parse_rule(&s)?)),
        None => None,
    };
    // Reminder spec (§9). Validated + normalized here, exactly like
    // recurrence, so a bad spec fails the add cleanly and the stored form is
    // canonical. Accepts a `due`-anchored offset (`-1h`) or any NL date; the
    // absolute branch resolves against this add's `now` (see `crate::remind`).
    let remind = match opt_str_nonempty(p, "remind")? {
        Some(s) => Some(remind::spec_to_string(&remind::parse_remind(&s, now_ts)?)),
        None => None,
    };
    // D139: a size gauge over fresh tokens. Refused negative at the parse
    // boundary (D45) rather than stored and puzzled over later.
    let budget_tokens = match opt_i64(p, "budget_tokens")? {
        Some(n) if n < 0 => {
            return Err(ApiError::bad_request(
                "budget_tokens must be a non-negative integer",
            ))
        }
        other => other,
    };

    // #141/#142: validated together, once every date field has resolved,
    // so the message can name the actual instants rather than the raw
    // strings the caller typed.
    check_dates_not_inverted(due.as_deref(), scheduled.as_deref(), wait.as_deref())?;
    check_remind_has_anchor(remind.as_deref(), due.as_deref())?;
    // D238: a proposal is filed in triage, out of `@working` until it is
    // accepted. `pending` is the default and the only other value: the
    // computed backlog below is a date's doing, not a caller's choice.
    let triage = match opt_str_nonempty(p, "status")?.as_deref() {
        None | Some("pending") => false,
        Some("triage") => true,
        Some(other) => {
            return Err(ApiError::bad_request(format!(
                "task.add takes status `pending` or `triage` (got {other:?}); a date holds \
             a task in backlog, and the other statuses are reached by their verbs"
            )))
        }
    };
    let discovered_from = p.get("discovered_from").filter(|v| !v.is_null());
    let client = opt_str_nonempty(p, "client")?;
    let annotation = opt_str_nonempty(p, "annotation")?;
    Ok(AddParams {
        title,
        explicit_project,
        priority,
        due,
        scheduled,
        wait,
        estimate,
        tags,
        checks,
        dep_refs,
        recurrence,
        remind,
        budget_tokens,
        triage,
        discovered_from,
        client,
        annotation,
    })
}

/// D291: `task.done`'s delivery note. Its own event and rev come first, as
/// a separate `annotation.add` would have written them; answers the id it
/// wrote, which the completion pins (the newest id need not be it: a
/// backdated clock mints an id older than notes already there).
fn delivery_note(
    tx: &Transaction,
    task: &Task,
    body: Option<&str>,
    ts: &str,
) -> Result<Option<String>, ApiError> {
    let Some(body) = body else {
        return Ok(None);
    };
    let aid = crate::clock::uuid_v7().to_string();
    super::write_note(tx, task, &aid, body, ts)?;
    Ok(Some(aid))
}

/// What `task.add` answers before the optional keys, from the row it wrote.
struct Added<'a> {
    id: &'a str,
    short_id: i64,
    status: &'a str,
    project: Option<String>,
    urgency: f64,
    recurrence: Option<String>,
    title: &'a str,
    due: Option<String>,
    tags: Vec<String>,
    scheduled: Option<String>,
}

fn add_answer(a: Added<'_>) -> Value {
    let Added {
        id,
        short_id,
        status,
        project,
        urgency,
        recurrence,
        title,
        due,
        tags,
        scheduled,
    } = a;
    let status_text = status;
    let urg = urgency;
    json!({
        "id": id,
        "short_id": short_id,
        "status": status_text,
        // D21: the project this task actually landed in. When it was
        // inherited from the default rather than named on the command, this
        // is the ONLY place the caller learns where it went — "silently
        // lands in prive.klussen" was this field not existing.
        "project": project,
        "urgency": urg,
        "recurrence": recurrence,
        // #191: the CLI's inline sugar scanner can silently rewrite `title`
        // (eating a `key:value`-shaped interior word) and fabricate `due`
        // out of nothing the caller stated as a date — and `--json` echoed
        // none of it, so the one caller most likely to hit this (an agent
        // writing an English title) could not detect it. Additive per D56.
        "title": title,
        "due": due,
        "tags": tags,
        // tasqx audit #174 (D69 gap): `status` alone tells a caller its
        // task landed in `backlog`, not WHY — an ambiguous `scheduled`
        // value like `in 3 days` is exactly the thing the caller cannot
        // predict the parse of, and it is precisely what flips this bit.
        // Additive per D56, the same move D85 already made for `due`.
        "scheduled": scheduled,
    })
}

/// The checks and dependency edges a new task is added with (D213): the
/// same rows and events `check.add` and `dependency.add` write, so a store
/// replays them identically, and `rev` ends at one per event. Answers the
/// added checks as `task.add` reports them.
fn add_children(
    tx: &Transaction,
    id: &str,
    ts: &str,
    checks: &[String],
    targets: &[Task],
) -> Result<Vec<Value>, ApiError> {
    let mut added_checks = Vec::with_capacity(checks.len());
    for (position, body) in checks.iter().enumerate() {
        let cid = crate::clock::uuid_v7().to_string();
        tx.execute(
            "INSERT INTO checks (id, task_id, body, state, evidence, position, created, modified) \
             VALUES (?1, ?2, ?3, 'open', NULL, ?4, ?5, ?5)",
            params![cid, id, body, position as i64, ts],
        )?;
        insert_event(
            tx,
            Entity::Task,
            id,
            "check.add",
            &json!({ "id": cid, "body": body }),
        )?;
        added_checks
            .push(json!({ "id": cid, "body": body, "state": "open", "position": position }));
    }
    for target in targets {
        tx.execute(
            "INSERT INTO dependencies (task_id, depends_on_id) VALUES (?1, ?2)",
            params![id, target.id],
        )?;
        insert_event(
            tx,
            Entity::Task,
            id,
            "dependency.add",
            &json!({ "depends_on": target.id }),
        )?;
    }
    let extra = (added_checks.len() + targets.len()) as i64;
    if extra > 0 {
        tx.execute(
            "UPDATE tasks SET rev = rev + ?1 WHERE id = ?2",
            params![extra, id],
        )?;
    }
    Ok(added_checks)
}

impl Engine {
    // ---- task.add ------------------------------------------------------------

    /// `task.add` — create a task. Params: `title` (required), `project`,
    /// `priority`, `due`, `scheduled`, `wait`, `estimate`, `tags`, `recurrence`,
    /// `remind`, `checks` (acceptance criteria, D138) and `depends_on` (refs,
    /// D213). The last two land in the SAME transaction as the task: a
    /// dependency that does not resolve, or a blank check, refuses the whole
    /// add and nothing — not even a short_id — is consumed.
    ///
    /// Every free-form spec (`estimate`, `recurrence`, `remind`, the three
    /// dates) is parsed and NORMALIZED before the insert, so a bad spec fails
    /// the add cleanly rather than landing in the store to be discovered later
    /// by whatever reads it. A future `wait`/`scheduled` starts the task in
    /// `backlog`; [`effective_status`] releases it without any further command.
    pub fn task_add(&self, p: &Value) -> Result<Value, ApiError> {
        self.task_add_within(p, None)
    }

    /// `task.add`, written in `outer` when the caller already holds the
    /// write transaction — D241's `note.promote`, whose task, annotation and
    /// note change commit together or not at all — and in one of its own
    /// otherwise. Only the transaction differs: every refusal is the same.
    pub(super) fn task_add_within(
        &self,
        p: &Value,
        outer: Option<&Transaction>,
    ) -> Result<Value, ApiError> {
        let now_ts = crate::clock::now();
        let AddParams {
            title,
            explicit_project,
            priority,
            due,
            scheduled,
            wait,
            estimate,
            tags,
            checks,
            dep_refs,
            recurrence,
            remind,
            budget_tokens,
            triage,
            discovered_from,
            client,
            annotation,
        } = parse_add_params(p, now_ts)?;

        // add -> pending, or backlog if wait/scheduled is in the future. Asking
        // the shared rule what a *backlog* task would be right now answers both
        // halves, and keeps this in step with the spawn path and every read.
        // A proposal is not read against the clock (`effective_status` leaves
        // `Triage` alone), so its dates decide nothing until it is accepted.
        let status = if triage {
            Status::Triage
        } else {
            effective_status(
                Status::Backlog,
                wait.as_deref(),
                scheduled.as_deref(),
                now_ts,
            )
        };
        let status_text = status.as_str();

        let id = crate::clock::uuid_v7().to_string();
        // The instant the dates above resolved against, as the stored string —
        // `util::now` is `Timestamp::now().to_string()`, so this is the same
        // bytes minus the second clock read the pair used to be.
        let ts = now_ts.to_string();
        let urg = urgency::score_at(priority, due.as_deref(), &ts, now_ts);

        let read = self.add_precheck(
            explicit_project.as_deref(),
            dep_refs,
            &title,
            outer.is_some(),
        )?;

        // D277: the comparison embeds and scores beside the write, which
        // waits on the disk; what it compares was read above, before the lock.
        let (written, (similar, skipped)) = self.similar_tasks_during(read, || {
            let own = match outer {
                Some(_) => None,
                None => Some(self.begin_mutation()?),
            };
            #[cfg(test)]
            self.rendezvous_write();
            let tx: &Transaction = outer
                .or(own.as_deref())
                .expect("a write transaction: the caller's, or one opened here");
            // Resolve both explicit and inherited routing inside the IMMEDIATE
            // transaction. Otherwise an archive can clear/retire the default after
            // this command reads it but before this write obtains its lock.
            let project = match &explicit_project {
                Some(name) => Some(name.clone()),
                None => get_config(tx, DEFAULT_PROJECT_KEY)?,
            };
            if let Some(name) = &project {
                require_live_project(tx, name)?;
            }
            // D213: resolved before anything is written, so a missing prerequisite
            // refuses the add without consuming a short_id. A new task has no
            // dependents, so these edges cannot close a cycle; a repeated ref is
            // one edge.
            let mut targets: Vec<Task> = Vec::new();
            for r in dep_refs {
                let t = self.resolve_ref_value_on(tx, r)?;
                if !targets.iter().any(|x| x.id == t.id) {
                    targets.push(t);
                }
            }
            let origin = match discovered_from {
                Some(r) => Some(self.resolve_ref_value_on(tx, r)?),
                None => None,
            };
            let short_id = alloc_short_id(tx)?;
            tx.execute(
                &format!(
                    "INSERT INTO tasks ({TASK_COLS}) VALUES \
                 (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22)"
                ),
                params![
                    id,
                    short_id,
                    title,
                    status_text,
                    priority.map(|x| x.as_str()),
                    project,
                    due,
                    scheduled,
                    wait,
                    estimate,
                    recurrence,
                    urg,
                    Option::<String>::None, // active_since
                    0i64,                   // tracked_seconds
                    1i64,                   // rev starts at 1 (this add is event #1)
                    ts,
                    ts,
                    Option::<String>::None, // completed
                    remind,
                    budget_tokens,
                    Option::<String>::None, // delivered_annotation_id
                    0i64,                   // tracked_adjustment_seconds
                ],
            )?;
            for tag in &tags {
                ensure_tag_link(tx, &id, tag)?;
            }
            let mut add_payload = json!({
                "title": title,
                "status": status_text,
                "project": project,
                "priority": priority.map(|x| x.as_str()),
                "tags": tags,
                "recurrence": recurrence.clone(),
            });
            // D238: who proposed it, for `tasqx triage`; absent when nobody said.
            if let Some(c) = &client {
                add_payload["client"] = json!(c);
            }
            insert_event(tx, Entity::Task, &id, "add", &add_payload)?;
            let added_checks = add_children(tx, &id, &ts, &checks, &targets)?;
            let noted = self.first_note(tx, short_id, annotation.as_deref(), &ts)?;
            let blocked = if targets.is_empty() {
                false
            } else {
                self.is_blocked(&id)?
            };
            // D238: the task this one was found while working on.
            if let Some(o) = &origin {
                super::graph::link_tasks(tx, &id, &o.id, "derived_from", &ts)?;
            }
            if let Some(own) = own {
                own.commit()?;
            }
            Ok::<_, ApiError>((
                short_id,
                project,
                added_checks,
                targets,
                blocked,
                origin,
                noted,
            ))
        });
        let (short_id, project, added_checks, targets, blocked, origin, noted) = written?;
        let added = Added {
            id: &id,
            short_id,
            status: status_text,
            project,
            urgency: urg,
            recurrence,
            title: &title,
            due,
            tags,
            scheduled,
        };
        let mut out = add_answer(added);
        // Additive per D56, and present only when asked for: the ids a caller
        // needs for `check.set`, and the edges that now hold the task back.
        if !added_checks.is_empty() {
            out["checks"] = json!(added_checks);
        }
        if !targets.is_empty() {
            out["depends_on"] = json!(targets.iter().map(|t| t.short_id).collect::<Vec<_>>());
            out["blocked"] = json!(blocked);
        }
        if let Some(o) = &origin {
            out["discovered_from"] = json!(o.short_id);
        }
        // D291: additive per D56, present only when a note was written.
        if let Some(n) = noted {
            out["annotation"] = n;
        }
        with_title_warning(&mut out, &title);
        out["similar"] = similar;
        out["similar_skipped"] = json!(skipped);
        Ok(out)
    }

    /// D291: the new task's first note, written after its checks and edges
    /// so its event comes last and its rev bump follows theirs.
    fn first_note(
        &self,
        tx: &Transaction,
        short_id: i64,
        body: Option<&str>,
        ts: &str,
    ) -> Result<Option<Value>, ApiError> {
        let Some(body) = body else {
            return Ok(None);
        };
        let held = self.task_by_short_on(tx, short_id)?;
        let aid = crate::clock::uuid_v7().to_string();
        super::write_note(tx, &held, &aid, body, ts)?;
        Ok(Some(json!({ "id": aid, "body": body, "created": ts })))
    }

    /// `task.add`'s refusals and similar-task read before the write lock:
    /// the landing project and every prerequisite must resolve, and the
    /// comparison (D237) is skipped inside a caller's transaction.
    fn add_precheck(
        &self,
        explicit_project: Option<&str>,
        dep_refs: &[Value],
        title: &str,
        in_outer: bool,
    ) -> Result<super::similar::SimilarRead, ApiError> {
        // D237: read before the write lock is taken, in the project the
        // transaction below resolves; a race between the two moves only the
        // warning.
        let landing = match explicit_project {
            Some(name) => Some(name.to_string()),
            None => get_config(&self.conn, DEFAULT_PROJECT_KEY)?,
        };
        // The cheap refusals first, so a doomed add pays for no comparison;
        // the transaction checks both again under its lock.
        if let Some(name) = &landing {
            require_live_project(&self.conn, name)?;
        }
        for r in dep_refs {
            self.resolve_ref_value_on(&self.conn, r)?;
        }
        // Inside a caller's transaction the write lock is already held, and
        // the comparison would run under it; `note.promote` drops the warning
        // from its answer anyway, so it is not computed there at all.
        Ok(if in_outer {
            super::similar::SimilarRead::Answered((json!([]), false))
        } else {
            self.similar_tasks_read(title, landing.as_deref(), super::similar::TASK_THRESHOLD)
        })
    }

    /// D238: a proposal is not work yet — `start` and `done` name the verb
    /// that makes it so.
    fn triage_refusal(task: &Task, verb: &str) -> ApiError {
        ApiError::conflict(format!(
            "cannot {verb} #{0}: it is in triage, a proposal nobody has accepted yet; \
             accept it first with `tasqx accept {0}` (task.triage action accept)",
            task.short_id
        ))
    }

    // ---- backlog refusal hint -------------------------------------------------

    /// Names the field(s) still holding a future date on a `backlog` task,
    /// and the exact `--clear` command that releases it. Appended to
    /// `task.done`'s and `task.start`'s refusal so "I scheduled it for
    /// Monday and finished it Friday" has a next step in the response
    /// instead of stopping at the transition table with no way out — every
    /// other refusal in this tool names the verb that gets a caller unstuck
    /// (`undo`'s messages, `no project named X (create it with
    /// \`tasqx init X\`)`) and this one was the outlier (tasqx audit #160).
    ///
    /// Only `task.status == Status::Backlog` ever calls this, and a task
    /// resolves to `Backlog` (via `effective_status`) only when at least one
    /// of `wait`/`scheduled` is still ahead of `now` — so at least one field
    /// is always found; an empty `fields` here would mean `effective_status`
    /// and this walk disagree about what "future" means; nothing was found
    /// wrong, so nothing renders rather than a hint that reads as a full
    /// sentence with no field named.
    fn backlog_escape_hint(task: &Task, now: Timestamp) -> String {
        let fields: Vec<(&'static str, &str)> = [
            ("wait", task.wait.as_deref()),
            ("scheduled", task.scheduled.as_deref()),
        ]
        .into_iter()
        .filter_map(|(name, v)| v.filter(|d| is_future_at(Some(d), now)).map(|d| (name, d)))
        .collect();
        if fields.is_empty() {
            return String::new();
        }
        let named = fields
            .iter()
            .map(|(name, date)| format!("`{name}` ({date})"))
            .collect::<Vec<_>>()
            .join(" and ");
        let clears = fields
            .iter()
            .map(|(name, _)| format!("--clear {name}"))
            .collect::<Vec<_>>()
            .join(" ");
        format!(
            " — it is deferred by {named}; clear it first with `tasqx modify {} {clears}`",
            task.short_id
        )
    }

    // ---- task.start ----------------------------------------------------------

    /// `task.start` — open a time interval. Params: `ref`, `keep`.
    ///
    /// `pending -> active` only; any other status is `conflict`, except an
    /// already-`active` task, which is idempotent and returns the interval it is
    /// already in. Without `keep`, D6's single-active rule auto-stops whatever
    /// else was running — the alternative is two clocks and no way to tell which
    /// one was the truth.
    pub fn task_start(&self, p: &Value) -> Result<Value, ApiError> {
        self.task_start_via(p, None)
    }

    /// `task.start`, naming what started the clock in the event payload
    /// (`via`, D239) without making it the clock's holder: the clock stays
    /// anonymous for D140, so any start may auto-stop it.
    pub(super) fn task_start_via(&self, p: &Value, via: Option<&str>) -> Result<Value, ApiError> {
        let command = commands::parse_start_task(p)?;
        let expected_rev = opt_i64(p, "expected_rev")?;
        let claim_lease = Self::start_claim_lease(p)?;
        let tx = self.begin_mutation()?;
        let mut task = self.resolve_ref_value_on(&tx, &command.target)?;
        guard_rev(expected_rev, &task)?;
        // D291: `claim` takes the lease in this transaction, so a start
        // refused below rolls it back; `expected_rev` guarded the task before.
        if let Some(lease) = claim_lease {
            let holder = identity(command.holder.as_deref(), command.actor.as_deref());
            self.claim_within(&tx, &task, &holder, lease)?;
            task = self.resolve_ref_value_on(&tx, &command.target)?;
        }

        // D236: a live claim by another holder refuses the start — before the
        // already-running answer too, so a claimed running task is not
        // reported as started for somebody who does not hold it.
        let claim_now = crate::clock::now();
        let live_claim = live_claim_on(&tx, &task.id, claim_now)?;
        let starter = identity(command.holder.as_deref(), command.actor.as_deref());
        let starter = starter.as_str();
        if let Some((by, until)) = &live_claim {
            if by != starter {
                return Err(claimed_elsewhere(task.short_id, by, &until.to_string()));
            }
        }

        match task.status {
            Status::Active => {
                // Idempotent: already running, and no write (D236: renewing a
                // running task's lease is an explicit `task.claim`) — beyond
                // the claim a `claim: true` start just took.
                if claim_lease.is_some() {
                    tx.commit()?;
                }
                return Ok(commands::TaskStarted {
                    id: task.id,
                    interval_started: task.active_since,
                    short_id: task.short_id,
                    title: task.title,
                    already_running: true,
                    auto_stopped: Vec::new(),
                }
                .into());
            }
            Status::Pending => {}
            Status::Triage => return Err(Self::triage_refusal(&task, "start")),
            Status::Backlog => {
                return Err(ApiError::conflict(format!(
                    "cannot start a backlog task (only pending -> active){}",
                    Self::backlog_escape_hint(&task, crate::clock::now())
                )));
            }
            other => {
                return Err(ApiError::conflict(format!(
                    "cannot start {} {} task (only pending -> active)",
                    article_for_status(other),
                    other.as_str()
                )));
            }
        }

        let now_ts = crate::clock::now();
        let ts = now_ts.to_string();

        // D236: the holder's own start renews its lease, never shortening
        // it. No rev of its own: the start's UPDATE below is this call's one
        // bump.
        if let Some((by, until)) = &live_claim {
            renew_on_start(&tx, &task, by, *until, claim_now)?;
        }

        // D6 with D140 and D236. A start without `keep` auto-stops the
        // starter's own running clocks. A clock another identity owns is left
        // running when it is under that identity's live claim (its work,
        // allocated), and is otherwise D140's: a `conflict` when both the
        // start and that clock name somebody (stopping it would leave that
        // session's work untracked), the usual auto-stop when either is the
        // anonymous shell — two unknowns are not evidence of two parties.
        let starter_named = command.holder.is_some() || command.actor.is_some();
        let mut auto_stopped: Vec<commands::AutoStopped> = Vec::new();
        if !command.keep {
            type Active = (String, i64, Option<String>, i64, i64);
            let mut actives: Vec<Active> = Vec::new();
            {
                let mut stmt = tx.prepare(
                    "SELECT id, short_id, active_since, tracked_seconds, rev \
                     FROM tasks WHERE status = 'active'",
                )?;
                let rows = stmt.query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, i64>(4)?,
                    ))
                })?;
                for row in rows {
                    actives.push(row?);
                }
            }
            for (aid, a_short_id, active_since, tracked, rev) in actives {
                let named = clock_named(&tx, &aid)?;
                let owner = named.as_deref().unwrap_or(SHELL_HOLDER);
                if owner != starter {
                    let claimed_by_owner =
                        live_claim_on(&tx, &aid, claim_now)?.is_some_and(|(by, _)| by == owner);
                    if claimed_by_owner {
                        continue;
                    }
                    if let (true, Some(held_by)) = (starter_named, named.as_deref()) {
                        return Err(ApiError::conflict(format!(
                            "#{a_short_id} is active and its clock is held by another session \
                             ({held_by}); stopping it here would leave that session's work \
                             untracked. Pass keep:true to run both clocks deliberately (D6), or \
                             wait for it to stop."
                        )));
                    }
                }
                let elapsed = seconds_between(active_since.as_deref(), now_ts);
                let elapsed_iso = iso_duration(elapsed);
                tx.execute(
                    "UPDATE tasks SET status='pending', active_since=NULL, \
                     tracked_seconds=?1, rev=?2, modified=?3 WHERE id=?4",
                    params![tracked + elapsed, rev + 1, ts, aid],
                )?;
                insert_event(
                    &tx,
                    Entity::Task,
                    &aid,
                    "stop",
                    // D189: the interval this closes, so a merge can place
                    // the close after its start whatever the clocks said.
                    &json!({
                        "reason": "auto_stop",
                        "tracked": elapsed_iso,
                        "interval_started": active_since,
                    }),
                )?;
                // #75: report what the stop loop already knows instead of
                // throwing it away — `task.start`'s own response used to say
                // nothing about the timer it just closed on the caller's
                // behalf.
                auto_stopped.push(commands::AutoStopped {
                    id: aid,
                    short_id: a_short_id,
                    tracked: elapsed_iso,
                });
            }
        }

        tx.execute(
            "UPDATE tasks SET status='active', active_since=?1, rev=?2, modified=?3 WHERE id=?4",
            params![ts, task.rev + 1, ts, task.id],
        )?;
        // #12: the start event is the durable half of the correlation record —
        // the attribution engine later pairs it with the done event to know
        // which session/transcript covered this interval.
        let mut start_payload = json!({ "interval_started": ts });
        command.correlation.apply(&mut start_payload);
        // D140: the durable half of the actor check. The next `task.start`
        // compares against THIS, so the record has to outlive the call —
        // `tasks` carries no column for it because a task holds a clock only
        // while it is active, and the event log is already the per-occurrence
        // record with its own timestamp (the same argument `Correlation` makes
        // for living here).
        if let Some(actor) = &command.actor {
            start_payload["actor"] = json!(actor);
        }
        // D236: whose clock this is for claim purposes — the resolved
        // identity, so a CLI `start --holder X` clock is X's while `actor`
        // above stays absent and D140's anonymous auto-stop is untouched.
        // Absent is the shell's, so a plain shell start's event is unchanged.
        if starter != SHELL_HOLDER {
            start_payload["holder"] = json!(starter);
        }
        if let Some(via) = via {
            start_payload["via"] = json!(via);
        }
        insert_event(&tx, Entity::Task, &task.id, "start", &start_payload)?;
        tx.commit()?;

        Ok(commands::TaskStarted {
            id: task.id,
            interval_started: Some(ts),
            short_id: task.short_id,
            title: task.title,
            already_running: false,
            auto_stopped,
        }
        .into())
    }

    /// `task.start`'s `claim` and `lease` (D291): the lease to claim with
    /// first, or `None`. A `lease` without `claim: true` is refused.
    fn start_claim_lease(p: &Value) -> Result<Option<i64>, ApiError> {
        let lease = opt_str_nonempty(p, "lease")?;
        match (opt_bool(p, "claim")?.unwrap_or(false), lease) {
            (true, Some(raw)) => Ok(Some(parse_lease(&raw)?)),
            (true, None) => Ok(Some(DEFAULT_LEASE_SECS)),
            (false, Some(_)) => Err(ApiError::bad_request("`lease` goes with `claim: true`")),
            (false, None) => Ok(None),
        }
    }

    // ---- task.stop -----------------------------------------------------------

    /// `task.stop` — close the open interval and fold it into
    /// [`Task::tracked_seconds`]. Param: `ref`. `active -> pending` only;
    /// stopping anything else is `conflict` rather than a no-op, because there
    /// is no interval to close and reporting success would say there was.
    pub fn task_stop(&self, p: &Value) -> Result<Value, ApiError> {
        let target = ref_param(p)?.clone();
        let expected_rev = opt_i64(p, "expected_rev")?;
        // D236: stopping another holder's claimed task needs `force_claim`.
        let actor = opt_str_nonempty(p, "actor")?;
        let force_claim = opt_bool(p, "force_claim")?.unwrap_or(false);
        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_value_on(&tx, &target)?;
        guard_rev(expected_rev, &task)?;
        if task.status != Status::Active {
            return Err(ApiError::conflict(format!(
                "cannot stop {} {} task (only active -> pending)",
                article_for_status(task.status),
                task.status.as_str()
            )));
        }
        // After the status check, so the first refusal names the real cause.
        let claim_forced = claim_close_guard(&tx, &task, actor.as_deref(), force_claim)?.forced;

        let now_ts = crate::clock::now();
        let ts = now_ts.to_string();
        let elapsed = seconds_between(task.active_since.as_deref(), now_ts);
        let total = task.tracked_seconds + elapsed;

        tx.execute(
            "UPDATE tasks SET status='pending', active_since=NULL, \
             tracked_seconds=?1, rev=?2, modified=?3 WHERE id=?4",
            params![total, task.rev + 1, ts, task.id],
        )?;
        insert_event(
            &tx,
            Entity::Task,
            &task.id,
            "stop",
            // D189: the interval this closes, so a merge can place the close
            // after its start whatever the two machines' clocks said.
            &{
                let mut stop = json!({
                    "tracked": iso_duration(elapsed),
                    "interval_started": task.active_since,
                });
                if let Some(by) = &claim_forced {
                    stop["claim_forced"] = json!(by);
                }
                stop
            },
        )?;
        tx.commit()?;

        Ok(commands::TaskStopped {
            interval: iso_duration(elapsed),
            tracked: iso_duration(total),
            short_id: task.short_id,
            title: task.title,
        }
        .into())
    }

    // ---- task.claim / task.release (D236) -------------------------------------

    /// `task.claim` — take, renew or take over a lease on a task (D236).
    /// Params: `ref`, `lease` (`estimate`'s duration grammar, default
    /// `DEFAULT_LEASE_SECS`, at most `MAX_LEASE_SECS`), `actor`.
    ///
    /// The holder is D140's actor key; a call naming none holds as `user`.
    /// A live lease held by someone else is `conflict`, naming the holder and
    /// the expiry. The same holder renews; an expired lease is anyone's, and a
    /// different holder taking it is a `takeover`. Liveness is read against the
    /// clock (D29's rule), so nothing sweeps expired leases.
    pub fn task_claim(&self, p: &Value) -> Result<Value, ApiError> {
        let target = ref_param(p)?.clone();
        let holder = claim_holder(p)?;
        let lease = match opt_str_nonempty(p, "lease")? {
            Some(raw) => parse_lease(&raw)?,
            None => DEFAULT_LEASE_SECS,
        };
        let expected_rev = opt_i64(p, "expected_rev")?;
        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_value_on(&tx, &target)?;
        guard_rev(expected_rev, &task)?;
        let (op, expires) = self.claim_within(&tx, &task, &holder, lease)?;
        tx.commit()?;
        Ok(json!({
            "short_id": task.short_id,
            "title": task.title,
            "op": op.name(),
            "claimed_by": holder,
            "claim_expires": expires,
            "_rev": task.rev + 1,
        }))
    }

    /// The body of `task.claim` on an open transaction (D236), shared with
    /// `task.start`'s `claim` so a refused start takes its claim with it
    /// (D291). Writes the claim and its event; the caller commits.
    fn claim_within(
        &self,
        tx: &rusqlite::Transaction,
        task: &Task,
        holder: &str,
        lease: i64,
    ) -> Result<(ClaimOp, String), ApiError> {
        if task.status.is_terminal() {
            return Err(ApiError::conflict(format!(
                "cannot claim {} {} task: only open work takes a claim",
                article_for_status(task.status),
                task.status.as_str()
            )));
        }
        // D236 beside D140: a running task is its clock owner's work, claimed
        // or not — the owner being the identity its start recorded.
        let now_ts = crate::clock::now();
        let held = Self::claim_on(tx, &task.id)?;
        if task.status == Status::Active {
            let clock = self.clock_holder_of(&task.id)?;
            if clock != holder {
                return Err(ApiError::conflict(format!(
                    "#{} is running on {clock}'s clock; it is that session's work, so it \
                     cannot be claimed by {holder} (D236)",
                    task.short_id
                )));
            }
        }
        let op = match held {
            Some((by, until)) if by == holder => {
                if lease_is_live(&until, now_ts) {
                    ClaimOp::Renew
                } else {
                    ClaimOp::Claim
                }
            }
            Some((by, until)) if lease_is_live(&until, now_ts) => {
                return Err(claimed_elsewhere(task.short_id, &by, &until));
            }
            Some((by, _)) => ClaimOp::Takeover(by),
            None => ClaimOp::Claim,
        };
        let expires = lease_end(now_ts, lease)?.to_string();
        write_claim(tx, task, holder, &expires, &op, true)?;
        Ok((op, expires))
    }

    /// `task.release` — give a claim up (D236). Params: `ref`, `actor`.
    ///
    /// Only the holder releases; a task with no claim, or one held by somebody
    /// else, is `conflict`. An expired lease of the caller's own releases too.
    pub fn task_release(&self, p: &Value) -> Result<Value, ApiError> {
        let target = ref_param(p)?.clone();
        let holder = claim_holder(p)?;
        let force_claim = opt_bool(p, "force_claim")?.unwrap_or(false);
        let expected_rev = opt_i64(p, "expected_rev")?;
        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_value_on(&tx, &target)?;
        guard_rev(expected_rev, &task)?;
        let Some((by, until)) = Self::claim_on(&tx, &task.id)? else {
            return Err(ApiError::conflict(format!(
                "#{} is not claimed; there is nothing to release",
                task.short_id
            )));
        };
        // An expired lease is anyone's to clear, no `force_claim` needed; a
        // live one is the holder's, or `force_claim`'s.
        let live = lease_is_live(&until, crate::clock::now());
        if live && by != holder && !force_claim {
            return Err(ApiError::conflict(format!(
                "#{} is claimed by {by} until {until}, not by {holder}; only the holder \
                 releases a claim, or force_claim:true (--force-claim) takes it from a holder \
                 that is gone",
                task.short_id
            )));
        }
        let forced = live && by != holder;
        let mut payload = json!({ "holder": by });
        if !live {
            payload["expired"] = json!(true);
        }
        if forced {
            payload["claim_forced"] = json!(by);
        }
        if by != holder {
            payload["by"] = json!(holder);
        }
        let ts = now();
        tx.execute(
            "UPDATE tasks SET claimed_by = NULL, claim_expires = NULL, rev = ?1, modified = ?2 \
             WHERE id = ?3",
            params![task.rev + 1, ts, task.id],
        )?;
        crate::storage::as_actor(Some(holder.clone()), || {
            insert_event(&tx, Entity::Task, &task.id, "release", &payload)
        })?;
        tx.commit()?;
        Ok(json!({
            "short_id": task.short_id,
            "title": task.title,
            "released_by": holder,
            "forced": forced,
            "_rev": task.rev + 1,
        }))
    }

    /// The stored claim on `task_id`, live or not: `(holder, expires)`.
    pub(super) fn claim_on(
        conn: &rusqlite::Connection,
        task_id: &str,
    ) -> Result<Option<(String, String)>, ApiError> {
        let row: Option<(Option<String>, Option<String>)> = conn
            .query_row(
                "SELECT claimed_by, claim_expires FROM tasks WHERE id = ?1",
                params![task_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(match row {
            Some((Some(by), Some(until))) => Some((by, until)),
            _ => None,
        })
    }

    // ---- task.adjust_tracked --------------------------------------------------

    /// `task.adjust_tracked` — correct a task's tracked total by a signed
    /// `delta` (`-2h25m`, `+30m`), with a required `reason` (D166).
    ///
    /// The delta is folded into `tracked_seconds`, so every reader of the total
    /// — `report.outcomes`' calibration first — sees the corrected figure with
    /// no change of its own, and into `tracked_adjustment_seconds`, so a read
    /// can say how much of it is correction. It writes its own
    /// `adjust_tracked` event carrying the delta in seconds and the reason,
    /// which is what makes `undo` exact for it. Any status, `done` included:
    /// the time a stalled harness banked is found after the task closed.
    ///
    /// Refuses (`bad_request`) a delta that would take the STORED total below
    /// zero. A running interval does not count toward that floor — it is not
    /// banked yet, and a negative column would fail `store.import`'s own check
    /// on the next restore.
    pub fn task_adjust_tracked(&self, p: &Value) -> Result<Value, ApiError> {
        let target = ref_param(p)?.clone();
        let raw = req_str(p, "delta")?;
        let reason = req_str(p, "reason")?;
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(ApiError::bad_request(
                "reason must say why tracked time is being corrected",
            ));
        }
        let delta = datetime::parse_signed_duration(&raw)?;

        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_value_on(&tx, &target)?;
        let total = task.tracked_seconds.saturating_add(delta);
        if total < 0 {
            return Err(ApiError::bad_request(format!(
                "#{} has {} of tracked time banked, so {raw} would take it below zero",
                task.short_id,
                crate::datetime::human_duration(task.tracked_seconds)
            )));
        }
        let adjustment = task.tracked_adjustment_seconds.saturating_add(delta);
        let now_ts = crate::clock::now();
        let ts = now_ts.to_string();
        tx.execute(
            "UPDATE tasks SET tracked_seconds=?1, tracked_adjustment_seconds=?2, \
             rev=?3, modified=?4 WHERE id=?5",
            params![total, adjustment, task.rev + 1, ts, task.id],
        )?;
        insert_event(
            &tx,
            Entity::Task,
            &task.id,
            "adjust_tracked",
            &json!({ "delta_seconds": delta, "reason": reason }),
        )?;
        tx.commit()?;

        // As `task.get` would answer it: the running interval included.
        let reported = task.tracked_at(now_ts).saturating_add(delta);
        Ok(json!({
            "short_id": task.short_id,
            "title": task.title,
            "delta": signed_iso_duration(delta),
            "tracked": iso_duration(reported),
            "tracked_adjustment": signed_iso_duration(adjustment),
            "_rev": task.rev + 1,
        }))
    }

    // ---- task.done -----------------------------------------------------------

    /// `task.done` — complete a task. Param: `ref`. `pending|active -> done`;
    /// an active task's open interval is closed on the way, so finishing
    /// directly never silently loses the time already tracked.
    ///
    /// Also the point recurrence spawns the next instance and dependents may
    /// become unblocked — both consequences of the same commit, so history and
    /// state cannot disagree about them.
    pub fn task_done(&self, p: &Value) -> Result<Value, ApiError> {
        match self.task_done_inner(p, None)? {
            MergeDone::Completed(out) => Ok(out),
            _ => Err(ApiError::internal("task.done answered without completing")),
        }
    }

    /// A merge's completion (D239). The decision is made here, inside the
    /// completing transaction and nowhere else: a task no longer open is
    /// [`MergeDone::NotOpen`], one with a check that has not passed or an
    /// open blocker is [`MergeDone::Held`] with the reasons worded, and one
    /// with no live note `pin` to pin as its delivery note is
    /// [`MergeDone::NeedsNote`] — the caller writes the note in its own commit
    /// and asks again. Only then is it completed, the note pinned by id. A
    /// merge also completes a backlog task: a merged PR is delivered work
    /// whatever the schedule said.
    pub(super) fn task_done_merged(
        &self,
        p: &Value,
        pin: Option<&str>,
    ) -> Result<MergeDone, ApiError> {
        self.task_done_inner(p, Some(pin))
    }

    fn task_done_inner(
        &self,
        p: &Value,
        merge: Option<Option<&str>>,
    ) -> Result<MergeDone, ApiError> {
        // Pure params first (#12/#13): correlation metadata and any
        // self-reported token usage are validated before the write lock,
        // exactly like every other parse-then-lock mutation.
        let correlation = commands::parse_correlation(p)?;
        let report = commands::parse_self_report(p)?;
        // D65: `tool` and `model` are facts about the completion, kept whether
        // or not the caller could also count tokens. Read off the report before
        // it is consumed, because `into_usage` folds them into a measurement
        // that only exists when a count was given.
        let (named_tool, named_model) = (report.tool.clone(), report.model.clone());
        let usage = report.into_usage(&correlation)?;
        // D138: which criteria this completion proved, and the one citation
        // covering them. Parsed here with the rest, before the lock.
        let checks_passed = opt_str_array(p, "checks_passed")?;
        let evidence = opt_str_nonempty(p, "evidence")?;
        // D291: a delivery note written in this transaction, before the
        // UPDATE, so the D165 pin below picks it as the newest live note.
        let annotation = opt_str_nonempty(p, "annotation")?;
        // D150: the override for a task whose dependencies are still open.
        // Absent is false, and false is the same thing as absent — there is no
        // "force: false" that means anything different from not asking.
        let force = opt_bool(p, "force")?.unwrap_or(false);
        let expected_rev = opt_i64(p, "expected_rev")?;
        // D236: `force` stays D150's (open dependencies); a claim is
        // overridden by its own flag.
        let actor = opt_str_nonempty(p, "actor")?;
        let force_claim = opt_bool(p, "force_claim")?.unwrap_or(false);
        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_on(&tx, p)?;
        guard_rev(expected_rev, &task)?;
        if let Some(pin) = merge {
            if let Some(early) = self.merge_done_gate(&tx, &task, pin)? {
                return Ok(early);
            }
        }
        let pin = merge.flatten();
        Self::done_status_gate(&task, merge.is_some())?;

        // D236, after the status check so the first refusal names the cause.
        // One read: the check, and the claim the UPDATE below clears.
        let closed = claim_close_guard(&tx, &task, actor.as_deref(), force_claim)?;
        let (claim_forced, ended_claim) = (closed.forced, closed.stored);

        // D150, finding #626. Completing a task whose dependencies are still
        // open used to succeed in silence — on a store that KNEW, and had said
        // so through `blocked: true` on the same task a moment earlier. The
        // one moment the fact would have changed what the caller did next is
        // the moment it went unsaid.
        //
        // Refused, and not answered with a warning field on a success: a
        // warning on a success IS the silent shape #626 named. The caller that
        // did not read `blocked` does not read `warning` either, the dependency
        // graph is left saying something nobody acted on, and the store keeps
        // no record that anything unusual happened. A refusal has to be
        // answered — with `force`, which is then a fact on the completion event
        // that `report.outcomes` counts under `forced`. That is D138's shape
        // (count it, do not block it) applied one level up: the ACT is not
        // blocked, only the silent version of it.
        //
        // Read inside the transaction, like `dependency.add`'s `is_blocked`:
        // the check and the UPDATE it guards must see one serialized snapshot,
        // or a blocker closing in the gap decides the refusal.
        //
        // AFTER the status match on purpose: a done/cancelled/backlog task is
        // told the thing that actually stops it, rather than being sent to
        // close a blocker that would not have helped.
        //
        // `task.cancel` and the `modify` path to cancellation stay open with
        // no force at all. Cancelling blocked work is precisely what
        // cancelling is for — the usual reason a task sits behind a blocker
        // forever is that it should go away — and a cancel closes nothing that
        // depended on the blocker: it releases dependents (D11) rather than
        // claiming the work was carried out.
        let blockers = self.open_blockers(&task.id)?;
        if !force {
            refuse_open_blockers(&task, &blockers)?;
        }

        let now_ts = crate::clock::now();
        let ts = now_ts.to_string();
        // If it was active, close the open interval into tracked time.
        let elapsed = if task.status == Status::Active {
            seconds_between(task.active_since.as_deref(), now_ts)
        } else {
            0
        };
        let total = task.tracked_seconds + elapsed;

        // A recurring template spawns its next instance on completion (D2).
        // Tags belong to the same locked snapshot as the template row.
        let template_tags = task_tags(&tx, &task.id)?;
        let noted = delivery_note(&tx, &task, annotation.as_deref(), &ts)?;
        let revs = 1 + i64::from(noted.is_some());
        let pin = pin.or(noted.as_deref());
        // D165: the newest live note at this instant is the delivery note,
        // pinned so a note written after completion cannot displace it on the
        // card. Ordered by id, the order `annotations_page` pages in. D291: a
        // note this completion wrote is pinned by its id, not looked up.
        tx.execute(
            "UPDATE tasks SET status='done', completed=?1, active_since=NULL, \
             tracked_seconds=?2, rev=?3, modified=?4, delivered_annotation_id=COALESCE(?6, ( \
                 SELECT id FROM annotations WHERE task_id=?5 AND removed IS NULL \
                 ORDER BY id DESC LIMIT 1)) \
             WHERE id=?5",
            params![ts, total, task.rev + revs, ts, task.id, pin],
        )?;
        // #12: the done event carries the correlation record for this
        // completion — see `commands::Correlation` for why it lives in the
        // event payload rather than on the task row.
        // D215: `from` is the status this completion left, so `undo` can put it
        // back; with `interval_started` it also says how long the closed
        // interval was (`completed` minus the start).
        let mut done_payload = json!({ "completed": ts, "from": task.status.as_str() });
        // D236: the claim this completion ends, so `undo` can put it back.
        if let Some((by, until)) = &ended_claim {
            done_payload["claim"] = json!({ "holder": by, "expires": until });
        }
        // D189: completing a running task closes its interval, and names it.
        if task.status == Status::Active {
            done_payload["interval_started"] = json!(task.active_since);
        }
        correlation.apply(&mut done_payload);
        // D150: the durable half of the override. Reaching here with blockers
        // in hand means `force` was passed, so this is the record of a
        // completion that went ahead of its dependencies — with WHICH ones
        // were open at that instant, which is the part nothing else can
        // reconstruct once they close. Short_ids and not titles: the event is
        // the fact, and a title is re-readable from the task.
        //
        // Written only when something was actually overridden. `force` on an
        // unblocked task overrode nothing, so the payload stays exactly as it
        // has always been — `report.outcomes` counts overrides, not callers
        // who pass the flag by habit.
        stamp_done_overrides(
            &mut done_payload,
            &blockers,
            claim_forced.as_deref(),
            [("tool", &named_tool), ("model", &named_model)],
        );
        // #13: a self-report is one measurement row in the SAME transaction,
        // echoed in this done event's payload — NOT a second `token.add`
        // event, because one mutation writes exactly one event (the invariant
        // tests/engine.rs pins), and the completion is the occurrence the
        // measurement belongs to.
        if let Some(u) = &usage {
            done_payload["tokens"] = tokens::record_token_usage(&tx, &task.id, u)?;
        }
        let checks_before =
            Self::pass_checks(&tx, &task, &checks_passed, evidence.as_deref(), &ts)?;
        if !checks_before.is_empty() {
            done_payload["checks_before"] = json!(checks_before);
        }
        insert_event(&tx, Entity::Task, &task.id, "done", &done_payload)?;

        // Spawn the next recurring instance in the SAME transaction: if this
        // fails, the whole completion rolls back — no orphan spawn, no event.
        let spawned = self.spawn_next(&tx, &task, &template_tags, &ts)?;

        // Which dependents just became fully unblocked?
        let unblocked = Self::compute_unblocked(&tx, &task.id)?;
        tx.commit()?;

        let mut out = json!({
            "status": "done",
            "completed": ts,
            "unblocked": unblocked,
            // Finding #3 (audit-2026-09): `done` echoed no name of the task it
            // acted on, and the tracked-vs-estimate comparison — the entire
            // payoff of typing `est:2h` at capture time — was left for a
            // separate `show`. Both are already in hand from the row read
            // above, at no extra query.
            "short_id": task.short_id,
            "title": task.title,
            "tracked": iso_duration(total),
            "estimate": task.estimate,
        });
        // D150: the response half, additive and present only on a completion
        // that actually overrode something — the unblocked path answers byte
        // for byte as it did before, which is what every existing client reads.
        // `blocked_by` carries the `{short_id, title}` row `unmet_blockers`
        // already uses on `task.get`, so a caller reads one vocabulary for
        // blockers rather than two.
        if !blockers.is_empty() {
            out["forced"] = json!(true);
            out["blocked_by"] = json!(blockers
                .iter()
                .map(|b| json!({ "short_id": b.short_id, "title": b.title }))
                .collect::<Vec<_>>());
        }
        if let Some(sp) = spawned {
            out["spawned"] = sp;
        }
        self.done_hints(&mut out, &task, usage.is_none(), &named_tool, &named_model)?;
        Ok(MergeDone::Completed(out))
    }

    fn merge_done_gate(
        &self,
        tx: &Connection,
        task: &Task,
        pin: Option<&str>,
    ) -> Result<Option<MergeDone>, ApiError> {
        if !matches!(
            task.status,
            Status::Pending | Status::Active | Status::Backlog
        ) {
            return Ok(Some(MergeDone::NotOpen(task.status)));
        }
        let held = self.merge_hold_back(tx, &task.id)?;
        if !held.is_empty() {
            return Ok(Some(MergeDone::Held(held)));
        }
        let pinned: i64 = tx.query_row(
            "SELECT COUNT(*) FROM annotations WHERE id = ?1 AND task_id = ?2 \
             AND removed IS NULL",
            params![pin, task.id],
            |r| r.get(0),
        )?;
        if pinned == 0 {
            return Ok(Some(MergeDone::NeedsNote));
        }
        Ok(None)
    }

    fn done_status_gate(task: &Task, merging: bool) -> Result<(), ApiError> {
        match task.status {
            Status::Pending | Status::Active => {}
            Status::Backlog if merging => {}
            Status::Triage => return Err(Self::triage_refusal(task, "complete")),
            Status::Backlog => {
                return Err(ApiError::conflict(format!(
                    "cannot complete a backlog task (only pending|active -> done){}",
                    Self::backlog_escape_hint(task, crate::clock::now())
                )));
            }
            other => {
                return Err(ApiError::conflict(format!(
                    "cannot complete {} {} task (only pending|active -> done)",
                    article_for_status(other),
                    other.as_str()
                )));
            }
        }
        Ok(())
    }

    fn pass_checks(
        tx: &Connection,
        task: &Task,
        checks_passed: &[String],
        evidence: Option<&str>,
        ts: &str,
    ) -> Result<Vec<Value>, ApiError> {
        // D138. Refused WHOLE rather than half-applied: a completion that
        // marked what it could and reported an error about the rest would
        // leave the caller unable to tell which happened, and this is inside
        // the same transaction as the completion, so the refusal takes the
        // completion with it.
        // D215: what each proven criterion held before, for `undo`.
        let mut checks_before: Vec<Value> = Vec::new();
        for named in checks_passed {
            // D291: a 1-based position, as `check.set` takes it, names the
            // check without its id; anything else is an id.
            let resolved;
            let id = match named.parse::<i64>() {
                Ok(n) if n >= 1 && named.bytes().all(|c| c.is_ascii_digit()) => {
                    resolved =
                        relationships::check_id_on(tx, task, relationships::CheckRef::Position(n))?;
                    &resolved
                }
                _ => named,
            };
            let prior: Option<(String, Option<String>)> = tx
                .query_row(
                    "SELECT state, evidence FROM checks WHERE id = ?1 AND task_id = ?2",
                    params![id, task.id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if let Some((state, ev)) = prior {
                checks_before.push(json!({ "id": id, "state": state, "evidence": ev }));
            }
            let changed = tx.execute(
                "UPDATE checks SET state = 'passed', evidence = COALESCE(?1, evidence), \
                 modified = ?2 WHERE id = ?3 AND task_id = ?4",
                params![evidence, ts, id, task.id],
            )?;
            if changed == 0 {
                return Err(relationships::no_such_check(tx, task, id)?);
            }
        }
        Ok(checks_before)
    }

    fn done_hints(
        &self,
        out: &mut Value,
        task: &Task,
        usage_missing: bool,
        named_tool: &Option<String>,
        named_model: &Option<String>,
    ) -> Result<(), ApiError> {
        // D50: a completion with no self-report nudges the machine caller
        // toward the primary channel. Response key only — built after the
        // commit, so it can never leak into the done event — and it asserts
        // nothing about ownership or spend: whether tokens were spent at all
        // is exactly what nobody but the caller knows.
        // D65: three states, and the response names which one it is. Saying
        // only what is missing is what made the old refusal feel arbitrary —
        // a caller who supplied everything it could observe was told, twice,
        // about the one thing it could not.
        //
        // #211: the hint is a claim about the TASK's measurement state, not
        // about whether THIS call carried params — `usage.is_none()` alone
        // cannot tell "nobody has self-reported yet" from "a self-report
        // already covers this task via an earlier `token.add`, and this
        // particular completion just did not repeat it". The engine already
        // knows the difference (`attribution::compute_attribution` reads the
        // same `token_usage` rows to skip log-parse for exactly this task),
        // so the hint reads it too rather than contradicting a fact the
        // engine has in hand.
        // D138: an unproven completion is COUNTED, not blocked. Refusing here
        // breaks every caller that exists, makes `done` unreachable for
        // criteria nobody can mechanically prove (which is most of them), and
        // is authority a store called BETWEEN turns does not have — a refusal
        // is something the caller routes around, not something that stops the
        // work. D65 settled the shape: make the value change something rather
        // than refuse it. What gives this teeth is `report.outcomes`' own
        // `unproven` metric, where a maintainer sees the pattern instead of an
        // agent hitting one wall at a time.
        //
        // Silent when every check passed, including when there are no criteria
        // at all: a hint on the good path teaches the reader to stop reading
        // hints, and every completion that exists today must keep answering
        // exactly as it did.
        //
        // D205: a FAILED check is unproven too, and named apart from the open
        // ones — "nobody looked" and "it was looked at and failed" are
        // different news. The CLI prints the first clause, so both counts
        // live there.
        let (failed, still_open): (i64, i64) = self.conn.query_row(
            "SELECT COALESCE(SUM(state = 'failed'), 0), COALESCE(SUM(state = 'open'), 0) \
             FROM checks WHERE task_id = ?1",
            params![task.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if failed > 0 || still_open > 0 {
            let noun = |n: i64| if n == 1 { "check" } else { "checks" };
            let what = match (failed, still_open) {
                (0, o) => format!("{o} acceptance {} still open", noun(o)),
                (f, 0) => format!("{f} acceptance {} failed", noun(f)),
                (f, o) => format!("{f} acceptance {} failed and {o} still open", noun(f)),
            };
            out["checks_hint"] = json!(format!(
                "completed with {what}; nothing was blocked, and `report.outcomes` counts this \
                 as an unproven completion. Pass checks_passed (with evidence) on completion, \
                 or check.set them first."
            ));
        }
        // D139: an overrun is named where the caller will see it, and named
        // FIRST — it is the one thing on this response that might change what
        // the reader does next. It stops nothing: the completion above already
        // happened, and a store an agent calls between turns could not have
        // stopped it anyway.
        if let Some(budget) = task.budget_tokens {
            let fresh = self.fresh_tokens(&task.id)?;
            if fresh > budget {
                out["budget_hint"] = json!(format!(
                    "over budget: {fresh} fresh tokens against a budget of {budget} \
                     (fresh = input + output + cache creation + any unsplit total; cache reads \
                     are not counted). \
                     Nothing was blocked — this is a size signal, and a task that blew its \
                     budget is usually one that was too big to hand to an agent whole."
                ));
            }
        }
        if usage_missing {
            let already_self_reported: bool = self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM token_usage WHERE task_id = ?1 AND source = ?2)",
                params![task.id, crate::tokens::SOURCE_SELF_REPORT],
                |r| r.get(0),
            )?;
            let recorded: Vec<&str> = [("tool", named_tool), ("model", named_model)]
                .into_iter()
                .filter_map(|(k, v)| v.as_ref().map(|_| k))
                .collect();
            out["tokens_hint"] = json!(if already_self_reported {
                "a self-report already covers this task; log-parse attribution still runs \
                 and takes over at higher confidence if it locates the transcript that \
                 measured this task (D188) — nothing further is needed here"
                    .to_string()
            } else if recorded.is_empty() {
                "no token counts were self-reported; log-parse attribution is \
                 a best-effort fallback — pass input_tokens/output_tokens/\
                 cache_read_tokens/cache_creation_tokens on completion for a \
                 reliable measurement"
                    .to_string()
            } else {
                format!(
                    "recorded {} on the completion event; no measurement was made because no \
                     token count was given — log-parse attribution is a best-effort fallback, \
                     and input_tokens/output_tokens/cache_read_tokens/cache_creation_tokens \
                     make it a measurement",
                    recorded.join(" and ")
                )
            });
        }
        Ok(())
    }

    /// What holds a merged task back (D239), worded for its note: the checks
    /// that have not passed, then the open blockers. Empty when nothing does.
    pub(super) fn merge_hold_back(
        &self,
        tx: &Connection,
        task_id: &str,
    ) -> Result<String, ApiError> {
        let mut unmet: Vec<String> = Vec::new();
        {
            let mut stmt = tx.prepare(
                "SELECT state, body FROM checks WHERE task_id = ?1 AND state <> 'passed' \
                 ORDER BY position",
            )?;
            let rows = stmt.query_map(params![task_id], |r| {
                Ok(format!(
                    "{} \"{}\"",
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?
                ))
            })?;
            for row in rows {
                unmet.push(row?);
            }
        }
        let blockers: Vec<String> = self
            .open_blockers(task_id)?
            .iter()
            .map(|b| format!("#{}", b.short_id))
            .collect();
        let mut why = Vec::new();
        if !unmet.is_empty() {
            let noun = if unmet.len() == 1 { "check" } else { "checks" };
            why.push(format!(
                "{} {noun} not passed: {}",
                unmet.len(),
                unmet.join("; ")
            ));
        }
        if !blockers.is_empty() {
            why.push(format!("blocked by {}", blockers.join(", ")));
        }
        Ok(why.join("; "))
    }

    /// D236: the holder of `task_id`'s live claim, if there is one.
    pub(super) fn live_claim_holder(&self, task_id: &str) -> Result<Option<String>, ApiError> {
        Ok(live_claim_on(&self.conn, task_id, crate::clock::now())?.map(|(by, _)| by))
    }

    /// If `template` carries a recurrence rule, create the next instance inside
    /// `tx` with its dates advanced per the rule (missed slots collapse to one,
    /// D2). Returns the spawned instance's summary, or `None` when there is no
    /// rule. `ts` is the completion instant (RFC3339); it is the reference `now`
    /// the collapse logic advances past.
    fn spawn_next(
        &self,
        tx: &Transaction,
        template: &Task,
        template_tags: &[String],
        ts: &str,
    ) -> Result<Option<Value>, ApiError> {
        let Some(rule_str) = template.recurrence.as_deref() else {
            return Ok(None);
        };
        let rule = recur::parse_rule(rule_str)?;
        let now_ts =
            parse_ts(ts).ok_or_else(|| ApiError::internal("completion timestamp unparseable"))?;

        // Anchor on the current due, else the scheduled, else midnight UTC of
        // the completion day. NOT the raw `now_ts`: every other date this tool
        // stores is a clean midnight or clock minute, and anchoring on the
        // unrounded completion instant carried its nanoseconds into the spawned
        // due forever, drifting a little further each cycle (audit #231.2).
        let anchor = template
            .due
            .as_deref()
            .or(template.scheduled.as_deref())
            .and_then(parse_ts)
            .unwrap_or_else(|| datetime::day_start_utc(now_ts));
        let next = recur::next_after(&rule, anchor, now_ts)?;
        let delta = next.as_second() - anchor.as_second();

        // Shift every present date field by the same delta so their relative
        // offsets are preserved; the anchor field lands exactly on `next`.
        let mut new_due = shift_ts(template.due.as_deref(), delta);
        let new_scheduled = shift_ts(template.scheduled.as_deref(), delta);
        let new_wait = shift_ts(template.wait.as_deref(), delta);
        if new_due.is_none() && new_scheduled.is_none() {
            new_due = Some(next.to_string());
        }
        // D191: `(spawned_from, due, scheduled)` is what one occurrence IS.
        // A completion after a reopen lands on the slot the first completion
        // already filled, and a second row there would be a duplicate the
        // next import folds away; so the slot spawns once.
        let slot_taken: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM tasks WHERE spawned_from = ?1 \
             AND due IS ?2 AND scheduled IS ?3)",
            params![template.id, new_due, new_scheduled],
            |r| r.get(0),
        )?;
        if slot_taken {
            return Ok(None);
        }

        // Same rule as `task_add`, on the shifted timestamps, against this
        // completion's instant rather than a second reading of the clock.
        let status = effective_status(
            Status::Backlog,
            new_wait.as_deref(),
            new_scheduled.as_deref(),
            now_ts,
        );
        let urg = urgency::score(template.priority, new_due.as_deref(), ts);

        // Carry the reminder onto the new instance (§9). A `due`-anchored offset
        // is symbolic, so it rides along unchanged and re-anchors on the new due
        // for free. An *absolute* remind is a date field like scheduled/wait, so
        // it shifts by the same delta — carrying it verbatim would hand the fresh
        // instance an already-past instant that fires the moment it spawns.
        let new_remind = match template.remind.as_deref().and_then(remind::parse_spec) {
            Some(remind::Remind::At(_)) => shift_ts(template.remind.as_deref(), delta),
            _ => template.remind.clone(),
        };

        let new_id = crate::clock::uuid_v7().to_string();
        let new_short = alloc_short_id(tx)?;
        tx.execute(
            &format!(
                "INSERT INTO tasks ({TASK_COLS}, spawned_from) VALUES \
                 (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23)"
            ),
            params![
                new_id,
                new_short,
                template.title,
                status.as_str(),
                template.priority.map(|x| x.as_str()),
                template.project,
                new_due,
                new_scheduled,
                new_wait,
                template.estimate,
                template.recurrence, // carry the rule forward
                urg,
                Option::<String>::None, // active_since
                0i64,                   // tracked_seconds
                1i64,                   // rev
                ts,
                ts,
                Option::<String>::None, // completed
                new_remind,
                // A recurring template's budget carries to each occurrence, as
                // `estimate` and `recurrence` do: the next instance is the same
                // work again and is the same size.
                template.budget_tokens,
                Option::<String>::None, // delivered_annotation_id
                0i64, // tracked_adjustment_seconds: the next occurrence has no time yet
                template.id,            // D170: spawned_from
            ],
        )?;
        for tag in template_tags {
            ensure_tag_link(tx, &new_id, tag)?;
        }
        // D170 (finding #628): the next occurrence is the same work again, so
        // it carries what describes the work — the OLDEST live note, verbatim,
        // as a new note of its own — and what would prove it done: every
        // check, reset to open with no evidence. Later notes are the history
        // of the occurrence that just closed and stay with it. No events of
        // their own: the spawn's `add` is the one event this spawn writes, so
        // `undo` (which refuses `add`) cannot peel the copies off it.
        tx.execute(
            "INSERT INTO annotations (id, task_id, body, created) \
             SELECT ?1, ?2, body, ?3 FROM annotations \
             WHERE task_id = ?4 AND removed IS NULL ORDER BY id LIMIT 1",
            params![crate::clock::uuid_v7().to_string(), new_id, ts, template.id],
        )?;
        let check_bodies: Vec<(String, i64)> = {
            let mut stmt = tx.prepare(
                "SELECT body, position FROM checks WHERE task_id = ?1 ORDER BY position",
            )?;
            let rows = stmt.query_map(params![template.id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<Result<_, _>>()?
        };
        for (body, position) in check_bodies {
            tx.execute(
                "INSERT INTO checks (id, task_id, body, state, evidence, position, created, \
                 modified) VALUES (?1, ?2, ?3, 'open', NULL, ?4, ?5, ?5)",
                params![
                    crate::clock::uuid_v7().to_string(),
                    new_id,
                    body,
                    position,
                    ts
                ],
            )?;
        }
        insert_event(
            tx,
            Entity::Task,
            &new_id,
            "add",
            &json!({
                "title": template.title,
                "status": status.as_str(),
                "recurrence": template.recurrence,
                "spawned_from": template.id,
            }),
        )?;

        Ok(Some(json!({
            "short_id": new_short,
            "id": new_id,
            "status": status.as_str(),
            "due": new_due,
            "scheduled": new_scheduled,
        })))
    }

    /// Return short_ids of tasks that depend on `done_id` and now have *all*
    /// their dependencies resolved (i.e. closing this one cleared their last
    /// blocker). Both `task.done` and `task.cancel` call this — under D11 a
    /// cancelled blocker counts as resolved — so `done_id` is whichever task
    /// just closed, not necessarily a completed one. An empty result is a real
    /// answer, not a degenerate one: this list is what the CLI prints as "now
    /// actionable" and what an agent reads to decide what to pick up next.
    fn compute_unblocked(tx: &rusqlite::Transaction, done_id: &str) -> Result<Vec<i64>, ApiError> {
        // Only *open* dependents can "become actionable" — a dependent that is
        // itself already done/cancelled must never be reported as unblocked.
        let dependents: Vec<String> = {
            // Enum-derived, never caller text — see `Status::sql_in_list`.
            let open = Status::sql_in_list(Status::is_open);
            let mut stmt = tx.prepare(&format!(
                "SELECT d.task_id FROM dependencies d \
                 JOIN tasks t ON t.id = d.task_id \
                 WHERE d.depends_on_id = ?1 \
                 AND t.status IN ({open})",
            ))?;
            let rows = stmt.query_map(params![done_id], |r| r.get::<_, String>(0))?;
            let mut v = Vec::new();
            for r in rows {
                v.push(r?);
            }
            v
        };

        let mut out = Vec::new();
        for dep_task in dependents {
            // Count this dependent's still-unresolved blockers. A dependency is
            // resolved when it is `done` OR `cancelled` (DESIGN §3, D11), so a
            // cancelled blocker no longer keeps the dependent blocked.
            // Enum-derived, never caller text — see `Status::sql_in_list`.
            let terminal = Status::sql_in_list(Status::is_terminal);
            let remaining: i64 = tx.query_row(
                &format!(
                    "SELECT COUNT(*) FROM dependencies d \
                     JOIN tasks t ON t.id = d.depends_on_id \
                     WHERE d.task_id = ?1 AND t.status NOT IN ({terminal})"
                ),
                params![dep_task],
                |r| r.get(0),
            )?;
            if remaining == 0 {
                // `.optional()?`, not `.ok()`: the row provably exists (its id
                // came from the JOIN above, in this same transaction), so the
                // only thing a swallowed error could ever hide is a genuine
                // storage fault — shipped as a wrong list at `ok: true`.
                let sid = tx
                    .query_row(
                        "SELECT short_id FROM tasks WHERE id = ?1",
                        params![dep_task],
                        |r| r.get::<_, i64>(0),
                    )
                    .optional()?;
                if let Some(sid) = sid {
                    out.push(sid);
                }
            }
        }
        out.sort_unstable();
        Ok(out)
    }

    // ---- task.modify ---------------------------------------------------------

    /// `task.modify`'s `set` map is a bare `object` in the MCP schema — the
    /// one place among the closed vocabularies D34 covers (`status:`, sort
    /// keys, `task.get`'s params) with no schema to consult, so a caller who
    /// misspells a key had to go look. This is the accepted set, named in the
    /// same order the `match` below tests the keys, so `field not modifiable`
    /// can print it instead of leaving the caller to guess a second time.
    /// `modifiable_fields_are_all_accepted` below fails if a name is listed
    /// here but the match arm for it is renamed or removed — it cannot see
    /// the reverse (a new arm added without adding its name here), because
    /// nothing short of re-typing the match can enumerate its arms.
    pub(crate) const MODIFIABLE_FIELDS: &[&str] = &[
        "title",
        "priority",
        "project",
        "due",
        "scheduled",
        "wait",
        "estimate",
        "recurrence",
        "remind",
        "status",
        "budget_tokens",
        "tracked",
    ];

    /// `task.modify` — set fields on a task. Params: `ref`, `set` (a non-empty
    /// object), `expected_rev`.
    ///
    /// `expected_rev` is the optimistic-concurrency guard: when supplied and it
    /// does not match the row's current `rev`, the write is refused with
    /// `conflict` instead of overwriting whatever landed in between. The check
    /// runs after `BEGIN IMMEDIATE`, because the only authoritative row is the
    /// one inside the write lock.
    pub fn task_modify(&self, p: &Value) -> Result<Value, ApiError> {
        // Preserve the public validation order without loading store state:
        // callers have always seen a missing `ref` before errors in `set`.
        let _ = ref_param(p)?;
        let set = req_object(p, "set").map_err(|e| {
            ApiError::bad_request(format!("{} (modify requires a `set` object)", e.message))
        })?;
        if set.is_empty() {
            return Err(ApiError::bad_request(
                "`set` must contain at least one field",
            ));
        }
        let expected_rev = opt_i64(p, "expected_rev")?;
        // D236: who is modifying, and whether a cancel may go past a claim.
        let actor = opt_str_nonempty(p, "actor")?;
        let force_claim = opt_bool(p, "force_claim")?.unwrap_or(false);

        // Store-dependent validation starts only after BEGIN IMMEDIATE. Another
        // process may have changed the row after request parsing but before this
        // lock; the transaction's row is the only authoritative one.
        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_on(&tx, p)?;

        // Optional optimistic concurrency.
        // D32: read through the typed layer. As `.and_then(Value::as_i64)` this
        // guard FAILED OPEN — `expected_rev: "1"` was indistinguishable from no
        // guard at all, so the stale write landed and the caller was told `ok`.
        if let Some(exp) = expected_rev {
            if exp != task.rev {
                // Finding #7 (audit-2026-09): every other refusal in this tool
                // names the mechanism and the next step (`undo`'s conflict is
                // four sentences of it); this one named two numbers. `data`
                // carries the current row so a retry costs one round trip —
                // `set` again with `expected_rev` bumped — not a `show` first.
                return Err(stale_rev(exp, &task));
            }
        }

        // ONE instant for the whole modify (as `task_add` does): every date
        // field in `set` resolves `today`/`tomorrow` against the same clock —
        // per-field reads could resolve `due:"today"` and `wait:"today"` in
        // one call across midnight — and the stored `modified`/urgency pair
        // below derives from it too.
        let now_ts = crate::clock::now();

        let ModifyPlan {
            priority,
            due,
            scheduled,
            wait,
            remind_effective,
            assignments,
            cancelling,
            project_target,
            new_tracked_seconds,
        } = Self::plan_modify(set, &task, now_ts)?;

        // #141/#142: the same cross-field checks `task_add` runs, over the
        // EFFECTIVE post-merge values — so a modify is caught whichever side
        // of either combination it moves: a `due` set past an untouched
        // `wait`, a `wait` set past an untouched `due`, an offset `remind`
        // added with no `due`, or `due` cleared out from under one.
        check_dates_not_inverted(due.as_deref(), scheduled.as_deref(), wait.as_deref())?;
        check_remind_has_anchor(remind_effective.as_deref(), due.as_deref())?;

        // The operation instant, as the stored string — see `task_add`.
        let ts = now_ts.to_string();
        let new_urg = urgency::score_at(priority, due.as_deref(), &task.created, now_ts);
        let new_rev = task.rev + 1;

        if let Some(name) = &project_target {
            require_live_project(&tx, name)?;
        }
        // D215: what every column this call writes held before it, for `undo`.
        // `tracked` and a cancellation of a running task write columns that
        // are not in `assignments`, so they are named here too. First reading
        // wins: the original value, whichever branch writes it first.
        // D236: one read — the check, and the claim the cancellation's write
        // clears, so `undo` can put it back.
        let (claim_forced, ended_claim) = if cancelling {
            let closed = claim_close_guard(&tx, &task, actor.as_deref(), force_claim)?;
            (closed.forced, closed.stored)
        } else {
            (None, None)
        };
        let mut before = serde_json::Map::new();
        let mut wrote: Vec<&str> = assignments.iter().map(|(c, _)| *c).collect();
        if new_tracked_seconds.is_some() {
            wrote.extend(["tracked_seconds", "tracked_adjustment_seconds"]);
        }
        if cancelling && task.status == Status::Active {
            wrote.extend(["active_since", "tracked_seconds"]);
        }
        for col in wrote {
            if !before.contains_key(col) {
                before.insert(col.to_string(), column_json(&tx, &task.id, col)?);
            }
        }
        for (col, val) in &assignments {
            update_column(&tx, &task.id, col, val)?;
        }
        // D98: an explicit correction, applied before the cancel branch below
        // reads a base to add the closing interval onto — so `tracked` and
        // `status:cancelled` in the same call compose (correct, then close)
        // rather than one silently overwriting the other.
        if let Some(secs) = new_tracked_seconds {
            tx.execute(
                // D166: an absolute total replaces whatever the corrections
                // added up to, so there is no adjustment left to report.
                "UPDATE tasks SET tracked_seconds=?1, tracked_adjustment_seconds=0 WHERE id=?2",
                params![secs, task.id],
            )?;
        }
        // tasqx audit #174 (D69 gap): `assignments` already holds the RESOLVED
        // form of every field this call named — `due:"friday"` as its ISO
        // instant, `estimate:"90m"` as `PT90M` — because that is what
        // `update_column` just wrote. The caller sent ambiguous NL text and
        // has had no way to learn what it parsed into short of a second
        // `task.get` round trip. Echoing it back is additive to the frozen
        // result (D56) and mirrors `task.add`'s D85 echo of the same class of
        // caller-can't-predict-the-parse value.
        let resolved_set: Value = Value::Object(
            assignments
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
        );
        // Cancelling a running task closes its open interval into tracked time
        // and clears active_since, exactly as task.stop/task.done would.
        if cancelling && task.status == Status::Active {
            let elapsed = seconds_between(task.active_since.as_deref(), now_ts);
            let base = new_tracked_seconds.unwrap_or(task.tracked_seconds);
            tx.execute(
                "UPDATE tasks SET active_since=NULL, tracked_seconds=?1 WHERE id=?2",
                params![base + elapsed, task.id],
            )?;
        }
        tx.execute(
            "UPDATE tasks SET urgency=?1, rev=?2, modified=?3 WHERE id=?4",
            params![new_urg, new_rev, ts, task.id],
        )?;
        insert_event(&tx, Entity::Task, &task.id, "modify", &{
            let mut payload = set.clone();
            payload.insert("before".to_string(), Value::Object(before));
            if let Some(by) = &claim_forced {
                payload.insert("claim_forced".to_string(), json!(by));
            }
            if let Some((by, until)) = &ended_claim {
                payload.insert(
                    "claim".to_string(),
                    json!({ "holder": by, "expires": until }),
                );
            }
            Value::Object(payload)
        })?;
        tx.commit()?;

        let mut out = json!({ "short_id": task.short_id, "_rev": new_rev, "set": resolved_set });
        if let Some(title) = out["set"]["title"].as_str().map(str::to_string) {
            with_title_warning(&mut out, &title);
        }
        Ok(out)
    }

    fn plan_modify(
        set: &serde_json::Map<String, Value>,
        task: &Task,
        now_ts: Timestamp,
    ) -> Result<ModifyPlan, ApiError> {
        // Whitelist of modifiable columns; recompute urgency if inputs change.
        let mut priority = task.priority;
        let mut due = task.due.clone();
        // #141/#142: the EFFECTIVE post-merge values, so the cross-field
        // checks below see the same task `task_add` would have seen, whether
        // this call named the field or is only affecting it by leaving it
        // alone (a `due` change against an untouched `wait`, or vice versa).
        let mut scheduled = task.scheduled.clone();
        let mut wait = task.wait.clone();
        let mut remind_effective = task.remind.clone();
        let mut assignments: Vec<(&str, Value)> = Vec::new();
        // Set when the only sanctioned lifecycle edit — cancellation — is requested.
        let mut cancelling = false;
        // D23: the project this modify moves the task into, if any (None for an
        // unchanged or cleared project). Validated inside the write tx below.
        let mut project_target: Option<String> = None;
        // D98: a `tracked` correction, resolved to whole seconds. Kept apart
        // from `assignments` because `tracked_seconds` is an INTEGER column —
        // `update_column` below only knows TEXT and NULL, the shape every
        // other whitelisted field stores its value as.
        let mut new_tracked_seconds: Option<i64> = None;

        for (k, v) in set {
            match k.as_str() {
                "title" => {
                    // D36: the SAME rule `task.add` and `store.import` apply.
                    // This arm used to accept any string, so `set:{title:""}`
                    // wrote a store that exported fine and then failed its own
                    // import — D12's round trip breakable from the API.
                    // D13: `title` is deliberately NOT clearable — "a task with
                    // no title is not a task" — which the CLI enforces by
                    // leaving `title` out of `CLEARABLE`, so `--clear title`
                    // dies at parse time. `set:{title:null}` is this API's
                    // spelling of that same request, and it used to fall
                    // through to the generic wrong-type message ("send a string
                    // or omit `title`"), which describes a type mistake rather
                    // than the rule actually being enforced. A caller trying to
                    // erase a title was told nothing about erasing being the
                    // refused part. One request, one answer, on both surfaces.
                    if v.is_null() {
                        return Err(ApiError::bad_request(
                            "title cannot be cleared — a task with no title is not a task; send a new title, or cancel the task if it is not real work",
                        ));
                    }
                    let s = req_str_value("title", Some(v))?;
                    assignments.push(("title", Value::String(s)));
                }
                "priority" => {
                    if v.is_null() {
                        priority = None;
                        assignments.push(("priority", Value::Null));
                    } else {
                        let s = v
                            .as_str()
                            .ok_or_else(|| ApiError::bad_request("priority must be a string"))?;
                        let pr = Priority::parse(s).ok_or_else(|| {
                            ApiError::bad_request(format!(
                                "invalid priority: {s} (expected one of: {})",
                                Priority::accepted()
                            ))
                        })?;
                        priority = Some(pr);
                        assignments.push(("priority", Value::String(pr.as_str().to_string())));
                    }
                }
                "project" => {
                    // `project` is the only nullable field with no parser in
                    // front of it, so an empty string used to sail through and
                    // become a nameless bucket distinct from NULL. Reject it at
                    // the edge, exactly as due/scheduled/wait/estimate do, and
                    // keep `--clear project` the one way to empty the field.
                    if v.as_str().is_some_and(|s| s.trim().is_empty()) {
                        return Err(ApiError::bad_request(
                            "project cannot be empty — use `--clear project` to remove it",
                        ));
                    }
                    // D23: a move must land somewhere the project list shows,
                    // exactly as an add must. Validated below inside the write
                    // transaction, not here, so a racing `project.archive`
                    // serializes against it (`null` clears and needs no check).
                    project_target = v.as_str().map(str::to_string);
                    assignments.push(("project", nullable_string(v, "project")?));
                }
                "due" => {
                    let norm = nullable_when(v, "due", now_ts)?;
                    due = norm.as_str().map(str::to_string);
                    assignments.push(("due", norm));
                }
                "scheduled" => {
                    let norm = nullable_when(v, "scheduled", now_ts)?;
                    scheduled = norm.as_str().map(str::to_string);
                    assignments.push(("scheduled", norm));
                }
                "wait" => {
                    let norm = nullable_when(v, "wait", now_ts)?;
                    wait = norm.as_str().map(str::to_string);
                    assignments.push(("wait", norm));
                }
                "estimate" => assignments.push(("estimate", nullable_duration(v, "estimate")?)),
                "tracked" => {
                    // D98: the audit's "tracked time can never be corrected"
                    // gap — a timer left running overnight banks hours onto a
                    // task with no way back once anything else is logged
                    // (`undo` reaches only the immediately preceding event).
                    // Same duration grammar `estimate` takes, but resolved to
                    // seconds rather than stored as the ISO string itself: the
                    // column is `tracked_seconds`, read back as arithmetic
                    // everywhere (`report.summary`'s `tracked_total`,
                    // `task.stop`'s running total), not as text. `null`
                    // clears it to zero — there is no "never tracked" state
                    // distinct from `PT0S`, so a cleared task reads exactly
                    // like one that was never timed.
                    new_tracked_seconds = Some(if v.is_null() {
                        0
                    } else {
                        let s = v.as_str().ok_or_else(|| {
                            ApiError::bad_request("tracked must be a string or null")
                        })?;
                        let iso = datetime::parse_duration(s)?;
                        duration_secs(&iso).ok_or_else(|| {
                            ApiError::bad_request(format!("tracked duration out of range: {s}"))
                        })?
                    });
                }
                "recurrence" => {
                    // Set a rule (validated + normalized) or clear it with null
                    // — the sanctioned "stop recurring" path (DESIGN §10, D2).
                    if v.is_null() {
                        assignments.push(("recurrence", Value::Null));
                    } else {
                        let s = v.as_str().ok_or_else(|| {
                            ApiError::bad_request("recurrence must be a string or null")
                        })?;
                        let norm = recur::rule_to_string(&recur::parse_rule(s)?);
                        assignments.push(("recurrence", Value::String(norm)));
                    }
                }
                "remind" => {
                    // Set a reminder (validated + normalized, same parser as
                    // task.add) or clear it with null — the "stop reminding me"
                    // path (§9). A relative offset re-anchors automatically when
                    // `due` changes, so it is stored symbolically, not resolved.
                    if v.is_null() {
                        remind_effective = None;
                        assignments.push(("remind", Value::Null));
                    } else {
                        let s = v.as_str().ok_or_else(|| {
                            ApiError::bad_request("remind must be a string or null")
                        })?;
                        let norm = remind::spec_to_string(&remind::parse_remind(s, now_ts)?);
                        remind_effective = Some(norm.clone());
                        assignments.push(("remind", Value::String(norm)));
                    }
                }
                "budget_tokens" => {
                    // D139. Null clears it (D13's rule: `--clear` is the only
                    // way to unset), and a negative one is refused where it is
                    // parsed rather than stored and puzzled over later (D45) —
                    // a negative threshold would make `over` true on a task
                    // nobody has spent anything on.
                    if v.is_null() {
                        assignments.push(("budget_tokens", Value::Null));
                    } else {
                        let n = v.as_i64().filter(|n| *n >= 0).ok_or_else(|| {
                            ApiError::bad_request(
                                "budget_tokens must be a non-negative integer, or null to clear",
                            )
                        })?;
                        assignments.push(("budget_tokens", json!(n)));
                    }
                }
                "status" => {
                    // `status` in a modify is NOT a general lifecycle backdoor.
                    // The only transition it may drive is cancellation (DESIGN
                    // §7: "Cancellation goes through task.modify status:cancelled").
                    // Every other target (active/done/pending/backlog) must go
                    // through task.start/stop/done so their invariants
                    // (single-active D6, completed timestamp, interval closing)
                    // are enforced — otherwise this would produce
                    // invariant-violating rows.
                    let s = v
                        .as_str()
                        .ok_or_else(|| ApiError::bad_request("status must be a string"))?;
                    let st = Status::parse(s)
                        .ok_or_else(|| ApiError::bad_request(format!("invalid status: {s}")))?;
                    if st != Status::Cancelled {
                        return Err(ApiError::bad_request(format!(
                            "status can only be set to 'cancelled' via modify; \
                             use task.start/stop/done for other transitions (got {s})"
                        )));
                    }
                    // Cancel is only valid from a non-terminal state.
                    match task.status {
                        s if s.is_open() => {}
                        other => {
                            return Err(ApiError::conflict(format!(
                                "cannot cancel {} {} task",
                                article_for_status(other),
                                other.as_str()
                            )));
                        }
                    }
                    cancelling = true;
                    assignments.push(("status", Value::String(st.as_str().to_string())));
                }
                other => {
                    return Err(ApiError::bad_request(format!(
                        "field not modifiable: {other} (modifiable: {})",
                        Self::MODIFIABLE_FIELDS.join(", ")
                    )));
                }
            }
        }
        Ok(ModifyPlan {
            priority,
            due,
            scheduled,
            wait,
            remind_effective,
            assignments,
            cancelling,
            project_target,
            new_tracked_seconds,
        })
    }

    // ---- task.list -----------------------------------------------------------

    /// Load the complete task relation in a fixed number of statements, reading
    /// every side table ([`SnapshotParts::EVERYTHING`]). Bulk readers need the
    /// same relationship data to evaluate filters; grouping it here prevents
    /// each reader from drifting back to point queries. `store_export` is the
    /// one production caller that needs every part — everything narrower goes
    /// through [`Engine::load_task_snapshots_for`] directly.
    pub(super) fn load_task_snapshots_for(
        &self,
        parts: SnapshotParts,
        now: Timestamp,
    ) -> Result<Vec<TaskSnapshot>, ApiError> {
        self.load_task_snapshots_skipping(parts, now, &[])
    }

    /// [`Engine::load_task_snapshots_for`], leaving unread every task whose
    /// STORED status is in `skip` (#13), and its tags and blocked flag with it.
    /// `task.list` passes the statuses its filter proves cannot match
    /// ([`unmatchable_stored_statuses`]); every other reader passes none.
    pub(super) fn load_task_snapshots_skipping(
        &self,
        parts: SnapshotParts,
        now: Timestamp,
        skip: &[Status],
    ) -> Result<Vec<TaskSnapshot>, ApiError> {
        let (snapshots, statements) = self.load_task_snapshots_counted_for(parts, now, skip)?;
        // Per-variant, not the one global `SNAPSHOT_QUERY_COUNT`: a narrow
        // load legitimately runs fewer statements, so keeping the old constant
        // here would abort every debug-build `tasqx list` on this assert.
        debug_assert_eq!(statements, parts.statement_count());
        Ok(snapshots)
    }

    /// Count statements as they execute so the performance contract is
    /// directly regression-tested rather than inferred from the SQL text.
    /// Test-only since the widest variant now has no production caller that
    /// needs the count — `load_task_snapshots_for` asserts it internally.
    #[cfg(test)]
    pub(super) fn load_task_snapshots_counted(
        &self,
    ) -> Result<(Vec<TaskSnapshot>, usize), ApiError> {
        self.load_task_snapshots_counted_for(SnapshotParts::EVERYTHING, crate::clock::now(), &[])
    }

    /// The task rows and the blocked set, which every snapshot load reads
    /// ([`SnapshotParts::BASE_STATEMENTS`]), and the tags when `with_tags`,
    /// each leaving out the tasks whose stored status is in `skip`. Counts
    /// each statement it runs into `statements`.
    fn load_snapshot_base(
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
    fn snapshot_rows(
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
    fn tag_join(&self, skip: &[Status]) -> Result<HashMap<String, Vec<String>>, ApiError> {
        let mut stmt = self.conn.prepare(&tag_join_sql(skip))?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        group_tags(rows)
    }

    /// The ids of the blocked tasks, leaving out the tasks whose stored status
    /// is in `skip`.
    fn blocked_ids(&self, skip: &[Status]) -> Result<HashSet<String>, ApiError> {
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
    fn tags_of<'a>(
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

    /// Counting variant of [`Engine::load_task_snapshots_for`].
    /// `now` is one instant for the WHOLE load: every row's wait/schedule
    /// release is classified against the same clock, so two rows straddling a
    /// boundary within one list cannot disagree about what time it is.
    pub(super) fn load_task_snapshots_counted_for(
        &self,
        parts: SnapshotParts,
        now: Timestamp,
        skip: &[Status],
    ) -> Result<(Vec<TaskSnapshot>, usize), ApiError> {
        let mut statements = 0usize;
        let (tasks, mut tags, blocked) =
            self.load_snapshot_base(now, skip, parts.tags, &mut statements)?;

        // The edge LIST is a different read from the blocked SET above: export
        // needs every edge (to trim the ones leaving the exported set), while
        // `task.list` only needs the yes/no. Gated separately for that reason.
        let mut dependencies: HashMap<String, Vec<String>> = HashMap::new();
        if parts.depends_on {
            statements += 1;
            let mut stmt = self.conn.prepare(
                "SELECT d.task_id, t.id FROM dependencies d \
                 JOIN tasks t ON t.id = d.depends_on_id ORDER BY d.task_id, t.id",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (task_id, depends_on_id) = row?;
                dependencies.entry(task_id).or_default().push(depends_on_id);
            }
        }

        // Only `store.export` emits annotations. Building a `serde_json` object
        // per annotation for every task in the store — then dropping the lot
        // before rendering — was the bulk of what a `tasqx list` spent its time
        // on, and it grows with the log rather than with the requested page.
        let mut annotations: HashMap<String, Vec<Value>> = HashMap::new();
        if parts.annotations {
            statements += 1;
            // Removed (D113) annotations are tombstones, not history a backup
            // should carry forward — the same reason a filtered export trims
            // dependency edges rather than exporting a dangling one.
            // By `id`, not `created`: creation order, since UUIDv7 (D142, and
            // the same reason `export_docs` orders that way).
            let mut stmt = self.conn.prepare(
                "SELECT task_id, id, body, created FROM annotations WHERE removed IS NULL \
                 ORDER BY task_id, id",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    json!({
                        "id": row.get::<_, String>(1)?,
                        "body": row.get::<_, String>(2)?,
                        "created": row.get::<_, String>(3)?,
                    }),
                ))
            })?;
            for row in rows {
                let (task_id, annotation) = row?;
                annotations.entry(task_id).or_default().push(annotation);
            }
        }

        // D138, on the annotations gate and for the same reason: only
        // `store.export` emits the whole relation, and a task's criteria are
        // small but grow with the store rather than with the requested page.
        let mut checks: HashMap<String, Vec<Value>> = HashMap::new();
        if parts.annotations {
            statements += 1;
            let mut stmt = self.conn.prepare(
                "SELECT task_id, id, body, state, evidence, position, created, modified \
                 FROM checks ORDER BY task_id, position",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    json!({
                        "id": row.get::<_, String>(1)?,
                        "body": row.get::<_, String>(2)?,
                        "state": row.get::<_, String>(3)?,
                        "evidence": row.get::<_, Option<String>>(4)?,
                        "position": row.get::<_, i64>(5)?,
                        "created": row.get::<_, String>(6)?,
                        "modified": row.get::<_, String>(7)?,
                    }),
                ))
            })?;
            for row in rows {
                let (task_id, check) = row?;
                checks.entry(task_id).or_default().push(check);
            }
        }

        // Same gate, same reason as annotations above: `token_usage` is written
        // once per attributed turn and never pruned, so an ungated read here
        // put the growth of the telemetry log on the critical path of every
        // `tasqx list` — the exact cost this whole type exists to keep off it.
        let mut token_rows: HashMap<String, Vec<Value>> = HashMap::new();
        if parts.tokens {
            statements += 1;
            let mut stmt = self.conn.prepare(&format!(
                // By `id` for the reason the annotations query above gives
                // (D142): `token_usage.id` is UUIDv7 too, so it is creation
                // order without the variable-length-fraction hazard.
                "SELECT task_id, {} FROM token_usage ORDER BY task_id, id",
                tokens::TOKEN_COLS
            ))?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    tokens::measurement_from_row(row, 1)?,
                ))
            })?;
            for row in rows {
                let (task_id, measurement) = row?;
                token_rows.entry(task_id).or_default().push(measurement);
            }
        }

        let snapshots = tasks
            .into_iter()
            .map(|(task, spawned_from, claim)| {
                let id = &task.id;
                TaskSnapshot {
                    spawned_from,
                    claim,
                    read_at: now,
                    tags: tags.remove(id).unwrap_or_default(),
                    blocked: blocked.contains(id),
                    depends_on: dependencies.remove(id).unwrap_or_default(),
                    annotations: annotations.remove(id).unwrap_or_default(),
                    checks: checks.remove(id).unwrap_or_default(),
                    tokens: token_rows.remove(id).unwrap_or_default(),
                    task,
                }
            })
            .collect();
        Ok((snapshots, statements))
    }

    /// D272: `task.list`'s window without a `Task` per candidate. One pass
    /// reads the columns the filter, the claim rule and urgency need, in place,
    /// and keeps a sort skeleton for each matching row; only the window is
    /// sorted, and only its rows are read whole ([`Engine::lean_page`]).
    fn lean_window(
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
    fn lean_page(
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

    /// `task.list`'s window from the full read: every candidate read whole,
    /// as before D272. Taken for a `depends_on` projection, a token field or
    /// sort, and any sort key outside [`LEAN_SORT_KEYS`]. Returns the window,
    /// how many rows matched, and the id → short id map `depends_on` needs.
    fn full_window(
        &self,
        scope: &ListScope<'_>,
        sort_keys: &[SortKey],
        window: &FullWindow,
    ) -> Result<ListWindow, ApiError> {
        let FullWindow {
            want_deps,
            want_tokens,
            want_tags,
            offset,
            limit,
        } = *window;
        let (mut all, tags_later) =
            self.list_candidates(scope.filter, want_deps, want_tokens, scope.now)?;

        // `TaskSnapshot::depends_on` carries store ids; every surface an agent
        // reads names dependencies by `short_id` (`task.get` does), so one map
        // over the rows already in hand translates them. Built before the
        // filter drains `all`, because an edge may point at a task the filter
        // is about to drop and the reader still has to be able to name it.
        let short_ids: std::collections::HashMap<String, i64> = if want_deps {
            all.iter()
                .map(|s| (s.task.id.clone(), s.task.short_id))
                .collect()
        } else {
            std::collections::HashMap::new()
        };

        // Urgency has time-dependent terms (due proximity, age), so the value
        // persisted at write time goes stale. Recompute it for the fetched page
        // before sorting/rendering so "urgency-hot first" stays honest.
        // Carry each surviving task's tags (already fetched for the filter) so
        // the projection loop below reuses them instead of re-querying.
        // `blocked` is carried alongside the tags for the same reason: it is
        // already computed here for the filter, and throwing it away meant
        // `@blocked` could FILTER on a fact that `fields:["blocked"]` could not
        // RETURN. A caller wanting it per row had to issue one `task.get` each.
        // Paired with each surviving snapshot: the saturating sum of its own
        // measurements (#215), computed only when `want_tokens` gated the read
        // above — otherwise the default zero totals, never read back as a
        // number, only ever used to compare below and to render the `tokens`
        // field when projected.
        let mut tasks: Vec<ListRow> = Vec::new();
        for mut snapshot in all.drain(..) {
            let t = &mut snapshot.task;
            t.urgency = urgency::score_at(t.priority, t.due.as_deref(), &t.created, scope.now);
            let ctx = MatchCtx::from(&snapshot);
            // D236: the live claim, decided once for this row.
            let claim = live_claim_pair(&snapshot);
            // A caller choosing work — an `actor` AND `@working` — never gets
            // another holder's live claim. Every other list is a view.
            let others = |c: &str| claim.as_ref().is_some_and(|(by, _)| by != c);
            if scope.choosing_for.is_some_and(others) {
                continue;
            }
            if scope.filter.matches_with_claims(&ctx, &snapshot.claims()) {
                let totals = if want_tokens {
                    tokens::measurement_totals(&snapshot.tokens)
                } else {
                    crate::tokens::TokenTotals::default()
                };
                tasks.push((snapshot, totals, claim));
            }
        }

        // How many rows MATCHED, counted before the window is applied (D70).
        // `count` has always been the number of rows returned, which is the
        // same number under no limit and a different one under any limit — so
        // a caller that did the right thing and bounded its request got a list
        // that looked complete, could not tell how much had been dropped, and
        // had no way to ask for the rest.
        let total = tasks.len();

        // Sort (default: hottest urgency first). Validated, so an unknown key
        // fails here rather than quietly producing some other order.
        sort_window(&mut tasks, offset, limit, |a, b| {
            compare_by(&a.0.task, &b.0.task, a.1.total(), b.1.total(), sort_keys)
        });
        if tags_later && want_tags {
            let mut page_tags = self.tags_of(tasks.iter().map(|t| t.0.task.id.as_str()))?;
            for (snapshot, _, _) in &mut tasks {
                snapshot.tags = page_tags.remove(&snapshot.task.id).unwrap_or_default();
            }
        }
        Ok((tasks, total, short_ids))
    }

    /// The snapshots `task.list` evaluates its filter on (#13), and whether
    /// the tags were left for the page (`true`: the filter names no tag).
    fn list_candidates(
        &self,
        filter: &Filter,
        want_deps: bool,
        want_tokens: bool,
        now: Timestamp,
    ) -> Result<(Vec<TaskSnapshot>, bool), ApiError> {
        // A filter naming no tag never reads one, so the tag join runs over
        // the returned page instead of over every candidate.
        let tags_later = !filter.mentions_tags();
        let parts = SnapshotParts::for_list(want_deps, want_tokens);
        let parts = if tags_later {
            parts.without_tags()
        } else {
            parts
        };
        // The rows the filter cannot match stay unread; the filter still
        // decides every row that is read. Projecting `depends_on` reads them
        // all, because an edge may name a task the filter drops and the reader
        // still has to be able to name it (`short_ids` in `task_list`).
        let skip = if want_deps {
            Vec::new()
        } else {
            unmatchable_stored_statuses(filter)
        };
        let all = self.load_task_snapshots_skipping(parts, now, &skip)?;
        Ok((all, tags_later))
    }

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
        validate_filter_projects(self.conn(), &filter)?;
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
        // filter.rs).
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
            let deps: Option<Vec<i64>> = want_deps.then(|| {
                let mut v: Vec<i64> = snapshot
                    .depends_on
                    .iter()
                    .filter_map(|id| short_ids.get(id).copied())
                    .collect();
                v.sort_unstable();
                v
            });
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

    // ---- blocked / dependency helpers ---------------------------------------

    /// The one place the "still blocked" rule is spelled (D145): the
    /// FROM/JOIN/WHERE that every blocked reader appends its own SELECT — and
    /// its own `d.task_id = ?1` and ORDER BY, where it wants one task — to.
    /// Three hand-written copies of this clause is what let one of them drift,
    /// so there is now one; a rule that exists in a single place cannot
    /// disagree with itself.
    ///
    /// BOTH sides gate on `status NOT IN (terminal)`. The blocker's side is
    /// D11 (resolved means `done` **or** `cancelled`). The dependent's own
    /// side is D145: a closed task has no unmet blockers regardless of what it
    /// once depended on, so a blocker still being open no longer counts for
    /// it. Missing the `self` gate is the defect itself — a task completed
    /// while its blocker was open kept reporting `blocked: true` forever, and
    /// a fresh `dependency.add` could set the flag on a closed task after the
    /// fact. `self` is the dependent; `t` is the blocker, joined the way it
    /// already was.
    ///
    /// Enum-derived, never caller text — see `Status::sql_in_list`.
    pub(super) fn unmet_blocker_source() -> String {
        let terminal = Status::sql_in_list(Status::is_terminal);
        format!(
            "FROM dependencies d \
             JOIN tasks t ON t.id = d.depends_on_id \
             JOIN tasks self ON self.id = d.task_id \
             WHERE t.status NOT IN ({terminal}) AND self.status NOT IN ({terminal})"
        )
    }

    /// Whether `task_id` is still blocked — the same predicate
    /// [`Self::unmet_blockers`] lists ([`Self::unmet_blocker_source`]),
    /// answered as a bool for the callers that only need the flag:
    /// `dependency.add` and `dependency.remove`, which ask inside their write
    /// transaction. `EXISTS` stops at the first matching edge instead of
    /// building a JSON object per blocker to answer a yes/no.
    ///
    /// `task.get` does NOT call this: it takes the flag from the single
    /// `unmet_blockers` call it already makes, so its two fields cannot
    /// disagree and the read costs one statement rather than two (D145).
    pub(super) fn is_blocked(&self, task_id: &str) -> Result<bool, ApiError> {
        let sql = format!(
            "SELECT EXISTS(SELECT 1 {} AND d.task_id = ?1)",
            Self::unmet_blocker_source()
        );
        Ok(self
            .conn
            .query_row(&sql, params![task_id], |r| r.get::<_, bool>(0))?)
    }

    /// The dependencies still keeping `task_id` blocked — short_id and title,
    /// sorted — or an empty vec when there are none. THE answer to "what still
    /// blocks this task": [`Self::is_blocked`] is the bool form of the same
    /// predicate, and `task.get` reads `blocked` and `unmet_blockers` off this
    /// one call so the two can never disagree (finding #8, audit-2026-09;
    /// D145).
    pub(super) fn unmet_blockers(&self, task_id: &str) -> Result<Vec<Value>, ApiError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT t.short_id, t.title {} AND d.task_id = ?1 ORDER BY t.short_id",
            Self::unmet_blocker_source()
        ))?;
        let rows = stmt.query_map(params![task_id], |r| {
            Ok(json!({ "short_id": r.get::<_, i64>(0)?, "title": r.get::<_, String>(1)? }))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// The same unmet blockers [`Self::unmet_blockers`] lists, with each one's
    /// STATUS beside it — what D150's refusal message needs and the JSON row
    /// shape deliberately does not carry.
    ///
    /// A third caller of [`Self::unmet_blocker_source`] rather than a second
    /// hand-written join, for that helper's own reason: three copies of this
    /// clause is what let one of them drift.
    ///
    /// The status is the EFFECTIVE one, not the `status` column. That column is
    /// a cache for backlog rows — a task whose `wait`/`scheduled` has passed
    /// still reads `backlog` in SQL until some verb rewrites the row, and
    /// [`effective_status`] is where every other read resolves it (see
    /// `storage::map_task_row`). A refusal naming `#623 (backlog)` for a
    /// blocker that is ready to be picked up would be a message the store's own
    /// `task.get` contradicts. The predicate above is unaffected either way:
    /// backlog and pending are both open, so no terminal set can hold one and
    /// not the other.
    ///
    /// An unparseable status is printed as STORED (D28's rule, the one
    /// `status_text` applies): a row an older writer left behind is named as it
    /// is, never as the `pending` placeholder the loader substitutes.
    ///
    /// Not folded into `unmet_blockers`: that row shape is frozen on
    /// `task.get` (§4), and widening it there would put a third spelling of
    /// status onto a read surface that already answers `status` for the task
    /// itself.
    pub(super) fn open_blockers(&self, task_id: &str) -> Result<Vec<OpenBlocker>, ApiError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT t.short_id, t.title, t.status, t.wait, t.scheduled {} \
             AND d.task_id = ?1 ORDER BY t.short_id",
            Self::unmet_blocker_source()
        ))?;
        let now_ts = crate::clock::now();
        let rows = stmt.query_map(params![task_id], |r| {
            let stored: String = r.get(2)?;
            let wait: Option<String> = r.get(3)?;
            let scheduled: Option<String> = r.get(4)?;
            let status = match Status::parse(&stored) {
                Some(s) => effective_status(s, wait.as_deref(), scheduled.as_deref(), now_ts)
                    .as_str()
                    .to_string(),
                None => stored,
            };
            Ok(OpenBlocker {
                short_id: r.get(0)?,
                title: r.get(1)?,
                status,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    fn dep_column<T: rusqlite::types::FromSql>(
        &self,
        task_id: &str,
        dir: DepDirection,
        col: &str,
    ) -> Result<Vec<T>, ApiError> {
        let (join_col, where_col) = match dir {
            DepDirection::DependsOn => ("depends_on_id", "task_id"),
            DepDirection::Blocks => ("task_id", "depends_on_id"),
        };
        let mut stmt = self.conn.prepare(&format!(
            "SELECT t.{col} FROM dependencies d \
             JOIN tasks t ON t.id = d.{join_col} \
             WHERE d.{where_col} = ?1 ORDER BY t.{col}"
        ))?;
        let rows = stmt.query_map(params![task_id], |r| r.get::<_, T>(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// short_ids of a task's dependencies, sorted (for get/dependency output).
    pub(super) fn depends_on_short_ids(&self, task_id: &str) -> Result<Vec<i64>, ApiError> {
        self.dep_column(task_id, DepDirection::DependsOn, "short_id")
    }

    /// short_ids of the tasks THIS task blocks — the reverse of
    /// `depends_on_short_ids`. Mirrors it exactly (same join, columns
    /// swapped, no status filter): `depends_on` names every edge regardless
    /// of the blocker's status, and the caller who can already see "what
    /// blocks me" is entitled to the same answer for "what do I block",
    /// without the entry disappearing the moment either side closes.
    ///
    /// Exists because nothing on any surface answered "if I finish this,
    /// what starts moving?" before the task actually finished — the only
    /// place the fact appeared was `task.done`'s `unblocked`, after the fact
    /// (tasqx audit #159).
    pub(super) fn blocks_short_ids(&self, task_id: &str) -> Result<Vec<i64>, ApiError> {
        self.dep_column(task_id, DepDirection::Blocks, "short_id")
    }

    /// UUIDs of a task's dependencies, sorted (for the canonical export shape).
    ///
    /// Joins `tasks` for the same reason `is_blocked` and `depends_on_short_ids`
    /// do: an edge to a row that isn't there is not a dependency anyone can see
    /// or remove, so the export must not see it either. Without the join this
    /// reader disagreed with every other one and re-emitted edges the user could
    /// not observe. The FOREIGN KEY (§2 schema) makes that state unreachable
    /// now; the join keeps the two readers honest regardless.
    #[cfg(test)]
    pub(super) fn depends_on_ids(&self, task_id: &str) -> Result<Vec<String>, ApiError> {
        self.dep_column(task_id, DepDirection::DependsOn, "id")
    }

    /// Annotations of a task as `[{id, body, created}]`, oldest first.
    /// One page of a task's annotations, newest end first, plus how many there
    /// are in total.
    ///
    /// `limit` is `None` for "all of them" — the JSON API answered `task.get`
    /// whole from v1 onwards and may not start dropping rows on its own. The
    /// window is taken from the RECENT end and the page is then reversed back
    /// into chronological order, because the page is read as a history while
    /// the interesting end of a long one is the near end.
    ///
    /// **The ordering is `id` and only `id` (D142).** `created` is TEXT written
    /// by [`crate::datetime::now`], whose fractional second is variable-length, and
    /// under BINARY collation an older stamp can sort above a newer one — the
    /// defect [`crate::storage::event_id_floor`] documents at length for
    /// `events.ts`. Sorting on it paged a newer annotation out and an older one
    /// into its place. `id` is UUIDv7, minted in creation order, unique, and
    /// already the PRIMARY KEY, so one column settles both the order and the
    /// tie that `created` could never settle on its own.
    ///
    /// `max_body` is D148's per-row cap in BYTES: a body over it is replaced by
    /// its longest prefix that fits and still ends on a `char` boundary, and the
    /// row gains `body_bytes` (the ORIGINAL length) and `body_truncated: true`.
    /// `None` is no cap and no new keys, so the answer a caller who passed
    /// nothing has read since v1 is byte-identical.
    fn annotations_page(
        &self,
        task_id: &str,
        limit: Option<u64>,
        offset: u64,
        max_body: Option<u64>,
    ) -> Result<(Vec<Value>, u64), ApiError> {
        let total: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM annotations WHERE task_id = ?1 AND removed IS NULL",
            params![task_id],
            |r| r.get(0),
        )?;
        let total = total.max(0) as u64;
        // SQLite reads a negative LIMIT as "no limit", which is how "all of
        // them" and "the newest N" stay one query rather than two that could
        // disagree about the ordering.
        let sql_limit = match limit {
            Some(n) => i64::try_from(n).unwrap_or(i64::MAX),
            None => -1,
        };
        let sql_offset = i64::try_from(offset).unwrap_or(i64::MAX);
        let mut stmt = self.conn.prepare(ANNOTATIONS_PAGE_SQL)?;
        let rows = stmt.query_map(params![task_id, sql_limit, sql_offset], |r| {
            annotation_row(r, max_body)
        })?;
        let mut v = Vec::new();
        for r in rows {
            v.push(r?);
        }
        v.reverse();
        Ok((v, total))
    }

    /// One live annotation of this task in `annotations_page`'s row shape:
    /// the one named `id`, or the first under `order`.
    fn one_annotation(
        &self,
        task_id: &str,
        id: Option<&String>,
        order: &str,
        max_body: Option<u64>,
    ) -> Result<Option<Value>, ApiError> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT id, body, created FROM annotations WHERE task_id = ?1 \
                     AND removed IS NULL AND (?2 IS NULL OR id = ?2) {order} LIMIT 1"
                ),
                params![task_id, id],
                |r| annotation_row(r, max_body),
            )
            .optional()?)
    }

    /// The tombstones `annotation.remove` left on this task: `{id, removed}`
    /// per scrubbed row, oldest first, and never the text — D113's whole point
    /// is that the text is gone from storage, not merely hidden.
    ///
    /// Its own array rather than rows inside `annotations` (D148).
    /// `annotations`, `annotations_total` and `annotations_next_offset` are the
    /// page arithmetic every client already reads, and a tombstone folded into
    /// them would change what "the third annotation" means on every task that
    /// ever had one removed. Beside them it is additive: a client that never
    /// looks is unaffected.
    fn removed_annotations(&self, task_id: &str) -> Result<Vec<Value>, ApiError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, removed FROM annotations WHERE task_id = ?1 AND removed IS NOT NULL \
             ORDER BY id",
        )?;
        let rows = stmt.query_map(params![task_id], |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "removed": r.get::<_, String>(1)?,
            }))
        })?;
        let mut v = Vec::new();
        for r in rows {
            v.push(r?);
        }
        Ok(v)
    }

    // ---- task.get ------------------------------------------------------------

    /// `task.get` — one task in full. Params: `ref` (short_id or UUID),
    /// `annotations_limit?`, `annotations_offset?`. Adds the five fields the row
    /// itself does not carry — `depends_on`, `blocks`, `annotations`, `tokens`,
    /// `blocked` — and recomputes `urgency` for the same reason `task.list`
    /// does.
    ///
    /// # The history is pageable, and an elided one says so
    ///
    /// A task's annotations are unbounded and the tasks worth reading are the
    /// ones that have most of them, so the richest history was the one a caller
    /// with a payload limit could not fetch — and there was no smaller answer to
    /// ask for. `annotations_limit` takes the newest N; `annotations_offset`
    /// walks back from there.
    ///
    /// Both defaults keep the frozen v1 answer intact: absent `annotations_limit`
    /// is every annotation, exactly what clients have read since the API was
    /// declared stable. The bound belongs to the transport that has a payload
    /// limit, and the MCP server supplies it there.
    ///
    /// `annotations_total` is present on every response, elided or not, because
    /// a count only a truncated caller sees is a count nobody compares against.
    /// `annotations_next_offset` is the offset that fetches the page behind this
    /// one, and `null` once there is none — a next page that keeps being
    /// advertised at the end of the history is a loop, not a hint.
    pub fn task_get(&self, p: &Value) -> Result<Value, ApiError> {
        // One point in time for the whole detail. This response is assembled
        // from six separate reads — the task row, its tags, its dependencies,
        // its annotations, the count of those annotations, and its
        // measurements — and without a snapshot a write landing between any two
        // of them ships an answer that never existed. The pagination made that
        // visible rather than theoretical: `annotations_total` and the page
        // itself are two statements, so a concurrent `annotation.add` produced a
        // total the rows disagreed with and an `annotations_next_offset`
        // computed from both.
        //
        // DEFERRED, exactly as `store_export` does it and for the same reason
        // (§2: concurrent readers never block) — the snapshot pins at the first
        // read and holds without taking the write lock. Bound to a NAME: `let _`
        // drops the guard on the spot and turns the whole thing into a no-op.
        let _snapshot = self.conn.unchecked_transaction()?;
        self.task_detail_within_snapshot(p)
    }

    /// [`Engine::task_get`]'s body, with the caller owning the snapshot.
    ///
    /// Split out for `task.brief` (D136), which assembles this answer plus two
    /// more sets of reads and so has to hold ONE snapshot across all of them —
    /// `unchecked_transaction` is not reentrant, and the alternative was a
    /// second copy of this shape, which is precisely the drift the one-API rule
    /// exists to stop.
    fn task_detail_within_snapshot(&self, p: &Value) -> Result<Value, ApiError> {
        let task = self.resolve_ref(p)?;
        let tags = task_tags(&self.conn, &task.id)?;
        // One instant for the whole detail: the live tracked total and the
        // claim's liveness are decided against the same clock (D236).
        let now_ts = crate::clock::now();
        let mut obj = task_to_json(&task, &tags, now_ts);
        // Recompute urgency for a live read (list does the same).
        obj["urgency"] = json!(urgency::score(
            task.priority,
            task.due.as_deref(),
            &task.created
        ));
        obj["depends_on"] = json!(self.depends_on_short_ids(&task.id)?);
        // The reverse edge (D-159): additive per D56/D85, so a v1 client
        // reading this shape unchanged never notices it arrived.
        obj["blocks"] = json!(self.blocks_short_ids(&task.id)?);
        // D170: the predecessor a recurrence spawned this task from, by
        // short_id like `depends_on`. Null on a task nothing spawned — and on a
        // spawn whose predecessor is not in this store (a filtered import).
        let (spawned_from, claim) = self.spawn_and_claim(&task.id)?;
        obj["spawned_from"] = json!(spawned_from);
        // D236: the live claim, null on none and on an expired one — liveness
        // is decided here, on read, not by a sweep.
        let claim = claim.filter(|(_, until)| lease_is_live(until, now_ts));
        obj["claimed_by"] = json!(claim.as_ref().map(|(by, _)| by));
        obj["claim_expires"] = json!(claim.as_ref().map(|(_, until)| until));

        let limit = opt_u64(p, "annotations_limit")?;
        let offset = opt_u64(p, "annotations_offset")?.unwrap_or(0);
        // D148. `None` is no cap: a caller that named none reads the bodies
        // whole, the same way one that names no `annotations_limit` reads the
        // whole history.
        let max_body = opt_u64(p, "max_body_bytes")?;
        let (annotations, total) = self.annotations_page(&task.id, limit, offset, max_body)?;
        let returned = annotations.len() as u64;
        obj["annotations"] = json!(annotations);
        obj["annotations_total"] = json!(total);
        // Echoed, not merely accepted. A page carries no evidence of where it
        // sits: the rendered view assumed every page started at the newest
        // annotation, so on the second page of ten it announced "newest first"
        // and called all six missing rows older, while four of them were newer
        // than anything on the page. A reader — human or model — cannot
        // reconstruct the offset from the rows, and neither could the renderer.
        obj["annotations_offset"] = json!(offset);
        // An empty page never advertises a successor: past the end of the
        // history `offset` would otherwise be handed straight back and the
        // caller would page in place forever.
        obj["annotations_next_offset"] = if returned > 0 && offset + returned < total {
            json!(offset + returned)
        } else {
            Value::Null
        };
        // D148/D113: what was removed, beside the page rather than in it. A
        // scrubbed note leaves only a hole in the count otherwise, so a reader
        // comparing two reads of the same task watches an annotation vanish
        // with nothing saying it went on purpose. Always present, empty array
        // included — the rule every other always-present key here follows.
        obj["annotations_removed"] = json!(self.removed_annotations(&task.id)?);
        // D165: the two notes the card quotes, read apart from the page so a
        // caller's `annotations_limit` cannot drop them. `first_annotation` is
        // the oldest live note (the Description); `delivered_annotation` is
        // what the completion pinned, or on a closed task with no pin (one
        // completed before the pin existed, or cancelled) the newest live
        // note. A pin whose note was since removed answers null: the delivery
        // note was retracted, and promoting another note would misreport it.
        obj["delivered_annotation_id"] = json!(task.delivered_annotation_id);
        obj["first_annotation"] =
            json!(self.one_annotation(&task.id, None, "ORDER BY id ASC", max_body)?);
        obj["delivered_annotation"] = match (&task.delivered_annotation_id, task.status) {
            (Some(pin), _) => json!(self.one_annotation(&task.id, Some(pin), "", max_body)?),
            (None, Status::Done | Status::Cancelled) => {
                json!(self.one_annotation(&task.id, None, "ORDER BY id DESC", max_body)?)
            }
            (None, _) => Value::Null,
        };
        // D138: the criteria, in the order they were written. Always present,
        // empty array included — a caller that has to tell "no criteria" from
        // "this shape does not carry them" cannot, and the difference matters
        // to anything deciding whether a completion was proven.
        obj["checks"] = json!(self.checks_of(&task.id)?);
        // D239: the branch, PR and merge commit `git.event` recorded. Always
        // present, like `checks`.
        obj["git_refs"] = json!(super::git::refs_of(&self.conn, &task.id)?);
        obj["tokens"] = json!(self.tokens_of(&task.id)?);
        // D139: the gauge, beside the four buckets rather than instead of
        // them. `fresh_tokens` is always reported — it is a fact about the
        // task whether or not anybody set a threshold to read it against —
        // and `over` is null without one, because there is no verdict to give.
        let fresh = self.fresh_tokens(&task.id)?;
        obj["fresh_tokens"] = json!(fresh);
        obj["over"] = match task.budget_tokens {
            Some(budget) => json!(fresh > budget),
            None => Value::Null,
        };
        // Finding #8 (audit-2026-09): `blocked` said THAT the task cannot be
        // worked, never WHY — `why` computed the urgency arithmetic and never
        // mentioned the one fact that decides whether the number is
        // actionable. `depends_on` already carries every dependency; this
        // narrows to the ones still open, with the title `why` needs to name.
        //
        // One query feeding both fields (D145): `blocked` is exactly "this
        // list is non-empty", so asking a second time would be a second
        // statement and a second chance for the two to answer differently.
        let unmet = self.unmet_blockers(&task.id)?;
        obj["blocked"] = json!(!unmet.is_empty());
        obj["unmet_blockers"] = json!(unmet);

        // #150 / D1: `tasqx why` renders the urgency breakdown, but `--json`
        // was a bare `task.get` result and `task.get` never carried the terms
        // that sum to `urgency` — only the total. `explain` is additive and
        // opt-in (D56: the key is absent unless asked for, so the default
        // `task.get` shape every existing caller reads is unchanged) rather
        // than a standing `task.why` method, since this IS `task.get` plus
        // the D1 formula, not a second read path to the same row.
        if opt_bool(p, "explain")?.unwrap_or(false) {
            let parts = urgency::breakdown(task.priority, task.due.as_deref(), &task.created);
            let total: f64 = parts.iter().map(|(_, v)| v).sum();
            let total = (total * 10.0).round() / 10.0;
            let mut breakdown = Map::new();
            for (name, value) in &parts {
                breakdown.insert((*name).to_string(), json!(value));
            }
            breakdown.insert("total".to_string(), json!(total));
            obj["urgency_breakdown"] = Value::Object(breakdown);
        }
        Ok(obj)
    }

    /// A task's acceptance criteria, in `position` order (D138).
    pub(super) fn checks_of(&self, task_id: &str) -> Result<Vec<Value>, ApiError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, body, state, evidence, position, created, modified \
             FROM checks WHERE task_id = ?1 ORDER BY position",
        )?;
        let rows = stmt.query_map(params![task_id], |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "body": r.get::<_, String>(1)?,
                "state": r.get::<_, String>(2)?,
                "evidence": r.get::<_, Option<String>>(3)?,
                "position": r.get::<_, i64>(4)?,
                "created": r.get::<_, String>(5)?,
                "modified": r.get::<_, String>(6)?,
            }))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// A task's spend as D139's gauge counts it: `input + output +
    /// cache_creation`, with cache reads excluded — plus any D167 unsplit
    /// `total_tokens` in full, since nothing can say how much of one number
    /// was cache reads and counting none of it would let an unsplit report
    /// hide an overrun.
    ///
    /// Not a blend in the sense D48/D50 forbid. Those rulings govern a COST
    /// report, where one number destroys the split a reader needs because a
    /// cache read costs a fraction of a fresh token. This is a SIZE gauge, and
    /// the same fact decides the definition: a budget dominated by cache reads
    /// measures how often the agent re-read its own context, not how much work
    /// the task was. D103 is the precedent for the boundary — an internal sum
    /// may exist to compare, and what gets reported as cost stays split.
    ///
    /// Saturating, for `report_summary`'s reason: one measurement is bounded,
    /// a sum over arbitrarily many rows is not, and a clamped total is
    /// wrong-but-visible where a wrapped one is negative nonsense.
    ///
    /// D188: reads through `tokens::rollup_measurements` rather than
    /// a raw SQL `SUM`, so a task carrying both a self-report and the
    /// transcript that superseded it is not measured twice.
    fn fresh_tokens(&self, task_id: &str) -> Result<i64, ApiError> {
        let measurements = self.tokens_of(task_id)?;
        let sum = tokens::rollup_measurements(&measurements)
            .into_iter()
            .fold(0i64, |sum, m| {
                let bucket = |name: &str| m.get(name).and_then(Value::as_i64).unwrap_or(0);
                sum.saturating_add(bucket("input_tokens"))
                    .saturating_add(bucket("output_tokens"))
                    .saturating_add(bucket("cache_creation_tokens"))
                    .saturating_add(bucket("total_tokens"))
            });
        Ok(sum)
    }

    // ---- task.next -----------------------------------------------------------

    /// `task.next` — D213. `tasqx next` as a method: the single most urgent
    /// unblocked task, plus (`resume: true`) where work was left off.
    /// Params: `project?`, `filter?`, `resume?`.
    ///
    /// The pick is `task.list` itself — `@working`, the caller's scope ANDed
    /// on (the CLI's rule, so the two cannot disagree), `-urgency`, one row —
    /// not a second ranking. `summary` is the first paragraph of the task's
    /// OLDEST note, the paragraph the card's Description row shows.
    ///
    /// `resume` adds `active` (every active task in scope with the actor that
    /// holds its clock, D140) and `recent` (the five open tasks whose newest
    /// note is the freshest, each with the first 200
    /// characters of that note and when it was written), so one call answers
    /// "what now" and "where was I".
    pub fn task_next(&self, p: &Value) -> Result<Value, ApiError> {
        let mut scope: Vec<String> = Vec::new();
        if let Some(project) = opt_str_nonempty(p, "project")? {
            scope.push(format!("project:{project}"));
        }
        if let Some(f) = opt_str(p, "filter")?.filter(|f| !f.trim().is_empty()) {
            scope.push(format!("({f})"));
        }
        let scope = scope.join(" and ");
        let working = if scope.is_empty() {
            "@working".to_string()
        } else {
            format!("@working and ({scope})")
        };
        let listed = self.task_list(&json!({
            "filter": working, "sort": ["-urgency"], "limit": 1,
            // D236: `next` chooses work for its caller, so another holder's
            // claim is always left out; no actor is the shell, `user`.
            "actor": claim_holder(p)?,
        }))?;
        let task = listed["tasks"].get(0).cloned().unwrap_or(Value::Null);
        let summary = match task["short_id"].as_i64() {
            Some(sid) => self.opening_paragraph(sid)?,
            None => None,
        };
        let mut out = json!({
            "task": task,
            "summary": summary,
            "store_empty": listed["store_empty"],
            "total": listed["total"],
        });
        if opt_bool(p, "resume")?.unwrap_or(false) {
            let (active, recent) = self.resume_rows(&scope)?;
            out["active"] = json!(active);
            out["recent"] = json!(recent);
        }
        Ok(out)
    }

    /// The first paragraph of a task's oldest note, whitespace collapsed and
    /// cut at [`NEXT_SUMMARY_CHARS`]; `None` when it has no notes.
    fn opening_paragraph(&self, short_id: i64) -> Result<Option<String>, ApiError> {
        let body: Option<String> = self
            .conn
            .query_row(OPENING_PARAGRAPH_SQL, params![short_id], |r| r.get(0))
            .optional()?;
        Ok(body.as_deref().map(opening_summary))
    }

    /// `task.next`'s resume half: active tasks, then the open ones with the
    /// freshest newest note, both limited to the caller's scope.
    fn resume_rows(&self, scope: &str) -> Result<(Vec<Value>, Vec<Value>), ApiError> {
        // ponytail: scope is resolved through task.list, so it sees at most
        // MAX_TASK_LIST_LIMIT tasks; a SQL-side filter if a store outgrows it.
        let in_scope: Option<std::collections::HashSet<i64>> = if scope.is_empty() {
            None
        } else {
            let listed = self.task_list(&json!({
                "filter": scope, "fields": ["short_id"], "limit": MAX_TASK_LIST_LIMIT,
            }))?;
            Some(
                listed["tasks"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|t| t["short_id"].as_i64())
                    .collect(),
            )
        };
        let mut stmt = self.conn.prepare(&resume_rows_sql())?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<String>>(6)?,
            ))
        })?;
        let (mut active, mut recent) = (Vec::new(), Vec::new());
        for row in rows {
            let (id, short_id, title, status, since, body, created) = row?;
            if in_scope.as_ref().is_some_and(|s| !s.contains(&short_id)) {
                continue;
            }
            let note = match (body, created) {
                (Some(b), Some(c)) => json!({
                    "body": cut_chars(&one_line(&b), RESUME_NOTE_CHARS),
                    "created": c,
                }),
                _ => Value::Null,
            };
            let mut item =
                json!({ "short_id": short_id, "title": title, "status": status, "note": note });
            if status == "active" {
                item["active_since"] = json!(since);
                item["held_by"] = json!(clock_named(&self.conn, &id)?);
                active.push(item);
            } else if !item["note"].is_null() && recent.len() < RESUME_RECENT {
                recent.push(item);
            }
        }
        Ok((active, recent))
    }

    /// Whose clock a running task is (D236): see [`clock_owner`].
    fn clock_holder_of(&self, task_id: &str) -> Result<String, ApiError> {
        clock_owner(&self.conn, task_id)
    }

    // ---- task.brief ----------------------------------------------------------

    /// `task.brief` — D136. Everything needed before starting one task, in one
    /// read. Params: `ref`, `memory_limit?` (default
    /// `BRIEF_MEMORY_LIMIT`, five — not
    /// `memory.search`'s ten, because this query is derived rather than asked
    /// (D154); an explicit value of any size is honoured), and
    /// `annotations_limit?`, `annotations_offset?`, `max_body_bytes?`, which
    /// page and cap the task half exactly as on `task.get` (D220).
    ///
    /// Three parts and no new data: the task exactly as [`Engine::task_get`]
    /// returns it, the dependency neighbourhood with each prerequisite's
    /// newest annotation, and memory hits under a query DERIVED FROM THE TASK
    /// rather than supplied by the caller.
    ///
    /// The derived query is the part that cannot be composed client-side. The
    /// other two reads can — that is the four-round-trip status quo D136
    /// removes — but a client composing the query is a client guessing, which
    /// is what `.claude/skills/tasqx-workflow/SKILL.md` step 1 asks an agent to
    /// do today ("search memory on the task's key terms") and what fails
    /// silently when the guess is wrong: an empty result is byte-identical to
    /// a store that holds nothing.
    pub fn task_brief(&self, p: &Value) -> Result<Value, ApiError> {
        // One snapshot over all three parts, for `task_get`'s own reason: this
        // answer is assembled from more separate reads than that one, and a
        // write landing between any two of them ships a brief that never
        // existed. DEFERRED and bound to a name, exactly as there.
        //
        // D196 (#838): the vector index is brought up to date BEFORE the
        // snapshot opens — inside it nothing could be stored, and the copy
        // would be recomputed for every brief. The memory half then answers
        // from the warm copy when its generation is the one the snapshot sees.
        self.reconcile_vectors();
        let snapshot = self.conn.unchecked_transaction()?;
        let task = self.resolve_ref(p)?;
        let tags = task_tags(&self.conn, &task.id)?;

        // The task half is `task.get`'s own result, not a reshaping of it: a
        // caller that can read one can read the other, and D49's renderer can
        // be pointed straight at it. So it takes `task.get`'s page and body
        // cap (D148, D220), each absent meaning what it means there — the
        // whole history, every body whole. The page is what gives the
        // transport's budget a lever on a long history; before it, the memory
        // page was the only one and an oversized brief went out whole.
        // Threaded by hand because this params object is built here rather
        // than being the caller's — a brief's `ref` may be a UUID and is
        // resolved to a short_id above.
        // Spelled out per key rather than looped: D33's drift guard reads the
        // literal `opt_u64(p, "...")` calls to know what this method accepts.
        let mut detail_params = json!({ "ref": task.short_id });
        if let Some(n) = opt_u64(p, "annotations_limit")? {
            detail_params["annotations_limit"] = json!(n);
        }
        if let Some(n) = opt_u64(p, "annotations_offset")? {
            detail_params["annotations_offset"] = json!(n);
        }
        if let Some(cap) = opt_u64(p, "max_body_bytes")? {
            detail_params["max_body_bytes"] = json!(cap);
        }
        let detail = self.task_detail_within_snapshot(&detail_params)?;

        let neighbourhood = json!({
            "depends_on": self.prerequisites_with_outcome(&task.id)?,
            "blocks": self.dependents_brief(&task.id)?,
        });

        let memory = self.derived_memory(&task, &tags, opt_u64(p, "memory_limit")?)?;

        let mut out = json!({
            "task": detail,
            "neighbourhood": neighbourhood,
            "memory": memory,
        });
        // D170: on a recurrence spawn, what the previous occurrence delivered.
        // Present only on a spawn, like `task.done`'s `spawned`.
        if let Some(last) = self.last_time(&task.id)? {
            out["last_time"] = last;
        }
        // D248: the D246 rulings section for this task, on request; the
        // project is read off `workdir`, the caller's directory, as the MCP
        // handshake reads it off its own.
        if opt_bool(p, "rulings")? == Some(true) {
            let params = json!({
                "workdir": opt_str_nonempty(p, "workdir")?,
                "ref": task.short_id,
            });
            let mut rulings = crate::dispatch::dispatch(self, "memory.rulings", &params)?;
            out["rulings_section"] = rulings["section"].take();
        }
        // D227: the read is over, so the record is written outside the
        // snapshot (a deferred read cannot upgrade without risking
        // SQLITE_BUSY_SNAPSHOT).
        drop(snapshot);
        self.record_brief(&task.id);
        Ok(out)
    }

    /// D227: note that `task_id` was read for, once. Best-effort: a brief is a
    /// read and must answer even when the store is busy or read-only, so the
    /// write never waits for the lock (task #18). A record it could not write
    /// is kept in `unrecorded_briefs` and written by the next one that gets
    /// through; until then the task counts as unbriefed. The event changes no
    /// task row (no `rev` bump), so it is allowed on the MCP read scope; undo
    /// steps over it.
    fn record_brief(&self, task_id: &str) {
        let mut queued = self.unrecorded_briefs.borrow_mut();
        queued.insert(task_id.to_string());
        let written = self.write_without_waiting(|conn| -> Result<(), ApiError> {
            let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
            for id in queued.iter() {
                // A queued task may have been purged since; it gets no event.
                let due: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM tasks WHERE id = ?1) \
                     AND NOT EXISTS(SELECT 1 FROM events \
                     WHERE entity = 'task' AND entity_id = ?1 AND op = 'briefed')",
                    params![id],
                    |r| r.get(0),
                )?;
                if due {
                    insert_event(&tx, Entity::Task, id, "briefed", &json!({}))?;
                }
            }
            Ok(tx.commit()?)
        });
        match written {
            Ok(Some(())) => queued.clear(),
            Ok(None) => {}
            // D269 maps a held lock to a retryable conflict: the case the
            // queue is for. Anything else stays queued too, but fails this
            // crate's tests, so a broken statement cannot hide behind
            // best-effort.
            Err(e) => {
                if cfg!(test) && !e.is_retryable() {
                    panic!("recording a brief hit an unexpected error: {e}");
                }
            }
        }
    }

    /// How many brief records are waiting for a write lock (task #18).
    #[cfg(test)]
    fn unrecorded_briefs(&self) -> usize {
        self.unrecorded_briefs.borrow().len()
    }

    /// The same memory half [`Self::task_brief`] computes, for a caller that
    /// only holds a `ref` (D186) — `tasqx_start_timer`'s MCP envelope, so a
    /// session that never calls `task.brief` still sees the rulings that
    /// apply. `pub(crate)`, not a JSON-API method of its own: the MCP
    /// transport is `mcp.rs`'s to reach and `task.start`'s frozen dispatch
    /// result (D56) is untouched by it, exactly as `derived_memory` is not
    /// itself exposed.
    pub(crate) fn task_start_memory(
        &self,
        p: &Value,
        limit: Option<u64>,
    ) -> Result<Value, ApiError> {
        let task = self.resolve_ref(p)?;
        let tags = task_tags(&self.conn, &task.id)?;
        let memory = self.derived_memory(&task, &tags, limit)?;
        // D227: a start that returned memory counts as a brief.
        self.record_brief(&task.id);
        Ok(memory)
    }

    /// D246: the task `r` names, by uuid, and the ids of the docs relevant to
    /// it, most relevant first: `derived_memory`'s own search (D136's derived
    /// expression fused with D196's meaning query), docs only. Ranks the
    /// standing rulings a task-aware session is handed; adds no ranking.
    pub(crate) fn task_relevant_doc_ids(
        &self,
        r: &Value,
    ) -> Result<(String, Vec<String>), ApiError> {
        let task = self.resolve_ref_value(r)?;
        let tags = task_tags(&self.conn, &task.id)?;
        let project = task.project.as_deref();
        let Some(expr) = derive_match_expr(&task.title, &tags, project) else {
            return Ok((task.id, Vec::new()));
        };
        // shortcut: a standing doc ranked below 256 other docs counts as
        // irrelevant; read the standing ids into the search if that bites.
        let mut p = json!({ "query": expr, "raw": true, "limit": 256, "scope": "docs" });
        if let Some(project) = project {
            p["project"] = json!(project);
            p["include_unscoped"] = json!(true);
        }
        let meaning = meaning_query(&task.title, &tags, project);
        let out = self.memory_search_excluding(&p, Some(&task.id), Some(&meaning))?;
        let ids = opt_array(&out, "hits")?
            .into_iter()
            .flatten()
            .filter_map(|h| h["id"].as_str().map(str::to_string))
            .collect();
        Ok((task.id, ids))
    }

    /// The short_id of the task a recurrence spawned `task_id` from (D170).
    /// The predecessor's short id (D170) and the stored claim (D236), live or
    /// not, in one read of the task's row.
    #[allow(clippy::type_complexity)]
    fn spawn_and_claim(
        &self,
        task_id: &str,
    ) -> Result<(Option<i64>, Option<(String, String)>), ApiError> {
        let row: Option<(Option<i64>, Option<String>, Option<String>)> = self
            .conn
            .query_row(
                "SELECT p.short_id, t.claimed_by, t.claim_expires FROM tasks t \
                 LEFT JOIN tasks p ON p.id = t.spawned_from WHERE t.id = ?1",
                params![task_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        Ok(match row {
            Some((spawn, by, until)) => (spawn, by.zip(until)),
            None => (None, None),
        })
    }

    /// `task.brief`'s "Last time" (D170): the predecessor, and the first
    /// paragraph of its delivery note — D165's `delivered_annotation` rule,
    /// in SQL: the pinned note (null if it was since removed), else on a
    /// closed task the newest live note, else nothing.
    fn last_time(&self, task_id: &str) -> Result<Option<Value>, ApiError> {
        let row = self
            .conn
            .query_row(
                "SELECT p.short_id, p.title, p.completed, \
                        CASE WHEN p.delivered_annotation_id IS NOT NULL THEN \
                            (SELECT a.body FROM annotations a \
                             WHERE a.id = p.delivered_annotation_id AND a.removed IS NULL) \
                        WHEN p.status IN ('done', 'cancelled') THEN \
                            (SELECT a.body FROM annotations a \
                             WHERE a.task_id = p.id AND a.removed IS NULL \
                             ORDER BY a.id DESC LIMIT 1) \
                        END \
                 FROM tasks t JOIN tasks p ON p.id = t.spawned_from WHERE t.id = ?1",
                params![task_id],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, Option<String>>(3)?,
                    ))
                },
            )
            .optional()?;
        Ok(row.map(|(short_id, title, completed, body)| {
            let delivered = body.map(|b| {
                b.lines()
                    .skip_while(|l| l.trim().is_empty())
                    .take_while(|l| !l.trim().is_empty())
                    .collect::<Vec<_>>()
                    .join("\n")
            });
            json!({
                "short_id": short_id,
                "title": title,
                "completed": completed,
                "delivered": delivered,
            })
        }))
    }

    /// Each task this one depends on, with its newest annotation.
    ///
    /// Of everything the neighbourhood could carry, the prerequisite's last
    /// note earns its bytes on evidence: the task that unblocked this one was
    /// finished by somebody who wrote down what they did (the skill's step 4,
    /// and the whole mechanism of `docs/guides/self-improving-agent.md`), and
    /// reading it cost a second `task.get` that the agent usually did not make.
    ///
    /// One statement, not one per dependency: a point query per row here is
    /// the N+1 `SnapshotParts` exists to forbid. The correlated subquery picks
    /// the newest note by `id`, the same key `annotations_page` orders by
    /// (D142), so "newest" means one thing in the store.
    fn prerequisites_with_outcome(&self, task_id: &str) -> Result<Vec<Value>, ApiError> {
        let now = crate::clock::now();
        // `TASK_COLS` and `map_task_row_at`, not a hand-picked `t.status`:
        // status is a read surface and goes through the one derivation every
        // other reader uses (D28, D29). Read raw, a task parked behind a future
        // `wait` reports `pending` here while `list` and `show` call the same
        // row `backlog`, and a row whose stored status is not one of the five
        // prints the placeholder rather than its own text.
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {}, \
                    (SELECT a.body FROM annotations a WHERE a.task_id = t.id \
                     ORDER BY a.id DESC LIMIT 1), \
                    (SELECT a.created FROM annotations a WHERE a.task_id = t.id \
                     ORDER BY a.id DESC LIMIT 1) \
             FROM dependencies d JOIN tasks t ON t.id = d.depends_on_id \
             WHERE d.task_id = ?1 ORDER BY t.short_id",
            TASK_COLS
                .split(", ")
                .map(|c| format!("t.{}", c.trim()))
                .collect::<Vec<_>>()
                .join(", ")
        ))?;
        let ncols = TASK_COLS.split(',').count();
        let rows = stmt.query_map(params![task_id], |r| {
            let task = map_task_row_at(r, now)?;
            let body: Option<String> = r.get(ncols)?;
            let created: Option<String> = r.get(ncols + 1)?;
            Ok(json!({
                "short_id": task.short_id,
                "title": task.title,
                "status": task.status_text(),
                // Null rather than omitted: a prerequisite nobody wrote on is
                // still a prerequisite, and a reader must be able to tell
                // "nothing was written" from "this row is shaped differently".
                "annotation": match (body, created) {
                    (Some(body), Some(created)) => json!({ "body": body, "created": created }),
                    _ => Value::Null,
                },
            }))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Each task this one blocks — title and status, and deliberately no
    /// annotation.
    ///
    /// An agent starting work needs what was decided upstream, not the context
    /// of what it is about to release; `task.done`'s `unblocked` already
    /// reports the forward direction at the moment that direction matters.
    fn dependents_brief(&self, task_id: &str) -> Result<Vec<Value>, ApiError> {
        let now = crate::clock::now();
        // Through the same derivation as the prerequisites above, and for the
        // same reason (D28, D29): status is a read surface.
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {} FROM dependencies d JOIN tasks t ON t.id = d.task_id \
             WHERE d.depends_on_id = ?1 ORDER BY t.short_id",
            TASK_COLS
                .split(", ")
                .map(|c| format!("t.{}", c.trim()))
                .collect::<Vec<_>>()
                .join(", ")
        ))?;
        let rows = stmt.query_map(params![task_id], |r| {
            let task = map_task_row_at(r, now)?;
            Ok(json!({
                "short_id": task.short_id,
                "title": task.title,
                "status": task.status_text(),
            }))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// The memory half: `memory.search` run under an expression derived from
    /// the task, scoped to the task's project, beside a meaning query made
    /// of the same words (D196).
    ///
    /// **Why this goes through `memory.search` in raw mode rather than beside
    /// it.** There is one FTS path and one ranking in this store, and D136 says
    /// so; `raw` is the existing, documented way for a caller to supply the
    /// MATCH expression itself, which is exactly what is happening. So the
    /// hits, their `rank`, the `snippet`, `total`/`has_more` and the `matched`
    /// echo all come back the way every other search answers, and a change to
    /// retrieval reaches the brief without anyone remembering to update it.
    ///
    /// **Why the expression is a disjunction.** A caller's query is a statement
    /// of what they want, so `phrase_escape`'s implicit AND is right for it. A
    /// DERIVED query is a bag of the task's own words, and ANDing five words of
    /// a title answers `count: 0` on a store holding exactly the document the
    /// agent needed — silently, because empty reads the same as a store with
    /// nothing in it. The two are different questions and take different
    /// operators.
    ///
    /// **Scope.** The task's project (D115) plus unscoped docs — the same
    /// `include_unscoped` shape `memory.search` already has (#134) — reported
    /// back so it is never inferred, and excluding this task's OWN annotations
    /// (#607): the card already prints them in full, so a hit that is just
    /// that same note echoed back wastes a slot and answers nothing a reader
    /// has not read. The exclusion runs through `memory_search_excluding`
    /// — the engine's own path into the same query, widened with an
    /// `exclude_task_id` no public param exposes — so it applies INSIDE the
    /// MATCH, ahead of `LIMIT` and `COUNT(*)` both, rather than as a filter
    /// over the page this method gets back (D69: a filter run afterward
    /// would undercount `total` and could hand back fewer than `limit` hits
    /// whenever the task's own notes filled the slots a sibling's ruling
    /// needed). There is no fallback to a WIDER search when the scoped one
    /// is empty: that would make the result depend on a branch the caller
    /// cannot see, and D69's rule is that a result says what it answered
    /// about. A caller who wants wider still has `memory.search`, unchanged.
    /// A task with no project runs no project filter at all — store-wide,
    /// mirroring `memory.search`'s own behaviour when no `project` is given
    /// (D168): there is no scope here to widen FROM, so "unscoped only" would
    /// be a second, narrower answer to a question the caller never asked.
    ///
    /// **Why half the page is held for docs (D147).** bm25 alone decided this
    /// wrong, and decided it silently. The derived expression is the task's own
    /// title words, tags and project leaf; every sibling task in one project
    /// shares exactly that vocabulary, and their annotations are many and long,
    /// so a ruling written ONCE, in its own words, loses every slot to them.
    /// Briefing two tasks in this repo returned ten hits out of a hundred and
    /// twenty-nine, every one a sibling's test-audit note, and none of the
    /// three rulings that actually applied. A ruling that cannot be retrieved
    /// makes the store write-only, so `ceil(limit/2)` slots are RESERVED for
    /// `kind: doc` — reserved, not capped: annotations take the doc slots no
    /// doc claims, and docs take the rest when there are more docs than that.
    /// Docs are listed first, and `reserved_docs`/`docs_total`/
    /// `annotations_total` say what was done (D69) rather than leaving a reader
    /// to infer it from the mix.
    ///
    /// The two searches are one expression run under two `scope`s, not a second
    /// ranking: D136's one-FTS-path rule holds, because each kind is still
    /// ordered by the same `memory.search` under the same `matched`. The
    /// alternative — a kind-aware boost inside one query — is an opaque
    /// reweighting that the `matched` echo cannot explain, and it would change
    /// `memory.search` for every caller to fix a problem only the derived query
    /// has.
    ///
    /// The composition is monotone in `limit`: a smaller limit never yields
    /// more hits of either kind. D66's byte-budget bisection over
    /// `memory_limit` (`fit_brief_to_budget`) depends on that.
    fn derived_memory(
        &self,
        task: &Task,
        tags: &[String],
        limit: Option<u64>,
    ) -> Result<Value, ApiError> {
        let project = task.project.clone();
        let Some(expr) = derive_match_expr(&task.title, tags, project.as_deref()) else {
            // Nothing searchable: a title of function words, no tags, no
            // project. An empty MATCH expression is an FTS5 syntax error, so
            // this is recognised here rather than reported as one — and
            // `matched` is null, which says no expression ran. That is a
            // different answer from "an expression ran and matched nothing",
            // and the two must not print the same.
            //
            // The D147 counters are present and zero here, not omitted: a field
            // that exists on one branch and not on another is a field every
            // reader has to test for, on the branch reached least often.
            return Ok(json!({
                "count": 0,
                "total": 0,
                "has_more": false,
                "hits": [],
                "matched": Value::Null,
                "project": project,
                "reserved_docs": 0,
                "docs_total": 0,
                "annotations_total": 0,
                "semantic": Value::Null,
            }));
        };
        let limit = usize::try_from(limit.unwrap_or(crate::engine::BRIEF_MEMORY_LIMIT))
            .unwrap_or(usize::MAX);
        let mut params = json!({ "query": expr.clone(), "raw": true, "limit": limit });
        if let Some(p) = &project {
            params["project"] = json!(p);
            // A doc with no project is knowledge belonging to no ONE project —
            // which is what `memory import` produces — so a brief that hid it
            // would hide the ADRs its reader fed the store. This is not the
            // fallback D136 refuses: that one is a second search whose
            // existence depends on the first being empty and which the caller
            // cannot see. This is ONE scope, applied always, meaning "this
            // project's knowledge, and the knowledge belonging to no project".
            params["include_unscoped"] = json!(true);
        }
        // Each kind asked for a WHOLE page of its own, so either can fill the
        // other's unused slots without a second query to widen it.
        //
        // #607: the annotation arm additionally excludes THIS task's own
        // notes — the card `task.get`'s own half already prints them in
        // full, so a hit that is just that same note echoed back costs a
        // slot a sibling's ruling could have used and adds nothing a reader
        // has not already read. `memory_search_excluding` runs the exclusion
        // INSIDE the query, ahead of `LIMIT` and the `COUNT(*)` both, rather
        // than as a filter over the page this closure gets back — filtering
        // the page afterward undercounted `total` and could hand back fewer
        // than `limit` hits whenever the task's own notes were dense enough
        // to fill the slots a sibling's ruling needed, exactly the D69
        // problem D147 itself exists to prevent. It is a no-op for
        // `scope: "docs"`, where no annotation arm runs at all.
        //
        // D196: beside the lexical expression, a meaning query from the same
        // title, tags and project, through the engine's own path — the task's
        // own notes are kept off the semantic list inside that same call, so
        // both lists are cut and counted without them.
        let meaning = meaning_query(&task.title, tags, project.as_deref());
        let scoped = |scope: &str| -> Result<(Vec<Value>, i64, Value), ApiError> {
            let mut p = params.clone();
            p["scope"] = json!(scope);
            let out = self.memory_search_excluding(&p, Some(&task.id), Some(&meaning))?;
            // Through util's typed layer, like every other JSON read in the
            // engine: a raw accessor here would read a `hits` that came back
            // the wrong shape as an empty page, which is the silent-drop this
            // whole method is about.
            let hits = opt_array(&out, "hits")?.cloned().unwrap_or_default();
            let total = opt_i64(&out, "total")?.unwrap_or(0);
            Ok((hits, total, out["semantic"].clone()))
        };
        let (docs, docs_total, docs_semantic) = scoped("docs")?;
        let (annotations, annotations_total, annotations_semantic) = scoped("annotations")?;
        // D196 (#838 review): what the meaning side ran, with what — or null
        // when neither search compared anything. The query is the brief's own
        // text, which no caller typed and so none could otherwise see.
        let semantic = match [docs_semantic, annotations_semantic]
            .into_iter()
            .find(Value::is_object)
        {
            Some(mut s) => {
                s["query"] = json!(meaning);
                s
            }
            None => Value::Null,
        };

        // Saturating throughout: `limit` is caller input and may be zero or
        // enormous, and a page that underflowed to `usize::MAX` would hand back
        // the whole store.
        let reserved = limit.div_ceil(2);
        let docs_take = docs
            .len()
            .min(reserved.max(limit.saturating_sub(annotations.len())));
        let ann_take = annotations.len().min(limit.saturating_sub(docs_take));
        let hits: Vec<Value> = docs
            .into_iter()
            .take(docs_take)
            .chain(annotations.into_iter().take(ann_take))
            .collect();

        let total = docs_total.saturating_add(annotations_total);
        Ok(json!({
            "count": hits.len(),
            "total": total,
            "has_more": (hits.len() as i64) < total,
            "hits": hits,
            "matched": expr,
            // Additive to `memory.search`'s own shape: which project the hits
            // were scoped to. The search echoes the expression it ran; the
            // brief chose the scope as well, so it echoes that too.
            "project": project,
            "reserved_docs": reserved,
            "docs_total": docs_total,
            "annotations_total": annotations_total,
            "semantic": semantic,
        }))
    }

    // ---- task.cancel ---------------------------------------------------------

    /// `task.cancel` — abandon a task. Param: `ref`. `backlog|pending|active ->
    /// cancelled`. The row is retained, not deleted, which is what keeps the
    /// event log and the short_id sequence honest; it simply stops counting in
    /// reports (`Status::counts_in_reports`).
    pub fn task_cancel(&self, p: &Value) -> Result<Value, ApiError> {
        let target = ref_param(p)?.clone();
        let expected_rev = opt_i64(p, "expected_rev")?;
        let actor = opt_str_nonempty(p, "actor")?;
        let force_claim = opt_bool(p, "force_claim")?.unwrap_or(false);
        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_value_on(&tx, &target)?;
        guard_rev(expected_rev, &task)?;
        match task.status {
            s if s.is_open() => {}
            other => {
                return Err(ApiError::conflict(format!(
                    "cannot cancel {} {} task (only triage|backlog|pending|active -> cancelled)",
                    article_for_status(other),
                    other.as_str()
                )));
            }
        }
        // D236, after the status check so the first refusal names the cause.
        let closed = claim_close_guard(&tx, &task, actor.as_deref(), force_claim)?;
        let claim_forced = closed.forced;

        let now_ts = crate::clock::now();
        let ts = now_ts.to_string();
        // Closing an open interval into tracked time, exactly as stop/done do.
        let elapsed = if task.status == Status::Active {
            seconds_between(task.active_since.as_deref(), now_ts)
        } else {
            0
        };
        let total = task.tracked_seconds + elapsed;
        let mut cancel_payload = json!({ "from": task.status.as_str() });
        // D236: the claim this cancellation ends, so `undo` can put it back.
        if let Some((by, until)) = &closed.stored {
            cancel_payload["claim"] = json!({ "holder": by, "expires": until });
        }
        if let Some(by) = &claim_forced {
            cancel_payload["claim_forced"] = json!(by);
        }
        // D189: cancelling a running task closes its interval, and names it.
        if task.status == Status::Active {
            cancel_payload["interval_started"] = json!(task.active_since);
            // D215: the seconds it folded in, exactly, for `undo`.
            cancel_payload["interval"] = json!(iso_duration(elapsed));
        }

        tx.execute(
            "UPDATE tasks SET status='cancelled', active_since=NULL, \
             tracked_seconds=?1, rev=?2, modified=?3 WHERE id=?4",
            params![total, task.rev + 1, ts, task.id],
        )?;
        insert_event(&tx, Entity::Task, &task.id, "cancel", &cancel_payload)?;
        // Cancelling a blocker resolves it (D11), so dependents may become
        // actionable — surface the same unblock cascade task.done reports.
        let unblocked = Self::compute_unblocked(&tx, &task.id)?;
        tx.commit()?;

        Ok(commands::TaskCancelled {
            short_id: task.short_id,
            unblocked,
        }
        .into())
    }

    // ---- task.triage ---------------------------------------------------------

    /// The three ways out of triage (D238), each one call.
    pub(crate) const TRIAGE_ACTIONS: [&'static str; 3] = ["accept", "decline", "duplicate"];

    /// `task.triage` — settle a proposal (D238). Params: `ref`, `action`
    /// (`accept`, `decline` or `duplicate`), `reason` (decline only: kept as a
    /// note), `of` (duplicate only: the task it repeats), `expected_rev`.
    ///
    /// `accept` stores `pending`, so the computed backlog still applies to a
    /// future `wait`/`scheduled`, and records an `accept` event that `undo`
    /// takes back. `decline` writes the reason note, then the `cancel` event,
    /// so `undo` puts the proposal back in triage. `duplicate` cancels it,
    /// moves its live notes to the original (each an `annotation.move`, D211),
    /// and links it to the original with `duplicates`; that link's event is
    /// written last, and `undo` refuses it by name rather than take back half.
    /// A task not in triage is a `conflict`.
    pub fn task_triage(&self, p: &Value) -> Result<Value, ApiError> {
        let target = ref_param(p)?.clone();
        let action = req_str(p, "action")?;
        if !Self::TRIAGE_ACTIONS.contains(&action.as_str()) {
            return Err(ApiError::bad_request(format!(
                "action must be one of {} (got {action:?})",
                Self::TRIAGE_ACTIONS.join(", ")
            )));
        }
        let reason = opt_str_nonempty(p, "reason")?;
        if reason.is_some() && action != "decline" {
            return Err(ApiError::bad_request(
                "`reason` goes with action `decline`; nothing was changed",
            ));
        }
        let of = p.get("of").filter(|v| !v.is_null()).cloned();
        match (action.as_str(), &of) {
            ("duplicate", None) => {
                return Err(ApiError::bad_request(
                    "action `duplicate` needs `of`: the task this one repeats",
                ))
            }
            ("accept" | "decline", Some(_)) => {
                return Err(ApiError::bad_request(
                    "`of` goes with action `duplicate`; nothing was changed",
                ))
            }
            _ => {}
        }
        let expected_rev = opt_i64(p, "expected_rev")?;
        // D236: decline and duplicate close the task, so a live claim guards
        // them exactly as it guards `task.cancel`.
        let actor = opt_str_nonempty(p, "actor")?;
        let force_claim = opt_bool(p, "force_claim")?.unwrap_or(false);

        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_value_on(&tx, &target)?;
        guard_rev(expected_rev, &task)?;
        if task.status != Status::Triage {
            return Err(ApiError::conflict(format!(
                "#{} is {}, not in triage: only a proposal can be accepted, declined or marked \
                 a duplicate",
                task.short_id,
                task.status_text()
            )));
        }
        let original = match &of {
            Some(r) => {
                let o = self.resolve_ref_value_on(&tx, r)?;
                if o.id == task.id {
                    return Err(ApiError::conflict(format!(
                        "#{} cannot be a duplicate of itself — name the task it repeats in `of`",
                        task.short_id
                    )));
                }
                Some(o)
            }
            None => None,
        };
        let closed = if action == "accept" {
            None
        } else {
            Some(claim_close_guard(
                &tx,
                &task,
                actor.as_deref(),
                force_claim,
            )?)
        };

        let ts = now();
        let mut rev = task.rev;
        let mut moved = 0usize;
        if action == "accept" {
            rev += 1;
            tx.execute(
                "UPDATE tasks SET status='pending', rev=?1, modified=?2 WHERE id=?3",
                params![rev, ts, task.id],
            )?;
            insert_event(
                &tx,
                Entity::Task,
                &task.id,
                "accept",
                &json!({ "from": Status::Triage.as_str() }),
            )?;
        } else {
            if let Some(body) = &reason {
                let note = crate::clock::uuid_v7().to_string();
                tx.execute(
                    "INSERT INTO annotations (id, task_id, body, created) VALUES (?1, ?2, ?3, ?4)",
                    params![note, task.id, body, ts],
                )?;
                insert_event(
                    &tx,
                    Entity::Task,
                    &task.id,
                    "annotation.add",
                    &json!({ "id": note, "body": body }),
                )?;
                rev += 1;
            }
            rev += 1;
            tx.execute(
                "UPDATE tasks SET status='cancelled', rev=?1, modified=?2 WHERE id=?3",
                params![rev, ts, task.id],
            )?;
            let mut payload = json!({ "from": Status::Triage.as_str() });
            if let Some(o) = &original {
                payload["duplicate_of"] = json!(o.id);
            }
            // D236: the claim this ends, so `undo` of a decline puts it back.
            if let Some(c) = &closed {
                if let Some((by, until)) = &c.stored {
                    payload["claim"] = json!({ "holder": by, "expires": until });
                }
                if let Some(by) = &c.forced {
                    payload["claim_forced"] = json!(by);
                }
            }
            insert_event(&tx, Entity::Task, &task.id, "cancel", &payload)?;
        }
        if let Some(o) = &original {
            let notes: Vec<String> = {
                let mut stmt = tx.prepare(
                    "SELECT id FROM annotations WHERE task_id = ?1 AND removed IS NULL ORDER BY id",
                )?;
                let rows = stmt.query_map(params![task.id], |r| r.get::<_, String>(0))?;
                rows.collect::<Result<_, _>>()?
            };
            for note in &notes {
                tx.execute(
                    "UPDATE annotations SET task_id = ?1 WHERE id = ?2",
                    params![o.id, note],
                )?;
                insert_event(
                    &tx,
                    Entity::Task,
                    &o.id,
                    "annotation.move",
                    &json!({ "id": note, "from": task.id, "to": o.id }),
                )?;
            }
            moved = notes.len();
            if moved > 0 {
                tx.execute(
                    "UPDATE tasks SET rev = rev + ?1, modified = ?2 WHERE id = ?3",
                    params![moved as i64, ts, o.id],
                )?;
                rev += moved as i64;
                tx.execute("UPDATE tasks SET rev=?1 WHERE id=?2", params![rev, task.id])?;
            }
            // The work that waited on the proposal now waits on the task it
            // repeats: each `depends_on` edge is re-pointed at the original,
            // as a `dependency.remove` and `dependency.add` on the dependent,
            // unless the new edge would close a cycle (or point a task at
            // itself), in which case the edge is only dropped.
            let dependents: Vec<(String, i64)> = {
                let mut stmt = tx.prepare(
                    "SELECT t.id, t.rev FROM dependencies d JOIN tasks t ON t.id = d.task_id \
                     WHERE d.depends_on_id = ?1 ORDER BY t.short_id",
                )?;
                let rows = stmt.query_map(params![task.id], |r| Ok((r.get(0)?, r.get(1)?)))?;
                rows.collect::<Result<_, _>>()?
            };
            for (dep_id, dep_rev) in dependents {
                tx.execute(
                    "DELETE FROM dependencies WHERE task_id = ?1 AND depends_on_id = ?2",
                    params![dep_id, task.id],
                )?;
                insert_event(
                    &tx,
                    Entity::Task,
                    &dep_id,
                    "dependency.remove",
                    &json!({ "depends_on": task.id }),
                )?;
                let mut bump = 1i64;
                if dep_id != o.id && !super::reaches(&tx, &o.id, &dep_id)? {
                    tx.execute(
                        "INSERT OR IGNORE INTO dependencies (task_id, depends_on_id) \
                         VALUES (?1, ?2)",
                        params![dep_id, o.id],
                    )?;
                    insert_event(
                        &tx,
                        Entity::Task,
                        &dep_id,
                        "dependency.add",
                        &json!({ "depends_on": o.id }),
                    )?;
                    bump += 1;
                }
                tx.execute(
                    "UPDATE tasks SET rev = ?1, modified = ?2 WHERE id = ?3",
                    params![dep_rev + bump, ts, dep_id],
                )?;
            }
            super::graph::link_tasks(&tx, &task.id, &o.id, "duplicates", &ts)?;
            // The newest event, always — even when the link was already there
            // — so `undo` refuses the duplicate whole instead of taking back
            // only its cancel.
            insert_event(
                &tx,
                Entity::Task,
                &task.id,
                "duplicate",
                &json!({ "of": o.id, "moved": moved }),
            )?;
        }
        // A proposal can block other work; closing it releases them (D11).
        let unblocked = if action == "accept" {
            Vec::new()
        } else {
            Self::compute_unblocked(&tx, &task.id)?
        };
        let after = self.resolve_ref_value_on(&tx, &json!(task.id))?;
        tx.commit()?;

        let mut out = json!({
            "short_id": task.short_id,
            "title": task.title,
            "action": action,
            "status": after.status_text(),
            "_rev": after.rev,
            "unblocked": unblocked,
        });
        if let Some(o) = &original {
            out["of"] = json!({ "short_id": o.short_id, "title": o.title });
            out["moved_annotations"] = json!(moved);
        }
        Ok(out)
    }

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

    // ---- task.reopen ---------------------------------------------------------

    /// `task.reopen` — bring a closed task back. Param: `ref`. `done|cancelled
    /// -> pending`, clearing [`Task::completed`] so the reopened task cannot
    /// still answer a `completed.after:` query about a week it is no longer
    /// finished in.
    pub fn task_reopen(&self, p: &Value) -> Result<Value, ApiError> {
        let target = ref_param(p)?.clone();
        let expected_rev = opt_i64(p, "expected_rev")?;
        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_value_on(&tx, &target)?;
        guard_rev(expected_rev, &task)?;
        match task.status {
            Status::Done | Status::Cancelled => {}
            other => {
                return Err(ApiError::conflict(format!(
                    "cannot reopen {} {} task (only done|cancelled -> pending)",
                    article_for_status(other),
                    other.as_str()
                )));
            }
        }

        // D238: a proposal that was declined, marked a duplicate or cancelled
        // comes back as a proposal, not as accepted work.
        let to = if task.status == Status::Cancelled && cancelled_from_triage(&tx, &task.id)? {
            Status::Triage
        } else {
            Status::Pending
        };
        let ts = now();
        tx.execute(
            // D165: the pin goes with the completion it belonged to; the next
            // `task.done` pins afresh.
            "UPDATE tasks SET status=?1, completed=NULL, delivered_annotation_id=NULL, \
             rev=?2, modified=?3 WHERE id=?4",
            params![to.as_str(), task.rev + 1, ts, task.id],
        )?;
        insert_event(
            &tx,
            Entity::Task,
            &task.id,
            "reopen",
            &json!({ "from": task.status.as_str(), "to": to.as_str() }),
        )?;
        // Read AFTER the UPDATE, so the reopened task is already back among
        // its dependents' unresolved blockers and the count below is the one
        // the store now holds.
        let blocked = Self::compute_reblocked(&tx, &task.id)?;
        tx.commit()?;

        Ok(commands::TaskReopened {
            short_id: task.short_id,
            status: to.as_str(),
            blocked,
        }
        .into())
    }

    /// short_ids of the open dependents this reopen just put back into
    /// `blocked` — the inverse of [`Engine::compute_unblocked`].
    ///
    /// Run inside the reopening transaction and AFTER the status write, so a
    /// dependent flipped by this call is exactly one whose count of
    /// still-unresolved blockers is now **one**: the reopened task is back
    /// among them, and if it were not the only one the dependent was already
    /// blocked and nothing changed for it.
    ///
    /// It exists because `task.done` has always answered `unblocked` and its
    /// inverse answered nothing (D69). Reopening is what an agent does the
    /// moment it finds it closed a task too early, and it was removing work
    /// from its own actionable set with no signal: the next `@working` list
    /// came back shorter and no response said why.
    fn compute_reblocked(
        tx: &rusqlite::Transaction,
        reopened_id: &str,
    ) -> Result<Vec<i64>, ApiError> {
        // Enum-derived, never caller text — see `Status::sql_in_list`.
        let open = Status::sql_in_list(Status::is_open);
        let terminal = Status::sql_in_list(Status::is_terminal);
        let mut stmt = tx.prepare(&format!(
            "SELECT t.short_id FROM dependencies d              JOIN tasks t ON t.id = d.task_id              WHERE d.depends_on_id = ?1 AND t.status IN ({open})              AND ( SELECT COUNT(*) FROM dependencies d2                    JOIN tasks b ON b.id = d2.depends_on_id                    WHERE d2.task_id = t.id AND b.status NOT IN ({terminal}) ) = 1              ORDER BY t.short_id",
        ))?;
        let rows = stmt.query_map(params![reopened_id], |r| r.get::<_, i64>(0))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}

/// D238: whether the newest cancellation of `task_id` left `triage` — a
/// `cancel` event (decline, duplicate, cancel) or a `modify` that set
/// `cancelled`, whose `before` names the status it replaced. Newest by
/// `rowid`, the order the rows arrived, as `event.revert` reads it (#422).
fn cancelled_from_triage(tx: &rusqlite::Transaction, task_id: &str) -> Result<bool, ApiError> {
    let payload: Option<(String, String)> = tx
        .query_row(
            "SELECT op, payload FROM events WHERE entity_id = ?1 \
             AND (op = 'cancel' OR (op = 'modify' AND payload LIKE '%\"status\"%')) \
             ORDER BY rowid DESC LIMIT 1",
            params![task_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((op, payload)) = payload else {
        return Ok(false);
    };
    let v: Value = serde_json::from_str(&payload).unwrap_or(Value::Null);
    let from = if op == "cancel" {
        &v["from"]
    } else {
        &v["before"]["status"]
    };
    Ok(from == Status::Triage.as_str())
}

/// One string field out of an event payload.
///
/// A function taking the key as a parameter rather than a literal
/// `.get("actor")` chain: D32's guard bans that shape across the engine because
/// it cannot tell an absent value from a wrong-typed one.
fn payload_field(payload: &Value, key: &str) -> Option<String> {
    payload.get(key).and_then(Value::as_str).map(str::to_string)
}

/// The text the brief's semantic side embeds (D196): the task's title, its
/// tags and its project's leaf — the words [`derive_match_expr`] takes, as
/// prose rather than an expression, so the model reads the title whole.
fn meaning_query(title: &str, tags: &[String], project: Option<&str>) -> String {
    let mut parts: Vec<&str> = vec![title];
    parts.extend(tags.iter().map(String::as_str));
    if let Some(p) = project {
        parts.push(p.rsplit('.').next().unwrap_or(p));
    }
    parts.join(" ")
}

/// The FTS5 MATCH expression for one task's brief, or `None` when the task
/// carries no searchable word at all.
///
/// Terms are the title's words, its tags, and the project's last dotted
/// segment — `work.tasqx` contributes `tasqx`, because the parent is an
/// organising prefix shared by every sibling project and matches accordingly.
/// Each is lowercased, stripped of surrounding punctuation, deduplicated, and
/// quoted as its own phrase; the phrases are joined with `OR`.
///
/// Quoting is `phrase_escape`'s rule (a `"` inside a term is doubled), because
/// the words are the caller's even though the expression is tasqx's: an
/// unescaped quote ends a phrase early and leaves the whole expression
/// unparseable, which would turn a brief into a `bad_request` on nothing worse
/// than a quoted word in a title.
pub(super) fn derive_match_expr(
    title: &str,
    tags: &[String],
    project: Option<&str>,
) -> Option<String> {
    let mut terms: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut push = |word: &str| {
        // `content_words` trims, lowercases and drops a stopword for the
        // reason the list gives. One character is never a useful disjunct
        // and is often punctuation that survived the trim.
        for (_, w) in super::memory::content_words(word) {
            if w.chars().count() >= 2 && seen.insert(w.clone()) {
                terms.push(w);
            }
        }
    };
    for word in title.split_whitespace() {
        push(word);
    }
    for tag in tags {
        push(tag);
    }
    if let Some(p) = project {
        // The leaf, not the whole dotted path: `work.tasqx` and `work.notes`
        // share `work`, so the prefix is an organising word rather than a
        // subject and matching on it would pull in every sibling.
        push(p.rsplit('.').next().unwrap_or(p));
    }
    if terms.is_empty() {
        return None;
    }
    let quoted: Vec<String> = terms
        .iter()
        .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
        .collect();
    Some(quoted.join(" OR "))
}

/// The conflict a stale `expected_rev` on a task answers with, in the CLI's
/// words; `mcp_surface_message` rewrites both remedies from `data` (D169).
/// Shared by `task.modify` and `annotation.update` (D165), which guard the
/// same `_rev`.
pub(super) fn stale_rev(exp: i64, task: &Task) -> ApiError {
    ApiError::new(
        crate::ErrorCode::Conflict,
        format!(
            "expected_rev {exp} but task is at rev {}: re-read with \
             `tasqx show {} --json` and retry with --expected-rev {}",
            task.rev, task.short_id, task.rev
        ),
        Some(json!({
            "expected": exp,
            "current": task.rev,
            "task": { "short_id": task.short_id, "title": task.title },
        })),
    )
}

/// #638: `task.modify`'s optimistic-concurrency guard for the lifecycle verbs
/// (`start`, `stop`, `done`, `cancel`, `reopen`), checked against the row read
/// under the write lock, so a board drag never lands on a task somebody else
/// changed since the card was drawn.
pub(super) fn guard_rev(expected: Option<i64>, task: &Task) -> Result<(), ApiError> {
    match expected {
        Some(exp) if exp != task.rev => Err(stale_rev(exp, task)),
        _ => Ok(()),
    }
}

/// One `SELECT id, body, created FROM annotations` row as the ANNOTATION
/// object `task.get` returns, body capped per D148.
fn annotation_row(r: &rusqlite::Row, max_body: Option<u64>) -> rusqlite::Result<Value> {
    let mut row = Map::new();
    row.insert("id".to_string(), json!(r.get::<_, String>(0)?));
    put_body(&mut row, r.get::<_, String>(1)?, max_body);
    row.insert("created".to_string(), json!(r.get::<_, String>(2)?));
    Ok(Value::Object(row))
}

/// The overrides a `done` event records: the open blockers `force` went
/// past, whose live claim it went past (D236), and the `tool` and `model` the
/// caller named. One rule, not two: what the caller named is on the event
/// whether or not a measurement was written beside it. The measurement is
/// the fact about spend; the event is the audit of the call. They can differ
/// — the measurement's `tool` falls back to `client` and this does not — and
/// that is not drift to reconcile: this key records what was said, the
/// measurement records what was concluded.
fn stamp_done_overrides(
    done_payload: &mut Value,
    blockers: &[OpenBlocker],
    claim_forced: Option<&str>,
    named: [(&str, &Option<String>); 2],
) {
    if !blockers.is_empty() {
        done_payload["forced"] = json!(true);
        done_payload["blocked_by"] = json!(blockers.iter().map(|b| b.short_id).collect::<Vec<_>>());
    }
    if let Some(by) = claim_forced {
        done_payload["claim_forced"] = json!(by);
    }
    for (key, value) in named {
        if let Some(v) = value {
            done_payload[key] = json!(v);
        }
    }
}

/// Refuse to complete `task` while any of `blockers` is still open; `force`
/// is the caller's way past it, checked by the caller.
fn refuse_open_blockers(task: &Task, blockers: &[OpenBlocker]) -> Result<(), ApiError> {
    if blockers.is_empty() {
        return Ok(());
    }
    let named = blockers
        .iter()
        .map(|b| format!("#{} ({})", b.short_id, b.status))
        .collect::<Vec<_>>()
        .join(", ");
    Err(ApiError::conflict(format!(
        "cannot complete #{}: blocked by {named}; force:true (or --force) completes it \
         anyway and records the override",
        task.short_id
    )))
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

impl SnapshotParts {
    /// These parts without the tag join: for a `task.list` whose filter names
    /// no tag, which reads the tags of its page afterwards instead (#13).
    const fn without_tags(self) -> Self {
        Self {
            tags: false,
            ..self
        }
    }

    /// The side tables `task.list` loads beside the filter inputs.
    fn for_list(want_deps: bool, want_tokens: bool) -> Self {
        match (want_deps, want_tokens) {
            (false, false) => SnapshotParts::FILTERS_ONLY,
            (true, false) => SnapshotParts::FILTERS_AND_DEPENDENCIES,
            (false, true) => SnapshotParts::FILTERS_AND_TOKENS,
            (true, true) => SnapshotParts::FILTERS_DEPENDENCIES_AND_TOKENS,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ErrorCode;

    /// #94: D268's status pre-filter left the closed rows out of the answer
    /// but not out of the read. `status NOT IN (...)` cannot use
    /// `idx_tasks_status`, so SQLite planned `SCAN tasks` and stepped over
    /// every closed row of a store's history to find its open ones. Each read
    /// the pre-filter narrows must search the index instead, and still keep a
    /// stored status no variant spells, wherever it sorts against the known
    /// names (`Weird` before them all, `dz` between two, `zz` after them all).
    #[test]
    fn a_closed_heavy_store_reads_its_open_rows_through_the_status_index() {
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({ "title": "the one open task" }))
            .unwrap();
        e.conn
            .execute_batch(
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 100000) \
                 INSERT INTO tasks (id, short_id, title, status, created, modified, completed) \
                 SELECT printf('closed-%06d', i), i + 10, 'closed ' || i, \
                        CASE WHEN i % 3 = 0 THEN 'cancelled' ELSE 'done' END, \
                        '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', '2026-02-01T00:00:00Z' \
                 FROM n;
                 INSERT INTO tasks (id, short_id, title, status, created, modified) VALUES \
                   ('odd-1', 2, 'stored Weird', 'Weird', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'), \
                   ('odd-2', 3, 'stored dz', 'dz', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'), \
                   ('odd-3', 4, 'stored zz', 'zz', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');",
            )
            .unwrap();

        let now = crate::clock::now();
        for text in ["@working", "status:pending", "status:active"] {
            let skip = unmatchable_stored_statuses(&Filter::parse(text, now).unwrap());
            assert!(!skip.is_empty(), "{text} must rule a status out");
            for sql in [
                lean_scan_sql(&skip),
                snapshot_rows_sql(&not_skipped(&skip, "WHERE", "status")),
                tag_join_sql(&skip),
            ] {
                let mut stmt = e
                    .conn
                    .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                    .unwrap();
                let plan: Vec<String> = stmt
                    .query_map([], |r| r.get::<_, String>(3))
                    .unwrap()
                    .map(Result::unwrap)
                    .collect();
                assert!(
                    !plan.iter().any(|step| step.starts_with("SCAN tasks")),
                    "{text}: {sql}\nplans a scan of every task: {plan:?}"
                );
            }
        }

        let listed = e.task_list(&json!({ "filter": "@working" })).unwrap();
        let mut titles: Vec<&str> = listed["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["title"].as_str().unwrap())
            .collect();
        titles.sort_unstable();
        assert_eq!(
            titles,
            [
                "stored Weird",
                "stored dz",
                "stored zz",
                "the one open task"
            ],
            "an unknown stored status reads as pending and must stay listed"
        );
    }

    /// Two tasks — #2 blocked by #1 — plus one annotation and one tag. It seeds
    /// no `token_usage` row: the third gated side table is covered by
    /// `report_summary_sums_token_measurements_per_group` (tests/increment.rs)
    /// and by the `EVERYTHING.statement_count() == SNAPSHOT_QUERY_COUNT` const
    /// assert above, not from here.
    fn seeded() -> Engine {
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({ "title": "blocker", "tags": ["shared"] }))
            .unwrap();
        e.task_add(&json!({ "title": "dependent", "tags": ["shared"] }))
            .unwrap();
        e.dependency_add(&json!({ "ref": 2, "depends_on": 1 }))
            .unwrap();
        e.annotation_add(&json!({ "ref": 1, "body": "a note" }))
            .unwrap();
        e
    }

    /// One task carrying `n` annotations, bodies numbered so an assertion can
    /// name which ones came back.
    fn with_annotations(n: usize) -> Engine {
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({ "title": "long-running" })).unwrap();
        for i in 0..n {
            e.annotation_add(&json!({ "ref": 1, "body": format!("note {i}") }))
                .unwrap();
        }
        e
    }

    /// A caller who knows the history is long must be able to ask for less of
    /// it, and what they get must be the RECENT end.
    ///
    /// `task.get` had no bound of any kind: no limit, no offset, no
    /// newest-first. An MCP client hit its tool-output limit on a real task
    /// whose annotations had accumulated over five days and could not ask for a
    /// smaller answer — the task with the richest history was the one the tool
    /// could not return. Newest-first because in every use that hit this, the
    /// recent annotations were the wanted ones and the oldest were the reason
    /// the payload was large.
    ///
    /// The page itself stays in chronological order: it is read as a history,
    /// and reversing it would make the rendered view disagree with every other
    /// surface that prints annotations.
    /// Finding #7 (audit-2026-09): an `expected_rev` conflict named the two
    /// numbers and nothing else — no next step, unlike every other refusal in
    /// this tool. The message must name the retry, and `data` must carry
    /// enough of the current row that a caller can retry in one round trip
    /// rather than two (a re-read then a retry).
    #[test]
    fn expected_rev_conflict_names_the_retry_and_carries_the_current_state() {
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({ "title": "first edit" })).unwrap();
        e.task_modify(&json!({ "ref": 1, "set": { "title": "second edit" } }))
            .unwrap(); // bumps rev to 2

        let err = e
            .task_modify(&json!({
                "ref": 1,
                "set": { "title": "third edit" },
                "expected_rev": 1,
            }))
            .unwrap_err();
        assert!(
            err.message.contains("tasqx show") || err.message.contains("--expected-rev"),
            "the message must name the retry step: {}",
            err.message
        );
        let data = err
            .data
            .expect("a conflict on expected_rev must carry data");
        assert_eq!(data["expected"], json!(1));
        assert_eq!(data["current"], json!(2));
        assert_eq!(data["task"]["short_id"], json!(1));
        assert_eq!(data["task"]["title"], json!("second edit"));
    }

    /// Finding #9 (audit-2026-09): a re-`start` on an already-active task
    /// answered exactly the same "Started" line as a genuine start, so a human
    /// re-running a lost command could not tell whether the timer had just
    /// been reset. The idempotent path must SAY it changed nothing.
    #[test]
    fn restarting_an_active_task_says_it_was_already_running() {
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({ "title": "restart" })).unwrap();
        let first = e.task_start(&json!({ "ref": 1 })).unwrap();
        assert_eq!(first["already_running"], json!(false));

        let second = e.task_start(&json!({ "ref": 1 })).unwrap();
        assert_eq!(second["already_running"], json!(true));
        assert_eq!(
            second["interval_started"], first["interval_started"],
            "the timer must not have reset"
        );
    }

    #[test]
    fn task_get_returns_the_newest_annotations_when_a_limit_is_given() {
        let e = with_annotations(10);
        let out = e
            .task_get(&json!({ "ref": 1, "annotations_limit": 3 }))
            .unwrap();
        let bodies: Vec<&str> = out["annotations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["body"].as_str().unwrap())
            .collect();
        assert_eq!(bodies, ["note 7", "note 8", "note 9"]);
        assert_eq!(out["annotations_total"], json!(10));
    }

    /// `tasqx why --json` (#150): the human form of `why` prints the urgency
    /// breakdown, but `--json` is a bare `task.get` result, and `task.get`
    /// never carried the terms that add up to `urgency` — only the total.
    /// `explain: true` is the additive, D56-safe opt-in: the key is absent by
    /// default (every existing `task.get` caller sees no change) and present,
    /// summing to the stored `urgency`, only when asked for.
    #[test]
    fn task_get_with_explain_carries_the_urgency_breakdown() {
        let e = seeded();
        let out = e.task_get(&json!({ "ref": 1 })).unwrap();
        assert!(
            out.get("urgency_breakdown").is_none(),
            "urgency_breakdown must stay absent unless explain:true is asked for"
        );

        let out = e.task_get(&json!({ "ref": 1, "explain": true })).unwrap();
        let b = &out["urgency_breakdown"];
        assert!(b["priority"].is_f64() || b["priority"].is_i64());
        assert!(b["due_proximity"].is_f64() || b["due_proximity"].is_i64());
        assert!(b["age"].is_f64() || b["age"].is_i64());
        let sum = b["priority"].as_f64().unwrap()
            + b["due_proximity"].as_f64().unwrap()
            + b["age"].as_f64().unwrap();
        let rounded = (sum * 10.0).round() / 10.0;
        assert_eq!(rounded, out["urgency"].as_f64().unwrap());
        assert_eq!(
            b["total"].as_f64().unwrap(),
            out["urgency"].as_f64().unwrap()
        );
    }

    /// An offset walks BACKWARDS from the newest, so the caller pages into
    /// history without having to know how much of it there is first.
    #[test]
    fn annotations_offset_pages_back_through_the_history() {
        let e = with_annotations(10);
        let out = e
            .task_get(&json!({ "ref": 1, "annotations_limit": 3, "annotations_offset": 3 }))
            .unwrap();
        let bodies: Vec<&str> = out["annotations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["body"].as_str().unwrap())
            .collect();
        assert_eq!(bodies, ["note 4", "note 5", "note 6"]);
    }

    /// Stamp each `note {i}` with a hand-picked `created`, so a test can put
    /// the store in the state a fast machine reaches by itself.
    ///
    /// `crate::datetime::now` prints a jiff `Timestamp`, whose fractional second is
    /// VARIABLE-LENGTH — trailing zeros trimmed, the fraction gone entirely at
    /// a whole second. The stamps below are what ten annotations a few hundred
    /// microseconds apart genuinely look like; writing them directly is the
    /// only way to reproduce it without racing a clock.
    fn stamp_annotations(e: &Engine, stamps: &[&str]) {
        for (i, ts) in stamps.iter().enumerate() {
            let n = e
                .conn
                .execute(
                    "UPDATE annotations SET created = ?1 WHERE body = ?2",
                    params![ts, format!("note {i}")],
                )
                .unwrap();
            assert_eq!(n, 1, "note {i} must exist exactly once to be stamped");
        }
    }

    /// #30: a removed note keeps its row with an empty body (D113), so a
    /// resume that picked "the newest row" showed `body: ""` and hid the
    /// note an agent actually left last. It must pick the newest LIVE note,
    /// and a task whose only note is removed has nothing to resume from.
    #[test]
    fn resume_shows_the_newest_live_note_never_a_removed_one() {
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({ "title": "kept" })).unwrap();
        e.task_add(&json!({ "title": "emptied" })).unwrap();
        e.annotation_add(&json!({ "ref": 1, "body": "the live one" }))
            .unwrap();
        let gone = e
            .annotation_add(&json!({ "ref": 1, "body": "taken back" }))
            .unwrap();
        let only = e
            .annotation_add(&json!({ "ref": 2, "body": "also taken back" }))
            .unwrap();
        for (task, note) in [(1, &gone), (2, &only)] {
            e.annotation_remove(&json!({ "ref": task, "annotation_id": note["annotation"]["id"] }))
                .unwrap();
        }

        let out = e.task_next(&json!({ "resume": true })).unwrap();
        let recent = out["recent"].as_array().unwrap();
        let notes: Vec<(i64, &str)> = recent
            .iter()
            .map(|t| {
                (
                    t["short_id"].as_i64().unwrap(),
                    t["note"]["body"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            notes,
            [(1, "the live one")],
            "the previous live note, and no row for a task with none left: {out}"
        );
    }

    /// #30: `annotations(task_id, id)` serves every per-task note read in id
    /// order, so none of them sorts a task's notes in a temporary b-tree.
    ///
    /// `resume_rows` keeps one sort: its outer `ORDER BY a.id` ranks the
    /// tasks in play by their newest note, a sort of the result rows (one per
    /// open task) that no annotations index can serve. It was there before
    /// the index and is not a per-task note read; what the index changes for
    /// it is the correlated subquery that finds each task's newest note.
    #[test]
    fn per_task_note_reads_walk_the_task_id_index_without_a_temp_sort() {
        let e = with_annotations(3);
        let plan = |sql: &str| -> Vec<String> {
            let mut stmt = e
                .conn
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap();
            let unbound = vec![rusqlite::types::Null; stmt.parameter_count()];
            stmt.query_map(rusqlite::params_from_iter(unbound), |r| {
                r.get::<_, String>(3)
            })
            .unwrap()
            .map(Result::unwrap)
            .collect()
        };
        let uses_index = |steps: &[String]| {
            steps
                .iter()
                .any(|step| step.contains("USING INDEX idx_annotations_task_id (task_id=?)"))
        };
        for sql in [ANNOTATIONS_PAGE_SQL, OPENING_PARAGRAPH_SQL] {
            let steps = plan(sql);
            assert!(
                uses_index(&steps) && !steps.iter().any(|s| s.contains("TEMP B-TREE")),
                "{sql}\nmust walk annotations(task_id, id) with no temp sort: {steps:?}"
            );
        }
        let sql = resume_rows_sql();
        let steps = plan(&sql);
        let sorts: Vec<&String> = steps.iter().filter(|s| s.contains("TEMP B-TREE")).collect();
        assert!(
            uses_index(&steps) && sorts == ["USE TEMP B-TREE FOR ORDER BY"],
            "{sql}\nmust find each newest note through annotations(task_id, id), \
             sorting only the result rows: {steps:?}"
        );
    }

    /// The page is ordered by `id`, and `created` may not get a vote (D142).
    ///
    /// Ordering by the `created` TEXT put an OLDER annotation above a newer
    /// one: under SQLite's BINARY collation `'Z'` (0x5A) sorts above every
    /// digit and above `'.'`, so `...10.1Z` > `...10.12Z` > `...10.123Z` even
    /// though each is later than the last. A release run caught it — the
    /// aarch64 runner is fast enough that ten annotations land inside one
    /// millisecond, and any one whose last digit is a zero gets trimmed and
    /// jumps the queue. The newest page then returns the wrong rows, and a
    /// reader has no way to notice.
    #[test]
    fn annotations_page_orders_by_id_not_the_variable_length_created_text() {
        let e = with_annotations(4);
        // Chronological, and deliberately DESCENDING in BINARY text order for
        // the first three: 'Z' beats '2', which beats nothing at all.
        stamp_annotations(
            &e,
            &[
                "2026-01-01T00:00:10.1Z",
                "2026-01-01T00:00:10.12Z",
                "2026-01-01T00:00:10.123Z",
                "2026-01-01T00:00:11Z",
            ],
        );

        let page = |limit: u64, offset: u64| -> Vec<String> {
            let out = e
                .task_get(&json!({
                    "ref": 1,
                    "annotations_limit": limit,
                    "annotations_offset": offset,
                }))
                .unwrap();
            out["annotations"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a["body"].as_str().unwrap().to_string())
                .collect()
        };

        assert_eq!(
            page(2, 0),
            ["note 2", "note 3"],
            "the newest page is the last two WRITTEN, whatever their text stamps sort like"
        );
        assert_eq!(
            page(2, 2),
            ["note 0", "note 1"],
            "and the offset walks back over the other two, with no row shown twice or skipped"
        );
        assert_eq!(
            page(4, 0),
            ["note 0", "note 1", "note 2", "note 3"],
            "the whole history stays in the order it was written"
        );
    }

    /// `task.brief` picks the prerequisite's newest note by the same key
    /// (D142): the two correlated subqueries order by `id` as well.
    ///
    /// This is the surface where the wrong row is most expensive — the
    /// prerequisite's LAST note is "what it concluded", and an older one in its
    /// place reads as a conclusion that was since revised.
    #[test]
    fn brief_takes_the_prerequisites_newest_annotation_by_id() {
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({ "title": "blocker" })).unwrap();
        e.task_add(&json!({ "title": "dependent" })).unwrap();
        e.dependency_add(&json!({ "ref": 2, "depends_on": 1 }))
            .unwrap();
        for i in 0..3 {
            e.annotation_add(&json!({ "ref": 1, "body": format!("note {i}") }))
                .unwrap();
        }
        stamp_annotations(
            &e,
            &[
                "2026-01-01T00:00:10.1Z",
                "2026-01-01T00:00:10.12Z",
                "2026-01-01T00:00:10.123Z",
            ],
        );

        let out = e.task_brief(&json!({ "ref": 2 })).unwrap();
        let annotation = &out["neighbourhood"]["depends_on"][0]["annotation"];
        assert_eq!(
            annotation["body"],
            json!("note 2"),
            "the conclusion is the LAST note written, not the one whose text stamp sorts highest"
        );
        assert_eq!(
            annotation["created"],
            json!("2026-01-01T00:00:10.123Z"),
            "and its own stamp comes back with it — body and created must be the same row"
        );
    }

    /// Elision must be SAID, not merely done.
    ///
    /// Silent truncation is worse than the 58 KB payload it replaces: a reader
    /// who cannot tell a short history from a trimmed one draws conclusions
    /// from the half they were given. This project has paid for that shape
    /// repeatedly — a field that drives behaviour and appears on no read
    /// surface — so the response names the total and the offset that fetches
    /// the next page, and stops naming a next page once there is none.
    #[test]
    fn an_elided_history_names_its_total_and_the_offset_that_continues_it() {
        let e = with_annotations(10);
        let first = e
            .task_get(&json!({ "ref": 1, "annotations_limit": 4 }))
            .unwrap();
        assert_eq!(first["annotations_total"], json!(10));
        assert_eq!(first["annotations_next_offset"], json!(4));

        let last = e
            .task_get(&json!({ "ref": 1, "annotations_limit": 4, "annotations_offset": 8 }))
            .unwrap();
        assert_eq!(last["annotations"].as_array().unwrap().len(), 2);
        assert!(
            last["annotations_next_offset"].is_null(),
            "the oldest page must not advertise a page behind it"
        );
    }

    /// Absent means ALL, and it must keep meaning that.
    ///
    /// The bound is transport policy, applied by the MCP server where the
    /// payload limit lives (see `mcp::tools_call`); the JSON API itself may not
    /// start dropping rows from an answer clients have been reading whole since
    /// v1 was frozen. `0` therefore means zero rows, exactly as it does for
    /// `task.list`'s `limit` — one sentinel spelling across the API.
    #[test]
    fn an_absent_limit_returns_the_whole_history_and_zero_returns_none() {
        let e = with_annotations(10);
        let all = e.task_get(&json!({ "ref": 1 })).unwrap();
        assert_eq!(all["annotations"].as_array().unwrap().len(), 10);
        assert_eq!(all["annotations_total"], json!(10));
        assert!(all["annotations_next_offset"].is_null());

        let none = e
            .task_get(&json!({ "ref": 1, "annotations_limit": 0 }))
            .unwrap();
        assert_eq!(none["annotations"].as_array().unwrap().len(), 0);
        assert_eq!(none["annotations_total"], json!(10));
    }

    /// `task.get` must read every part of its answer from ONE snapshot.
    ///
    /// The response is assembled from six statements — the task row, tags,
    /// dependencies, the annotation page, the count behind it, and the
    /// measurements — and in WAL each takes its own snapshot, so a writer
    /// committing between two of them ships an answer that never existed. The
    /// pagination is what made it observable rather than theoretical:
    /// `annotations_total` and the page are separate reads, so a concurrent
    /// `annotation.add` yields a total the returned rows disagree with, and an
    /// `annotations_next_offset` computed from both.
    ///
    /// Structural, for the same reason `store_export_opens_its_snapshot_before_the_first_read`
    /// is: the interleaving point is inside SQLite and rusqlite's `hooks`
    /// feature — the only way to drive a write from between two of our reads —
    /// is not compiled in.
    #[test]
    fn every_detail_read_opens_its_snapshot_before_the_first_read() {
        // Each body through the shared lexer, test-only items skipped and
        // comments blanked: this function's prose names the constructor it
        // does not use, and a scanner that cannot tell code from a comment
        // would read that as the defect it warns about.
        let body_of = |name: &str| -> String {
            crate::rust_source::fn_body(include_str!("task.rs"), name)
                .unwrap_or_else(|| panic!("{name} exists"))
        };

        // D136 split the detail read in two: `task_get` opens the snapshot and
        // delegates, `task_brief` opens one and then assembles this answer plus
        // two more sets of reads under it. Both are entry points and both carry
        // the obligation, so both are scanned — a guard that still named only
        // `task_get` would have gone quiet the moment the second one appeared.
        for (entry, first_read) in [
            ("task_get", "self.task_detail_within_snapshot"),
            ("task_brief", "self.resolve_ref(p)"),
        ] {
            let body = body_of(entry);
            let guard = body.find("unchecked_transaction()").unwrap_or_else(|| {
                panic!("{entry} must open a transaction so its reads share one snapshot")
            });
            let read = body
                .find(first_read)
                .unwrap_or_else(|| panic!("{entry} reaches the store via {first_read}"));
            assert!(
                guard < read,
                "{entry}: the snapshot pins at the first read, so the transaction \
                 must be opened before it"
            );
            assert!(
                !body.contains("let _ = self.conn.unchecked_transaction"),
                "{entry}: a `_` binding drops the transaction on the spot, making \
                 the guard a no-op"
            );
        }

        // The shared body relies on ITS CALLER's snapshot and must not open a
        // second: `unchecked_transaction` is not reentrant, so one here is an
        // `internal` error on every `task.brief` rather than a subtle one.
        assert!(
            !body_of("task_detail_within_snapshot").contains("unchecked_transaction"),
            "the shared detail body takes the caller's snapshot, never its own"
        );

        // DEFERRED, never IMMEDIATE: a reader that takes the write lock blocks
        // every writer for its duration, which §2's "concurrent readers never
        // block" forbids.
        for name in ["task_get", "task_brief", "task_detail_within_snapshot"] {
            let body = body_of(name);
            for forbidden in ["begin_mutation", "Immediate"] {
                assert!(
                    !body.contains(forbidden),
                    "{name} is a read and must not take the write lock (`{forbidden}`)"
                );
            }
        }
    }

    /// A negative page size is refused at the edge, not cast into a huge one.
    #[test]
    fn a_negative_annotations_limit_is_refused() {
        let e = with_annotations(3);
        let err = e
            .task_get(&json!({ "ref": 1, "annotations_limit": -1 }))
            .unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::BadRequest);
    }

    /// `limit: 0` must not answer `next_offset` equal to the offset just
    /// requested — a naive pager that loops `while next_offset != null` on
    /// that shape never terminates, because the same offset comes back
    /// forever while `total` stays outstanding.
    #[test]
    fn task_list_limit_zero_does_not_loop_a_pager() {
        let e = seeded();
        let out = e.task_list(&json!({ "limit": 0 })).unwrap();
        assert_eq!(out["count"], 0);
        assert!(out["total"].as_u64().unwrap() > 0);
        assert_eq!(
            out["next_offset"],
            Value::Null,
            "limit:0 returned an empty page but pointed the caller right back \
             at the offset they just sent, so the documented pager loop \
             `while next_offset != null: offset = next_offset` never ends"
        );
    }

    /// D110: `task.list` over a caller who names no `limit` at all no longer
    /// answers the whole store — measured at 10,000 tasks, 4.55 MB and
    /// roughly 1.1M tokens for one response, with nothing saying anything was
    /// left out. The default now lives in the engine (D63/D70's placement,
    /// transport-only, is superseded), so `task.list` directly — the path
    /// `api`/the CLI drive — is bounded exactly like the MCP transport
    /// already bounded its own callers.
    #[test]
    fn task_list_with_no_limit_named_gets_the_engine_default_page() {
        let e = Engine::open_in_memory().unwrap();
        for i in 0..(DEFAULT_TASK_LIST_LIMIT + 20) {
            e.task_add(&json!({ "title": format!("task {i}") }))
                .unwrap();
        }
        let out = e.task_list(&json!({})).unwrap();
        assert_eq!(
            out["count"].as_u64().unwrap(),
            DEFAULT_TASK_LIST_LIMIT,
            "an absent `limit` must page at the engine default, not answer every row"
        );
        assert_eq!(
            out["total"].as_u64().unwrap(),
            DEFAULT_TASK_LIST_LIMIT + 20,
            "`total` still counts every matching row, so the caller can tell a page from the store"
        );
        assert_eq!(
            out["next_offset"],
            json!(DEFAULT_TASK_LIST_LIMIT),
            "next_offset must name where the rest of the store starts"
        );
    }

    /// D110's other half: a caller who NAMES a `limit` past
    /// [`MAX_TASK_LIST_LIMIT`] is clamped rather than honoured, on D43's
    /// precedent — otherwise `limit: 999999999` is the escape hatch that
    /// turns the default page's protection back off just by spelling a
    /// number instead of omitting the field.
    #[test]
    fn task_list_clamps_an_absurdly_large_named_limit() {
        assert_eq!(
            resolve_task_list_limit(&json!({})).unwrap(),
            DEFAULT_TASK_LIST_LIMIT
        );
        assert_eq!(resolve_task_list_limit(&json!({ "limit": 0 })).unwrap(), 0);
        assert_eq!(
            resolve_task_list_limit(&json!({ "limit": 25 })).unwrap(),
            25
        );
        assert_eq!(
            resolve_task_list_limit(&json!({ "limit": MAX_TASK_LIST_LIMIT })).unwrap(),
            MAX_TASK_LIST_LIMIT
        );
        assert_eq!(
            resolve_task_list_limit(&json!({ "limit": MAX_TASK_LIST_LIMIT + 1 })).unwrap(),
            MAX_TASK_LIST_LIMIT
        );
        assert_eq!(
            resolve_task_list_limit(&json!({ "limit": 999_999_999_u64 })).unwrap(),
            MAX_TASK_LIST_LIMIT
        );
        assert_eq!(
            resolve_task_list_limit(&json!({ "limit": u64::MAX })).unwrap(),
            MAX_TASK_LIST_LIMIT
        );

        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({ "title": "one task" })).unwrap();
        let out = e.task_list(&json!({ "limit": 999_999_999_u64 })).unwrap();
        assert_eq!(out["count"], json!(1));
        assert_eq!(out["next_offset"], Value::Null);
    }

    /// An explicit `limit` UNDER the default page is still honoured exactly —
    /// D110 only changes the ABSENT case, never second-guesses a caller who
    /// named a smaller number on purpose.
    #[test]
    fn task_list_honours_an_explicit_limit_under_the_default() {
        let e = seeded();
        let out = e.task_list(&json!({ "limit": 1 })).unwrap();
        assert_eq!(out["count"], json!(1));
    }

    /// D109: `project:` in a filter used to answer `No tasks.` at exit 0 for
    /// BOTH an unknown name and a right name typed in the wrong case, the
    /// same silence `status:pendign` answered before D34. A `project:` value
    /// naming nothing in the live projects table is now `not_found`, on the
    /// write side's own exact-match strictness (D23).
    #[test]
    fn task_list_refuses_a_project_filter_naming_no_live_project() {
        let e = Engine::open_in_memory().unwrap();
        e.project_create(&json!({ "name": "FIN-9695" })).unwrap();
        e.task_add(&json!({ "title": "t", "project": "FIN-9695" }))
            .unwrap();

        // Wrong case: the project exists, but not spelled this way.
        let err = e
            .task_list(&json!({ "filter": "project:fin-9695" }))
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::NotFound);
        assert!(err.message.contains("fin-9695"), "{}", err.message);

        // Genuinely unknown name.
        let err = e
            .task_list(&json!({ "filter": "project:nope-does-not-exist" }))
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::NotFound);
        assert!(
            err.message.contains("nope-does-not-exist"),
            "{}",
            err.message
        );

        // The exact, correctly-cased name still matches, as always.
        let out = e
            .task_list(&json!({ "filter": "project:FIN-9695" }))
            .unwrap();
        assert_eq!(out["count"], json!(1));
    }

    #[test]
    fn task_list_never_touches_the_annotations_table() {
        let e = seeded();
        // Dropping the table is what PROVES the read is gone: a statement
        // count can be met while still scanning a table end to end, and it is
        // the scan — not the statement — that costs a `tasqx list` its time on
        // a store with thousands of annotations.
        e.conn().execute_batch("DROP TABLE annotations").unwrap();

        let out = e.task_list(&json!({ "sort": ["short_id"] })).unwrap();
        assert_eq!(out["count"], 2);
        // `blocked` is read from `dependencies` and must SURVIVE the trim:
        // gating the wrong statement away would silently break `@blocked`
        // filtering and the `blocked` field of every listed row.
        assert_eq!(out["tasks"][0]["blocked"], json!(false));
        assert_eq!(out["tasks"][1]["blocked"], json!(true));
    }

    #[test]
    fn task_list_never_touches_the_token_usage_table() {
        let e = seeded();
        // The same proof as for annotations, for the gate added when token
        // accounting merged — and the stake is higher: `token_usage` gains a
        // row per attributed turn and is never pruned, so a `tasqx list` that
        // scanned it would get slower with every agent turn ever recorded.
        // `seeded()` deliberately writes no measurement, so counting rows here
        // would pass on a broken gate; dropping the table makes the read
        // impossible instead of merely cheap.
        e.conn().execute_batch("DROP TABLE token_usage").unwrap();

        let out = e.task_list(&json!({ "sort": ["short_id"] })).unwrap();
        assert_eq!(out["count"], 2);
    }

    /// #215: the only way to reach a task's token spend was `task.get` one
    /// ref at a time — `task.list` had no `tokens` field and no `-tokens`
    /// sort key, so "which tickets cost the most" cost one round-trip per
    /// task on a store where the SQL underneath answers it in one GROUP BY.
    #[test]
    fn task_list_sorts_and_projects_by_token_spend() {
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({ "title": "cheap" })).unwrap();
        e.task_add(&json!({ "title": "expensive" })).unwrap();
        // #1 (cheap) gets a small measurement, #2 (expensive) a large one, so
        // `-tokens` must put #2 first.
        e.token_add(&json!({
            "ref": 1, "source": "self-report", "tool": "claude-code",
            "confidence": "medium", "input_tokens": 10, "output_tokens": 5,
        }))
        .unwrap();
        e.token_add(&json!({
            "ref": 2, "source": "self-report", "tool": "claude-code",
            "confidence": "medium", "input_tokens": 1000, "output_tokens": 500,
            "cache_read_tokens": 2000, "cache_creation_tokens": 300,
        }))
        .unwrap();

        let out = e
            .task_list(&json!({ "sort": ["-tokens"], "fields": ["short_id", "tokens"] }))
            .unwrap();
        let tasks = out["tasks"].as_array().unwrap();
        assert_eq!(tasks.len(), 2);
        assert_eq!(
            tasks[0]["short_id"],
            json!(2),
            "the pricier task sorts first"
        );
        assert_eq!(
            tasks[0]["tokens"],
            json!({
                "input_tokens": 1000,
                "output_tokens": 500,
                "cache_read_tokens": 2000,
                "cache_creation_tokens": 300,
                "total_tokens": 0,
            }),
            "the four buckets, never a blended total (D48), and the D167 unsplit count apart"
        );
        assert_eq!(
            tasks[1]["tokens"],
            json!({
                "input_tokens": 10,
                "output_tokens": 5,
                "cache_read_tokens": 0,
                "cache_creation_tokens": 0,
                "total_tokens": 0,
            })
        );

        // Default listing (no `fields`) still omits `tokens`, exactly like
        // `depends_on` — a projection nobody asked for costs nothing.
        let default_out = e.task_list(&json!({})).unwrap();
        assert!(
            default_out["tasks"][0].get("tokens").is_none(),
            "tokens must stay opt-in on the default row"
        );
    }

    /// #663/D173: `estimate` and `tracked` join `SORT_KEYS` so grooming can
    /// sort by size, not just urgency. Both are magnitudes with a "no value"
    /// case — no `estimate` at all, or `tracked_seconds == 0` because the
    /// task was never started — and that case sorts LAST whichever way `-`
    /// points, the same promise `due` and `priority` keep (#775) through
    /// `opt_cmp_last`, despite `compare_by`'s blanket `desc` reversal (D173's finding). Proven both directions so a
    /// regression that only flips the ascending half would still go red.
    #[test]
    fn task_list_sorts_by_estimate_and_tracked_with_untracked_last() {
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({ "title": "small", "estimate": "PT30M" }))
            .unwrap();
        e.task_add(&json!({ "title": "big", "estimate": "PT4H" }))
            .unwrap();
        e.task_add(&json!({ "title": "unestimated" })).unwrap();

        let short_ids = |out: &Value| -> Vec<i64> {
            out["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t["short_id"].as_i64().unwrap())
                .collect()
        };

        let desc = e
            .task_list(&json!({ "sort": ["-estimate"], "fields": ["short_id"] }))
            .unwrap();
        assert_eq!(
            short_ids(&desc),
            [2, 1, 3],
            "-estimate: biggest first, the unestimated task last"
        );
        let asc = e
            .task_list(&json!({ "sort": ["estimate"], "fields": ["short_id"] }))
            .unwrap();
        assert_eq!(
            short_ids(&asc),
            [1, 2, 3],
            "estimate: smallest first, the unestimated task STILL last"
        );

        // `tracked_seconds` is never literally absent — 0 (never started) is
        // the "no value" case `-estimate` above spelled as `None`.
        e.task_modify(&json!({ "ref": "1", "set": { "tracked": "PT2H" } }))
            .unwrap();
        e.task_modify(&json!({ "ref": "2", "set": { "tracked": "PT10M" } }))
            .unwrap();
        // #3 stays untracked.

        let desc = e
            .task_list(&json!({ "sort": ["-tracked"], "fields": ["short_id"] }))
            .unwrap();
        assert_eq!(
            short_ids(&desc),
            [1, 2, 3],
            "-tracked: most-tracked first, the untracked task last"
        );
        let asc = e
            .task_list(&json!({ "sort": ["tracked"], "fields": ["short_id"] }))
            .unwrap();
        assert_eq!(
            short_ids(&asc),
            [2, 1, 3],
            "tracked: least-tracked first, the untracked task STILL last"
        );
    }

    /// #76.1: `fields: []` used to mean "restrict every row to nothing",
    /// returning `{}` per row, while OMITTING `fields` entirely meant no
    /// restriction — an empty list and no list are different requests in
    /// every other params object this engine reads, but here they answered
    /// oppositely. The schema says `fields` "restrict[s] each row to these
    /// fields"; an empty list names none, so it must behave exactly like
    /// omitting the param, not like a maximal restriction.
    #[test]
    fn task_list_empty_fields_is_no_restriction() {
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({ "title": "unrestricted" })).unwrap();

        let omitted = e.task_list(&json!({})).unwrap();
        let empty = e.task_list(&json!({ "fields": [] })).unwrap();
        assert_eq!(
            empty["tasks"], omitted["tasks"],
            "`fields: []` must return full rows, identically to omitting `fields`, \
             not `{{}}` per row"
        );
        assert!(
            empty["tasks"][0].get("title").is_some(),
            "an empty `fields` list must not strip every field: {empty}"
        );
    }

    /// The store [`a_projected_row_is_the_full_row_cut_to_its_fields`] reads:
    /// tags, a dependency, a live claim, a token measurement, an unrecognised
    /// status, and an estimate per task so `sort: ["estimate"]` (outside
    /// `LEAN_SORT_KEYS`, so the full read) orders them by short id.
    fn projection_store() -> Engine {
        let e = Engine::open_in_memory().unwrap();
        let first = e
            .task_add(
                &json!({ "title": "first", "tags": ["b", "a"], "due": "2030-01-02",
                              "priority": "H", "estimate": "PT1H" }),
            )
            .unwrap();
        e.task_add(&json!({ "title": "second", "estimate": "PT2H" }))
            .unwrap();
        e.task_add(&json!({ "title": "third", "estimate": "PT3H" }))
            .unwrap();
        e.dependency_add(&json!({ "ref": 2, "depends_on": first["id"] }))
            .unwrap();
        e.task_claim(&json!({ "ref": 1, "actor": "agent-1" }))
            .unwrap();
        e.token_add(&json!({
            "ref": 1,
            "source": crate::tokens::SOURCE_SELF_REPORT,
            "tool": "claude-code",
            "confidence": "medium",
            "input_tokens": 500,
            "output_tokens": 100,
        }))
        .unwrap();
        e.conn()
            .execute("UPDATE tasks SET status = 'zombie' WHERE short_id = 3", [])
            .unwrap();
        e
    }

    /// `task.list`'s rows with the values a run cannot repeat replaced by
    /// placeholders: the ids and the stamps the clock wrote.
    fn repeatable_rows(listed: &Value) -> Value {
        let mut rows = listed["tasks"].clone();
        for row in rows.as_array_mut().unwrap() {
            let row = row.as_object_mut().unwrap();
            for key in ["id", "created", "modified", "claim_expires"] {
                if let Some(v) = row.get_mut(key).filter(|v| v.is_string()) {
                    *v = json!(format!("<{key}>"));
                }
            }
        }
        rows
    }

    /// D275: a `fields` row is built key by key rather than cut out of the
    /// whole row. Every key, asked for alone and all together, on the lean
    /// read and on the full one, must give exactly the rows below — captured
    /// from the build before D275, when a projection was the whole row cut
    /// down — so drift shared by the whole row and the projection (a key on
    /// a row that should not carry it, a lost `null`) fails here too.
    #[test]
    fn a_projected_row_is_the_full_row_cut_to_its_fields() {
        let e = projection_store();
        let whole = json!([
            {
                "_rev": 2, "active_since": null, "blocked": false, "budget_tokens": null,
                "claim_expires": "<claim_expires>", "claimed_by": "agent-1", "completed": null,
                "created": "<created>", "depends_on": [], "due": "2030-01-02T00:00:00Z",
                "estimate": "PT1H", "id": "<id>", "modified": "<modified>", "priority": "H",
                "project": null, "recurrence": null, "remind": null, "scheduled": null,
                "short_id": 1, "status": "pending", "tags": ["a", "b"], "title": "first",
                "tokens": { "cache_creation_tokens": 0, "cache_read_tokens": 0,
                            "input_tokens": 500, "output_tokens": 100, "total_tokens": 0 },
                "tracked": "PT0S", "tracked_adjustment": "PT0S", "urgency": 6.0, "wait": null
            },
            {
                "_rev": 2, "active_since": null, "blocked": true, "budget_tokens": null,
                "claim_expires": null, "claimed_by": null, "completed": null,
                "created": "<created>", "depends_on": [1], "due": null, "estimate": "PT2H",
                "id": "<id>", "modified": "<modified>", "priority": null, "project": null,
                "recurrence": null, "remind": null, "scheduled": null, "short_id": 2,
                "status": "pending", "tags": [], "title": "second",
                "tokens": { "cache_creation_tokens": 0, "cache_read_tokens": 0,
                            "input_tokens": 0, "output_tokens": 0, "total_tokens": 0 },
                "tracked": "PT0S", "tracked_adjustment": "PT0S", "urgency": 0.0, "wait": null
            },
            {
                "_rev": 1, "active_since": null, "blocked": false, "budget_tokens": null,
                "claim_expires": null, "claimed_by": null, "completed": null,
                "created": "<created>", "depends_on": [], "due": null, "estimate": "PT3H",
                "id": "<id>", "modified": "<modified>", "priority": null, "project": null,
                "recurrence": null, "remind": null, "scheduled": null, "short_id": 3,
                "status": "zombie", "status_unrecognized": true, "tags": [], "title": "third",
                "tokens": { "cache_creation_tokens": 0, "cache_read_tokens": 0,
                            "input_tokens": 0, "output_tokens": 0, "total_tokens": 0 },
                "tracked": "PT0S", "tracked_adjustment": "PT0S", "urgency": 0.0, "wait": null
            }
        ]);
        let cut = |keys: &[&str]| -> Value {
            whole
                .as_array()
                .unwrap()
                .iter()
                .map(|row| {
                    Value::Object(
                        keys.iter()
                            .filter_map(|&k| row.get(k).map(|v| (k.to_string(), v.clone())))
                            .collect(),
                    )
                })
                .collect()
        };
        let all: Vec<&str> = TASK_FIELDS.iter().map(String::as_str).collect();
        // `short_id` is a lean sort key, `estimate` is not: one read each.
        for sort in ["short_id", "estimate"] {
            let list = |params: Value| {
                let mut params = params;
                params["sort"] = json!([sort]);
                repeatable_rows(&e.task_list(&params).unwrap())
            };
            assert_eq!(list(json!({ "fields": all })), whole, "sort {sort}");
            for key in &all {
                assert_eq!(
                    list(json!({ "fields": [key] })),
                    cut(&[key]),
                    "`fields: [{key}]`, sort {sort}"
                );
            }
            // The default row is the whole row without its two opt-in keys.
            let default: Vec<&str> = all
                .iter()
                .copied()
                .filter(|k| !["depends_on", "tokens"].contains(k))
                .collect();
            assert_eq!(list(json!({})), cut(&default), "default row, sort {sort}");
            // A tag filter still reads the tags a projection leaves out.
            assert_eq!(
                list(json!({ "filter": "+a", "fields": ["short_id"] })),
                json!([{ "short_id": 1 }]),
                "tag filter under a projection without tags, sort {sort}"
            );
        }
    }

    /// D275: a projection that does not name `tags` never reads them, on the
    /// lean read and on the full one. A tag stored as a blob cannot be read
    /// as text, so any read of it fails the call.
    #[test]
    fn a_projection_without_tags_never_reads_them() {
        let e = projection_store();
        e.conn()
            .execute("UPDATE tags SET name = x'ff' WHERE name = 'a'", [])
            .unwrap();
        for sort in ["short_id", "estimate"] {
            let listed = e
                .task_list(&json!({ "fields": ["short_id"], "sort": [sort] }))
                .unwrap_or_else(|err| panic!("sort {sort}: {err:?}"));
            assert_eq!(
                listed["tasks"],
                json!([{ "short_id": 1 }, { "short_id": 2 }, { "short_id": 3 }])
            );
            assert!(
                e.task_list(&json!({ "fields": ["tags"], "sort": [sort] }))
                    .is_err(),
                "sort {sort}: asking for `tags` must still read them"
            );
        }
    }

    /// A recurring task with neither `due` nor `scheduled` used to anchor its
    /// spawn on the raw completion `Timestamp` — nanosecond precision, drifting
    /// a little further every cycle, and truncated unreadably in the DUE
    /// column (audit #231.2: `2026-09-12T10:43:05.798165338Z`). Every other
    /// date the store produces is a clean midnight or clock minute; the spawn
    /// must land on the same kind of boundary — midnight UTC of the completion
    /// day, advanced by the rule — not on whatever instant `task.done` happened
    /// to run at.
    #[test]
    fn recurrence_with_no_due_spawns_on_a_clean_date_boundary() {
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({ "title": "rec", "recurrence": "every 3 days" }))
            .unwrap();
        let done = e.task_done(&json!({ "ref": 1 })).unwrap();
        let due = done["spawned"]["due"]
            .as_str()
            .expect("the spawn must carry a due");
        assert!(
            due.ends_with("T00:00:00Z"),
            "spawned due is not a clean midnight boundary: {due}"
        );
    }

    /// Finding #628 (D170): completing a recurring task spawned the next
    /// occurrence with FIELDS only — ledger #604 -> #625 lost its description
    /// and would have lost its acceptance criteria. The spawn carries the
    /// predecessor's oldest note verbatim, every check reset to open with no
    /// evidence, and `spawned_from`; its brief quotes what was delivered last
    /// time.
    #[test]
    fn a_recurrence_spawn_carries_the_description_the_checks_and_its_predecessor() {
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({ "title": "ledger", "recurrence": "every week" }))
            .unwrap();
        e.annotation_add(&json!({ "ref": 1, "body": "Reconcile the ledger.\n\nSee the sheet." }))
            .unwrap();
        e.check_add(&json!({ "ref": 1, "body": "totals match" }))
            .unwrap();
        e.check_add(&json!({ "ref": 1, "body": "sheet archived" }))
            .unwrap();
        e.annotation_add(&json!({ "ref": 1, "body": "Balanced to the cent.\n\nDetail." }))
            .unwrap();
        let first_check = e.task_get(&json!({ "ref": 1 })).unwrap()["checks"][0]["id"].clone();
        let done = e
            .task_done(&json!({
                "ref": 1, "checks_passed": [first_check], "evidence": "sheet v3"
            }))
            .unwrap();
        let spawn = done["spawned"]["short_id"].as_i64().unwrap();

        let got = e.task_get(&json!({ "ref": spawn })).unwrap();
        let prev = e.task_get(&json!({ "ref": 1 })).unwrap();
        let notes = got["annotations"].as_array().unwrap();
        assert_eq!(notes.len(), 1, "only the description is copied: {got}");
        assert_eq!(notes[0]["body"], prev["annotations"][0]["body"]);
        assert_ne!(
            notes[0]["id"], prev["annotations"][0]["id"],
            "a new note, new id"
        );
        let checks = got["checks"].as_array().unwrap();
        assert_eq!(checks.len(), 2, "every check is copied: {got}");
        for (copy, orig) in checks.iter().zip(prev["checks"].as_array().unwrap()) {
            assert_eq!(copy["body"], orig["body"]);
            assert_eq!(copy["state"], "open");
            assert_eq!(copy["evidence"], Value::Null);
            assert_ne!(copy["id"], orig["id"]);
        }
        assert_eq!(
            prev["checks"][0]["evidence"], "sheet v3",
            "the original is untouched"
        );
        assert_eq!(got["spawned_from"], json!(1));
        assert_eq!(
            prev["spawned_from"],
            Value::Null,
            "a first occurrence has none"
        );

        // Written after the completion, so it is not the pinned delivery
        // note (D165) and "Last time" must not quote it.
        e.annotation_add(&json!({ "ref": 1, "body": "an afterthought" }))
            .unwrap();
        let brief = e.task_brief(&json!({ "ref": spawn })).unwrap();
        assert_eq!(brief["last_time"]["short_id"], json!(1));
        assert_eq!(brief["last_time"]["delivered"], "Balanced to the cent.");
        let first = e.task_brief(&json!({ "ref": 1 })).unwrap();
        assert!(
            first.get("last_time").is_none(),
            "only a spawn has a last time"
        );

        // A store.export / store.import round trip keeps the link.
        let doc = e.store_export(&json!({})).unwrap();
        let row = doc["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["short_id"] == json!(spawn))
            .unwrap()
            .clone();
        assert_eq!(row["spawned_from"], prev["id"]);
        let fresh = Engine::open_in_memory().unwrap();
        fresh.store_import(&doc).unwrap();
        assert_eq!(
            fresh.task_get(&json!({ "ref": spawn })).unwrap()["spawned_from"],
            json!(1)
        );
    }

    /// A storage fault on the `short_id` read must SURFACE, not silently vanish
    /// a dependent from the `unblocked` list. The row provably exists — its id
    /// came from a JOIN in the same transaction — so the only thing an
    /// error-swallowing read can ever swallow is a genuine fault, shipped as a
    /// wrong list at `ok: true`. Same ruling as `ensure_tag_link`
    /// (storage.rs): `.optional()?`, not `.ok()` — only an absent row is
    /// absence.
    #[test]
    fn compute_unblocked_surfaces_a_storage_fault_instead_of_dropping_the_dependent() {
        let e = seeded();
        // Resolve the blocker through the front door; its response is the
        // healthy-store baseline the fault case is measured against.
        let done = e.task_done(&json!({ "ref": 1 })).unwrap();
        assert_eq!(done["unblocked"], json!([2]));
        let done_id: String = e
            .conn()
            .query_row("SELECT id FROM tasks WHERE short_id = 1", [], |r| r.get(0))
            .unwrap();

        // The injected fault: the one column the guarded read needs goes
        // missing while every other read in the function still works — the
        // dependents JOIN and the blocker COUNT touch t.id and t.status only.
        e.conn()
            .execute_batch("ALTER TABLE tasks RENAME COLUMN short_id TO short_id_gone")
            .unwrap();
        let tx = e.conn().unchecked_transaction().unwrap();
        assert!(
            Engine::compute_unblocked(&tx, &done_id).is_err(),
            "a fault must be an error, not an empty unblocked list"
        );
    }

    /// The loader classifies EVERY row at the caller's one instant. Unwritable
    /// while `map_task_row` read the wall clock per row: no test could stand
    /// on either side of a wait boundary, let alone both sides of one row.
    #[test]
    fn the_snapshot_loader_classifies_rows_at_the_callers_instant() {
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({ "title": "later", "wait": "2999-01-01" }))
            .unwrap();
        let at = |s: &str| s.parse::<Timestamp>().unwrap();

        let held = e
            .load_task_snapshots_for(SnapshotParts::FILTERS_ONLY, at("2998-12-01T00:00:00Z"))
            .unwrap();
        assert_eq!(held[0].task.status, Status::Backlog);

        let released = e
            .load_task_snapshots_for(SnapshotParts::FILTERS_ONLY, at("2999-06-01T00:00:00Z"))
            .unwrap();
        assert_eq!(released[0].task.status, Status::Pending);
    }

    /// `blocked` was derived from the BLOCKER's status alone, so a dependent
    /// that closes while its blocker is still open kept reporting
    /// `blocked: true` forever — on `task.get` and on every `task.list` row.
    /// Reproduces tasqx audit #158.
    #[test]
    fn completing_a_task_whose_blocker_is_still_open_clears_the_blocked_flag() {
        // D150 refuses this completion without `force`, which is the whole
        // point of that ruling — the state under test here is what the store
        // then says about the closed dependent.
        let e = seeded(); // #1 blocker (pending), #2 depends on #1
        let done = e.task_done(&json!({ "ref": 2, "force": true })).unwrap();
        assert_eq!(done["status"], json!("done"));

        let got = e.task_get(&json!({ "ref": 2 })).unwrap();
        assert_eq!(
            got["blocked"],
            json!(false),
            "a closed task must never report blocked, no matter its blocker's status"
        );

        // The same fact must hold on the bulk read every `list`/`@blocked`
        // filter is built on, not only on the single-task read.
        let listed = e.task_list(&json!({ "sort": ["short_id"] })).unwrap();
        let row2 = listed["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["short_id"] == json!(2))
            .unwrap();
        assert_eq!(row2["blocked"], json!(false));
    }

    /// `task.get`'s `depends_on` names what blocks a task; nothing named the
    /// reverse edge — what a task itself blocks — so the question "if I
    /// finish this, what starts moving?" had no answer before completion.
    /// Reproduces tasqx audit #159.
    #[test]
    fn task_get_carries_the_reverse_dependency_edge() {
        let e = seeded(); // #2 depends_on #1
        let blocker = e.task_get(&json!({ "ref": 1 })).unwrap();
        assert_eq!(blocker["blocks"], json!([2]));
        let dependent = e.task_get(&json!({ "ref": 2 })).unwrap();
        assert_eq!(dependent["blocks"], json!([]), "a leaf blocks nothing");
    }

    /// A backlog task refuses `done`/`start` with a message that stops at the
    /// transition table and names no way out — every other refusal in this
    /// tool names the verb that gets a caller unstuck (`undo`'s messages,
    /// `tasqx init {name}` for an unknown project). Reproduces tasqx audit
    /// #160: the message must name the field still holding a future date and
    /// the exact `--clear` command that releases the task.
    #[test]
    fn a_backlog_refusal_names_the_field_and_the_escape() {
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({ "title": "call the bank", "scheduled": "2999-12-01" }))
            .unwrap();

        let err = e.task_done(&json!({ "ref": 1 })).unwrap_err();
        assert!(
            err.message.contains("scheduled") && err.message.contains("2999-12-01"),
            "refusal must name the field and its date, got: {}",
            err.message
        );
        assert!(
            err.message.contains("--clear scheduled"),
            "refusal must name the exact escape, got: {}",
            err.message
        );

        let err = e.task_start(&json!({ "ref": 1 })).unwrap_err();
        assert!(
            err.message.contains("--clear scheduled"),
            "task.start's refusal must name the same escape, got: {}",
            err.message
        );
    }

    /// Both deferring fields, both named — clearing only one leaves the task
    /// in `backlog` and a message naming only `wait` would send the caller
    /// back into the same refusal.
    #[test]
    fn a_backlog_refusal_names_both_fields_when_both_defer_it() {
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({
            "title": "call the bank",
            "wait": "2999-06-01",
            "scheduled": "2999-12-01",
        }))
        .unwrap();

        let err = e.task_done(&json!({ "ref": 1 })).unwrap_err();
        assert!(
            err.message.contains("--clear wait") && err.message.contains("--clear scheduled"),
            "refusal must name both escapes, got: {}",
            err.message
        );
    }

    /// #13: the partial sort keeps exactly the window a full sort, then the
    /// offset and the limit, kept — at every width, including the edges.
    #[test]
    fn sort_window_keeps_the_window_a_full_sort_keeps() {
        for len in 0..12u64 {
            // A fixed shuffle with repeated primary keys, so the tiebreak
            // decides some places, as `compare_by`'s `short_id` does.
            let rows: Vec<(u64, u64)> = (0..len).map(|i| ((i * 7) % 5, (i * 11) % len)).collect();
            for offset in 0..14 {
                for limit in 0..14 {
                    let mut full = rows.clone();
                    full.sort();
                    full.drain(..offset.min(full.len()));
                    full.truncate(limit);
                    let mut window = rows.clone();
                    sort_window(&mut window, offset, limit, Ord::cmp);
                    assert_eq!(window, full, "len {len}, offset {offset}, limit {limit}");
                }
            }
        }
    }

    #[test]
    fn snapshot_parts_gate_the_optional_side_tables() {
        let e = seeded();

        // Filter-only: tasks + tags + blocked, three statements, and the gated
        // collections come back empty rather than half-populated. Three gates
        // exist (`depends_on`, `annotations`, `tokens`); the two seeded here
        // are the two asserted below.
        let (narrow, statements) = e
            .load_task_snapshots_counted_for(SnapshotParts::FILTERS_ONLY, crate::clock::now(), &[])
            .unwrap();
        assert_eq!(statements, SnapshotParts::FILTERS_ONLY.statement_count());
        assert_eq!(statements, 3);

        // #13: without the tag join, one statement fewer and no tags.
        let tagless = SnapshotParts::FILTERS_ONLY.without_tags();
        let (bare, statements) = e
            .load_task_snapshots_counted_for(tagless, crate::clock::now(), &[])
            .unwrap();
        assert_eq!(statements, tagless.statement_count());
        assert_eq!(statements, 2);
        assert!(bare.iter().all(|s| s.tags.is_empty()));
        assert_eq!(bare.iter().filter(|s| s.blocked).count(), 1);
        assert_eq!(narrow.len(), 2);
        assert!(narrow.iter().all(|s| s.depends_on.is_empty()));
        assert!(narrow.iter().all(|s| s.annotations.is_empty()));
        assert!(narrow.iter().all(|s| s.tags == ["shared"]));
        assert_eq!(narrow.iter().filter(|s| s.blocked).count(), 1);

        // Everything: all three gated statements run (hence
        // `SNAPSHOT_QUERY_COUNT`, not `3 + 2`) and the seeded rows arrive.
        let (full, statements) = e.load_task_snapshots_counted().unwrap();
        assert_eq!(statements, SNAPSHOT_QUERY_COUNT);
        assert_eq!(full.iter().filter(|s| !s.depends_on.is_empty()).count(), 1);
        assert_eq!(full.iter().filter(|s| !s.annotations.is_empty()).count(), 1);
        // Same `blocked` answer either way — the narrow load is a smaller read,
        // not a different one.
        assert_eq!(full.iter().filter(|s| s.blocked).count(), 1);
    }

    // ---- #141: wait/scheduled later than due -----------------------------

    /// #141: `wait`/`scheduled` set later than `due` hides a task past its own
    /// deadline — no default surface (`@working`, `next`, `pick`) will ever
    /// show a `backlog` task, so the deadline passes unseen. `task.add` must
    /// refuse the combination, not file it silently.
    #[test]
    fn add_refuses_wait_after_due() {
        let e = Engine::open_in_memory().unwrap();
        let err = e
            .task_add(&json!({
                "title": "conflict1",
                "due": "2026-07-16T00:00:00Z",
                "wait": "2026-12-01T00:00:00Z",
            }))
            .expect_err("wait after due must be refused");
        assert_eq!(err.code, ErrorCode::BadRequest);
        assert!(
            err.message.contains("wait") && err.message.contains("due"),
            "the message must name both fields: {}",
            err.message
        );
    }

    /// D34's rule ("a closed vocabulary names its accepted set") already held
    /// for `status:`, sort keys and `task.get`'s params. `task.add`'s
    /// `priority` was one of the three that did not: it named nothing an
    /// agent could retry against, unlike the CLI's own `--priority`, which
    /// already prints `[possible values: H, M, L]`.
    #[test]
    fn task_add_invalid_priority_names_the_accepted_set() {
        let e = Engine::open_in_memory().unwrap();
        let err = e
            .task_add(&json!({ "title": "x", "priority": "URGENT" }))
            .unwrap_err();
        assert!(
            err.message.contains('H') && err.message.contains('M') && err.message.contains('L'),
            "expected the accepted set (H, M, L) in the refusal, got {:?}",
            err.message
        );
    }

    /// The `scheduled` sibling of the same rule.
    #[test]
    fn add_refuses_scheduled_after_due() {
        let e = Engine::open_in_memory().unwrap();
        let err = e
            .task_add(&json!({
                "title": "conflict2",
                "due": "2026-07-16T00:00:00Z",
                "scheduled": "2026-12-01T00:00:00Z",
            }))
            .expect_err("scheduled after due must be refused");
        assert_eq!(err.code, ErrorCode::BadRequest);
    }

    /// `task.modify` must catch the same inversion when it is reached one
    /// field at a time: a `due` already in the past relative to an existing
    /// `wait` is exactly as hidden-past-deadline as setting both in one call.
    #[test]
    fn modify_refuses_a_due_that_lands_before_an_existing_wait() {
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({ "title": "x", "wait": "2026-12-01T00:00:00Z" }))
            .unwrap();
        let err = e
            .task_modify(&json!({ "ref": 1, "set": { "due": "2026-07-16T00:00:00Z" } }))
            .expect_err("a due before the existing wait must be refused");
        assert_eq!(err.code, ErrorCode::BadRequest);
    }

    /// Equal instants are not an inversion — `wait` releasing exactly at
    /// `due` still shows the task before it is overdue, not after.
    #[test]
    fn wait_equal_to_due_is_allowed() {
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({
            "title": "boundary",
            "due": "2026-07-16T00:00:00Z",
            "wait": "2026-07-16T00:00:00Z",
        }))
        .expect("wait == due must be allowed");
    }

    // ---- #142: an offset remind with no due ------------------------------

    /// #142: a `due`-anchored offset `remind` on a task with no `due` can
    /// never fire — `add -h` documents the offset as due-anchored, so the
    /// caller believes they are covered and are not. `task.add` must refuse
    /// rather than store a reminder pointing at nothing.
    #[test]
    fn add_refuses_an_offset_remind_with_no_due() {
        let e = Engine::open_in_memory().unwrap();
        let err = e
            .task_add(&json!({ "title": "case1", "remind": "-1h" }))
            .expect_err("an offset remind with no due must be refused");
        assert_eq!(err.code, ErrorCode::BadRequest);
        assert!(
            err.message.contains("due"),
            "the message must point at `due`: {}",
            err.message
        );
    }

    /// Same gap, the `task.modify` arm.
    #[test]
    fn task_modify_invalid_priority_names_the_accepted_set() {
        let e = seeded();
        let err = e
            .task_modify(&json!({ "ref": 1, "set": { "priority": "URGENT" } }))
            .unwrap_err();
        assert!(
            err.message.contains('H') && err.message.contains('M') && err.message.contains('L'),
            "expected the accepted set (H, M, L) in the refusal, got {:?}",
            err.message
        );
    }

    /// The documented working case must keep working: an offset remind WITH
    /// a due in the same call is exactly what the offset is for.
    #[test]
    fn add_allows_an_offset_remind_with_a_due() {
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({
            "title": "remind+due",
            "due": "2026-07-16T00:00:00Z",
            "remind": "-1h",
        }))
        .expect("an offset remind anchored to a same-call due must be allowed");
    }

    /// An ABSOLUTE remind needs no anchor at all — only the offset form is
    /// due-anchored, so a resolved instant must not be swept into the same
    /// refusal.
    #[test]
    fn add_allows_an_absolute_remind_with_no_due() {
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({ "title": "case2", "remind": "2026-07-20T09:00:00Z" }))
            .expect("an absolute remind needs no due");
    }

    /// `task.modify` must catch the same hazard reached the other way: adding
    /// an offset remind to a task that already has no `due`.
    #[test]
    fn modify_refuses_setting_an_offset_remind_when_due_is_absent() {
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({ "title": "no due" })).unwrap();
        let err = e
            .task_modify(&json!({ "ref": 1, "set": { "remind": "-30m" } }))
            .expect_err("setting an offset remind with no due must be refused");
        assert_eq!(err.code, ErrorCode::BadRequest);
    }

    /// And the mirror: clearing `due` out from under an existing offset
    /// remind leaves the same dangling symbolic offset.
    #[test]
    fn modify_refuses_clearing_due_while_an_offset_remind_remains() {
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({
            "title": "remind+due",
            "due": "2026-07-16T00:00:00Z",
            "remind": "-1h",
        }))
        .unwrap();
        let err = e
            .task_modify(&json!({ "ref": 1, "set": { "due": null } }))
            .expect_err("clearing due under a live offset remind must be refused");
        assert_eq!(err.code, ErrorCode::BadRequest);
    }

    /// Clearing `due` while ALSO clearing (or never having) `remind` is fine
    /// — the refusal is about the combination, not about clearing `due` at
    /// all.
    #[test]
    fn modify_allows_clearing_due_when_remind_is_cleared_too() {
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({
            "title": "remind+due",
            "due": "2026-07-16T00:00:00Z",
            "remind": "-1h",
        }))
        .unwrap();
        e.task_modify(&json!({ "ref": 1, "set": { "due": null, "remind": null } }))
            .expect("clearing both together must be allowed");
    }

    /// `task.modify`'s `set` map is a bare `object` in the MCP schema — the
    /// one closed vocabulary in this tool with no schema an agent can read
    /// ahead of the call — so the refusal is the caller's only source for the
    /// accepted keys.
    #[test]
    fn task_modify_unmodifiable_field_names_the_modifiable_set() {
        let e = seeded();
        let err = e
            .task_modify(&json!({ "ref": 1, "set": { "nosuchfield": "x" } }))
            .unwrap_err();
        assert!(
            err.message.contains("title") && err.message.contains("priority"),
            "expected the modifiable field list in the refusal, got {:?}",
            err.message
        );
    }

    /// `MODIFIABLE_FIELDS`' doc comment used to claim a test asserted it
    /// against the `match` arms below; no such test existed, so a name could
    /// be dropped from the list (or from the arms) with nothing to catch it.
    /// This is that test, for the direction it CAN check: every name in
    /// `MODIFIABLE_FIELDS` must actually be wired to an arm, i.e. sending it
    /// through `set` must never come back as `field not modifiable`. Removing
    /// a name from `MODIFIABLE_FIELDS` only shrinks what this loop iterates,
    /// so that mutation stays green — it does not exercise the guard. Watched
    /// red by renaming the `"estimate"` match arm below to `"estimate_typo"`
    /// while leaving `"estimate"` in `MODIFIABLE_FIELDS`: the arm no longer
    /// matched, `task_modify` fell through to the wildcard's `field not
    /// modifiable` error, and the assertion failed on it. Reverted and it
    /// passes.
    #[test]
    fn modifiable_fields_are_all_accepted() {
        let sample = |field: &str| -> Value {
            match field {
                "title" => json!("a new title"),
                "priority" => json!("M"),
                "project" => json!("some-project"),
                "due" => json!("today"),
                "scheduled" => json!("today"),
                "wait" => json!("today"),
                "estimate" => json!("1h"),
                "recurrence" => json!("every 1 days"),
                "remind" => json!("-1h"),
                "budget_tokens" => json!(1_000),
                "tracked" => json!("1h"),
                "status" => json!("cancelled"),
                other => panic!("no sample value wired for {other:?} — add one"),
            }
        };
        for field in Engine::MODIFIABLE_FIELDS {
            let e = seeded();
            let err = e
                .task_modify(&json!({ "ref": 1, "set": { (*field): sample(field) } }))
                .err();
            if let Some(err) = err {
                assert!(
                    !err.message.starts_with("field not modifiable"),
                    "field {field:?} is listed in MODIFIABLE_FIELDS but has no match arm: {}",
                    err.message
                );
            }
        }
    }

    /// A store file in its own temp directory, removed on drop: the brief
    /// tests that need a second connection holding the write lock.
    struct BusyStore(std::path::PathBuf);

    impl BusyStore {
        fn new(tag: &str) -> BusyStore {
            use std::sync::atomic::{AtomicUsize, Ordering};
            static N: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "tasqx-brief-{tag}-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            BusyStore(dir)
        }

        fn db(&self) -> String {
            self.0.join("tasks.db").to_string_lossy().into_owned()
        }
    }

    impl Drop for BusyStore {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn briefed_events(conn: &Connection, task_id: &str) -> i64 {
        conn.query_row(
            "SELECT COUNT(*) FROM events \
             WHERE entity = 'task' AND entity_id = ?1 AND op = 'briefed'",
            params![task_id],
            |r| r.get(0),
        )
        .unwrap()
    }

    /// Task #18: another connection holds the write lock. The brief is a
    /// read, so it answers at once and intact rather than waiting out the
    /// busy timeout for D227's record; the record it could not write is
    /// counted, and the connection's busy timeout is left as it was.
    #[test]
    fn a_held_write_lock_neither_stalls_nor_breaks_a_brief() {
        let s = BusyStore::new("held");
        let e = Engine::open(&s.db()).unwrap();
        e.task_add(&json!({ "title": "warm the engine" })).unwrap();
        e.task_add(&json!({ "title": "briefed under the lock" }))
            .unwrap();
        e.task_brief(&json!({ "ref": 1 })).unwrap();
        let id = e.resolve_ref_value(&json!(2)).unwrap().id;

        let holder = Connection::open(s.db()).unwrap();
        holder.execute_batch("BEGIN IMMEDIATE").unwrap();
        let started = std::time::Instant::now();
        let out = e
            .task_brief(&json!({ "ref": 2 }))
            .expect("the brief answers");
        let took = started.elapsed();
        assert!(
            took < std::time::Duration::from_millis(50),
            "the brief waited on the lock: {took:?}"
        );
        assert_eq!(out["task"], e.task_get(&json!({ "ref": 2 })).unwrap());
        assert_eq!(e.unrecorded_briefs(), 1, "the skipped record is counted");
        let timeout: i64 = e
            .conn
            .pragma_query_value(None, "busy_timeout", |r| r.get(0))
            .unwrap();
        assert_eq!(timeout, 3000, "the busy timeout is put back");
        holder.execute_batch("ROLLBACK").unwrap();
        assert_eq!(briefed_events(&e.conn, &id), 0, "nothing written under it");
    }

    /// The record a held lock skipped is written by the next one that gets
    /// through, so a long-lived engine (the daemon, an MCP server) still
    /// counts the task as briefed.
    #[test]
    fn a_skipped_brief_record_is_written_by_the_next_one_that_gets_through() {
        let s = BusyStore::new("retry");
        let e = Engine::open(&s.db()).unwrap();
        e.task_add(&json!({ "title": "briefed under the lock" }))
            .unwrap();
        e.task_add(&json!({ "title": "briefed after it" })).unwrap();
        let first = e.resolve_ref_value(&json!(1)).unwrap().id;
        let second = e.resolve_ref_value(&json!(2)).unwrap().id;

        let holder = Connection::open(s.db()).unwrap();
        holder.execute_batch("BEGIN IMMEDIATE").unwrap();
        e.task_brief(&json!({ "ref": 1 })).unwrap();
        holder.execute_batch("ROLLBACK").unwrap();
        assert_eq!(e.unrecorded_briefs(), 1);

        e.task_brief(&json!({ "ref": 2 })).unwrap();
        assert_eq!(e.unrecorded_briefs(), 0);
        assert_eq!(briefed_events(&e.conn, &first), 1);
        assert_eq!(briefed_events(&e.conn, &second), 1);
    }

    /// A queued record whose task is gone by the time a lock comes free (an
    /// undone add deletes the row) is dropped, not written as an orphan.
    #[test]
    fn a_queued_brief_record_for_a_task_since_deleted_writes_nothing() {
        let s = BusyStore::new("gone");
        let e = Engine::open(&s.db()).unwrap();
        e.task_add(&json!({ "title": "deleted after its brief" }))
            .unwrap();
        e.task_add(&json!({ "title": "briefed after it" })).unwrap();
        let gone = e.resolve_ref_value(&json!(1)).unwrap().id;

        let holder = Connection::open(s.db()).unwrap();
        holder.execute_batch("BEGIN IMMEDIATE").unwrap();
        e.task_brief(&json!({ "ref": 1 })).unwrap();
        holder
            .execute("DELETE FROM tasks WHERE id = ?1", params![gone])
            .unwrap();
        holder.execute_batch("COMMIT").unwrap();

        e.task_brief(&json!({ "ref": 2 })).unwrap();
        assert_eq!(e.unrecorded_briefs(), 0);
        assert_eq!(briefed_events(&e.conn, &gone), 0);
    }

    /// A read-only store refuses the record outright; the brief answers and
    /// the record is counted rather than dropped.
    #[test]
    fn a_read_only_store_counts_the_brief_it_could_not_record() {
        let s = BusyStore::new("ro");
        Engine::open(&s.db())
            .unwrap()
            .task_add(&json!({ "title": "a task" }))
            .unwrap();
        let r = Engine::open_read_only(&s.db()).unwrap();
        r.task_brief(&json!({ "ref": 1 }))
            .expect("the brief answers");
        assert_eq!(r.unrecorded_briefs(), 1);
    }

    /// Task #92: `@working`'s archive lookup and its scan read one snapshot.
    /// A second connection archives a project and adds a task the moment the
    /// lookup finishes. One snapshot shows either the project's task and not
    /// the new one (before both writes) or the new one and not the project's
    /// (after both). A lookup outside the read scope saw the first state and
    /// the scan the second, so the list carried both. The hook's outcome is
    /// kept, because rusqlite swallows a panic in a trace callback, and a
    /// second list proves the writes landed and the first snapshot ended.
    #[test]
    fn working_reads_its_archive_lookup_and_its_scan_from_one_snapshot() {
        use std::sync::{Arc, Mutex};
        let s = BusyStore::new("list-scope");
        let mut e = Engine::open(&s.db()).unwrap();
        e.project_create(&json!({ "name": "home" })).unwrap();
        e.project_create(&json!({ "name": "shelf" })).unwrap();
        e.task_add(&json!({ "title": "on the shelf", "project": "shelf" }))
            .unwrap();
        let outcome: Arc<Mutex<Option<Result<(), String>>>> = Arc::new(Mutex::new(None));
        let hook = Arc::clone(&outcome);
        let db = s.db();
        e.conn_mut()
            .trace_v2(
                rusqlite::trace::TraceEventCodes::SQLITE_TRACE_PROFILE,
                Some(move |ev: rusqlite::trace::TraceEvent<'_>| {
                    let rusqlite::trace::TraceEvent::Profile(stmt, _) = ev else {
                        return;
                    };
                    let mut slot = hook.lock().unwrap();
                    if !stmt.sql().contains("FROM projects WHERE archived = 1") || slot.is_some() {
                        return;
                    }
                    let write = || -> Result<(), String> {
                        let other = Engine::open(&db).map_err(|e| e.message)?;
                        other
                            .project_archive(&json!({ "name": "shelf" }))
                            .map_err(|e| e.message)?;
                        other
                            .task_add(&json!({ "title": "added later", "project": "home" }))
                            .map_err(|e| e.message)?;
                        Ok(())
                    };
                    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(write))
                        .unwrap_or_else(|_| Err("the writer panicked".into()));
                    *slot = Some(done);
                }),
            )
            .unwrap();
        let titles = |e: &Engine| -> Vec<String> {
            e.task_list(&json!({ "filter": "@working" })).unwrap()["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t["title"].as_str().unwrap().to_owned())
                .collect()
        };

        let first = titles(&e);
        let written = outcome.lock().unwrap().clone();
        assert_eq!(written, Some(Ok(())), "the second connection's writes");
        assert_eq!(first, ["on the shelf"], "one snapshot, before both writes");
        assert_eq!(
            titles(&e),
            ["added later"],
            "the next list sees both writes"
        );
    }
}
