//! Who a call is, and whose clock a running task is on (D236).

use super::*;

/// D236: the claim holder a call naming no `actor` is — the shell. One
/// spelling for every comparison and every surface that names it.
pub const SHELL_HOLDER: &str = "user";

/// D236: the ONE resolver of who a call is, as a claim holder: `holder`
/// (the CLI's `--holder` on `start`), else D140's `actor`, else
/// [`SHELL_HOLDER`]. Every claim decision — start, claim, release, stop, done,
/// cancel, modify, next, and a list or pick choosing work — goes through it.
pub(super) fn identity(holder: Option<&str>, actor: Option<&str>) -> String {
    holder.or(actor).unwrap_or(SHELL_HOLDER).to_string()
}

/// [`identity`] for a call that takes `actor` and no `holder`.
pub(super) fn claim_holder(p: &Value) -> Result<String, ApiError> {
    Ok(identity(None, opt_str_nonempty(p, "actor")?.as_deref()))
}

/// The `start` event a clock is read from.
struct StartEvent {
    payload: Value,
    /// Whether it began the interval that runs now. If not, it is only the last
    /// start the log holds.
    runs: bool,
}

impl StartEvent {
    /// The identity the start recorded (`holder`), else its `actor` (a start
    /// older than the field); `None` for an anonymous one, the shell's.
    fn named(&self) -> Option<String> {
        payload_field(&self.payload, "holder").or_else(|| payload_field(&self.payload, "actor"))
    }
}

/// The start of a task's running interval: the one whose `interval_started` is
/// the task's `active_since`, compared as instants, because an import inserts
/// events in the order of its document and keeps their text. When none is, as
/// after an import without history, the start that was inserted last.
fn latest_start(
    conn: &rusqlite::Connection,
    task_id: &str,
) -> Result<Option<StartEvent>, ApiError> {
    let since: Option<String> = conn
        .query_row(
            "SELECT active_since FROM tasks WHERE id = ?1",
            params![task_id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let since = since.as_deref().and_then(parse_ts);
    let mut stmt = conn.prepare_cached(
        "SELECT payload, ts FROM events WHERE entity_id = ?1 AND op = 'start' \
         ORDER BY rowid DESC",
    )?;
    let mut rows = stmt.query(params![task_id])?;
    let mut last = None;
    while let Some(row) = rows.next()? {
        let payload = serde_json::from_str(&row.get::<_, String>(0)?).unwrap_or(Value::Null);
        let began = payload_field(&payload, "interval_started").map_or_else(|| row.get(1), Ok)?;
        let runs = since.is_some() && parse_ts(&began) == since;
        let start = StartEvent { payload, runs };
        if runs {
            return Ok(Some(start));
        }
        last.get_or_insert(start);
    }
    Ok(last)
}

/// Who a running task's clock names (D236), by [`latest_start`]; `None` for an
/// anonymous start, the shell's.
pub(super) fn clock_named(
    conn: &rusqlite::Connection,
    task_id: &str,
) -> Result<Option<String>, ApiError> {
    Ok(latest_start(conn, task_id)?.and_then(|start| start.named()))
}

/// Who can be shown to have started the running interval (D359), the shell by
/// its own name; `None` when the log does not hold that start.
pub(super) fn shown_starter(
    conn: &rusqlite::Connection,
    task_id: &str,
) -> Result<Option<String>, ApiError> {
    let start = latest_start(conn, task_id)?.filter(|start| start.runs);
    Ok(start.map(|start| start.named().unwrap_or_else(|| SHELL_HOLDER.to_string())))
}

/// Whose clock a running task is (D236): [`clock_named`], else the shell.
/// Claims, the auto-stop and `undo` all read it.
pub(crate) fn clock_owner(conn: &rusqlite::Connection, task_id: &str) -> Result<String, ApiError> {
    Ok(clock_named(conn, task_id)?.unwrap_or_else(|| SHELL_HOLDER.to_string()))
}

impl Engine {
    /// Whose clock a running task is (D236): see [`clock_owner`].
    pub(super) fn clock_holder_of(&self, task_id: &str) -> Result<String, ApiError> {
        clock_owner(&self.conn, task_id)
    }
}

/// One string field out of an event payload.
///
/// A function taking the key as a parameter rather than a literal
/// `.get("actor")` chain: D32's guard bans that shape across the engine because
/// it cannot tell an absent value from a wrong-typed one.
fn payload_field(payload: &Value, key: &str) -> Option<String> {
    payload.get(key).and_then(Value::as_str).map(str::to_string)
}
