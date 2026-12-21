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
pub(super) fn clock_named(
    conn: &rusqlite::Connection,
    task_id: &str,
) -> Result<Option<String>, ApiError> {
    let start = latest_start(conn, task_id)?;
    let field = |k: &str| start.as_ref().and_then(|v| payload_field(v, k));
    Ok(field("holder").or_else(|| field("actor")))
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
