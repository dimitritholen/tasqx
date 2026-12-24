//! What this engine says about itself and its store.

use super::*;

/// Whether `sync.automatic` turns it on or off (D380). Nothing that only looks
/// like a boolean passes.
pub(crate) fn switch_asked(p: &Value) -> Result<bool, ApiError> {
    let on = opt_bool(p, "on").ok().flatten();
    on.ok_or_else(|| ApiError::bad_request("`on` must be true or false"))
}

impl Engine {
    /// Capabilities, including the current default project (gap fix A1) and
    /// the store this engine is answering from (D74).
    ///
    /// `store` is read off the live connection rather than re-resolved from
    /// flags or environment, which is what makes it truthful on every branch:
    /// in-process it names the caller's own file, and through a daemon it
    /// names the daemon's file — the one answer D47 established no client
    /// could compute for itself. Null only for an in-memory store, which has
    /// no path to name. `store_id` names the store itself (D336).
    pub fn capabilities(&self) -> Result<Value, ApiError> {
        let mut v = crate::dispatch::capabilities();
        v["default_project"] = match self.default_project()? {
            Some(name) => Value::String(name),
            None => Value::Null,
        };
        v["store"] = match self.conn.path() {
            Some(p) if !p.is_empty() => Value::String(p.to_string()),
            _ => Value::Null,
        };
        // D336: which store this is, also where it has no path or shares one
        // with a store it was imported from. Null while no open since it was
        // introduced could write: the file was read-only or a writer held it.
        v["store_id"] =
            get_config(&self.conn, storage::STORE_ID_KEY)?.map_or(Value::Null, Value::String);
        Ok(v)
    }

    /// [`DAEMON_METHODS`](crate::dispatch::DAEMON_METHODS) where no daemon
    /// answers them (D379).
    pub(crate) fn sync_needs_the_daemon(&self) -> Result<Value, ApiError> {
        Err(ApiError::bad_request(
            "a running `tasqx daemon` answers this method. Without one, `tasqx sync` syncs, \
             `tasqx sync --status` says how it stands, and `tasqx config set sync.automatic \
             true` turns automatic sync on",
        ))
    }

    /// `sync.automatic` where no daemon answers it: that comes before what
    /// was wrong with the `on` it got.
    pub(crate) fn sync_automatic(&self, p: &Value) -> Result<Value, ApiError> {
        self.sync_needs_the_daemon()
            .and_then(|_| switch_asked(p).map(Value::Bool))
    }

    /// The path of the store this engine writes to, or `None` for an
    /// in-memory one. The same answer `capabilities` publishes as `store`,
    /// exposed for callers that need it before any dispatch — the daemon's
    /// startup line, and its idle-retirement marker (D74).
    pub fn store_path(&self) -> Option<String> {
        self.conn
            .path()
            .filter(|p| !p.is_empty())
            .map(str::to_string)
    }

    /// Whether this store has ever held a task, at all — every status, every
    /// project, no filter applied.
    ///
    /// This is the signal `task.list`, `report.summary` and `project.list`
    /// need to tell a genuinely empty store from a filter (or window) that
    /// matched nothing: those two look identical from an empty result alone,
    /// and only this count can tell them apart (#233). A store whose one task
    /// is done or cancelled is not "empty" in this sense — D24's scope rules
    /// belong to the report, not to onboarding — so this counts every row
    /// unconditionally rather than reusing any filtered read.
    pub(crate) fn store_is_empty(&self) -> Result<bool, ApiError> {
        let n: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM tasks", [], |r| r.get(0))?;
        Ok(n == 0)
    }
}
