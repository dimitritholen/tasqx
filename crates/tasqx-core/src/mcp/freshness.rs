//! The session's one memory-freshness sweep (D180, D314) and the line that
//! reports it.

use serde_json::{json, Value};

use super::McpServer;
use crate::engine::Engine;

/// D314: how long the sweep waits for another writer's lock, set on the
/// session's own connection for that one call. A sweep that cannot get the
/// lock in time is skipped and tried again at the next call.
const SWEEP_LOCK_WAIT: std::time::Duration = std::time::Duration::from_millis(250);

impl McpServer<'_> {
    /// The session's one freshness sweep (D180) first, then `self`, for a
    /// call that reads memory (D314). It runs on the session's own engine,
    /// so it can write only what that engine may, with its lock wait cut to
    /// [`SWEEP_LOCK_WAIT`]. Busy, it is skipped and tried again at the next
    /// call; any other outcome settles it, and its line is kept for the
    /// `session` prompt (D306).
    pub(super) fn swept_first(&self) -> &Self {
        if self.initialized.get() && !self.swept.get() {
            if !self.scope.allows_write() {
                self.swept.set(true);
                return self;
            }
            let result = self
                .engine
                .memory_refresh_waiting_at_most(&json!({}), SWEEP_LOCK_WAIT);
            if matches!(&result, Err(e) if e.code == crate::ErrorCode::Conflict) {
                crate::log::line(
                    "mcp",
                    "memory refresh skipped: the store is busy; retrying at the next call",
                );
            } else {
                self.swept.set(true);
                *self.refresh_line.borrow_mut() = refresh_line(result, false);
            }
        }
        self
    }

    /// Runs the memory-freshness sweep (D180, #789) so a session opens on
    /// docs that match the working tree, with no watcher and no daemon job —
    /// the moment freshness matters is the moment a session starts. `None`
    /// under a read-only scope (it may not write the re-read docs), when
    /// nothing was refreshed or missing, or when the sweep itself errors —
    /// the session must never fail on its account, so a failure is logged
    /// and otherwise treated as nothing to report. Of the missing docs only
    /// those whose origin folder exists here count (D255); `memory.refresh`
    /// itself still lists all of them.
    pub fn memory_refresh_line(&self) -> Option<String> {
        self.memory_refresh_line_dry(false)
    }

    /// [`Self::memory_refresh_line`] with the sweep optionally dry: the same
    /// line, but a diagnostic (`tasqx mcp instructions`, D253) writes nothing.
    pub fn memory_refresh_line_dry(&self, dry_run: bool) -> Option<String> {
        if !self.scope.allows_write() {
            return None;
        }
        refresh_line_of(self.engine, dry_run)
    }
}

/// The freshness line for one sweep over `engine` (D180), `None` when it
/// refreshed and missed nothing or failed. D314: a free function so the sweep
/// thread can run it on its own connection.
fn refresh_line_of(engine: &Engine, dry_run: bool) -> Option<String> {
    refresh_line(
        engine.memory_refresh(&json!({ "dry_run": dry_run })),
        dry_run,
    )
}

/// How many of the missing files are gone from a folder that exists here. A
/// doc whose origin folder is absent came from another machine (D201, D255).
fn missing_here(result: &Value) -> usize {
    result["missing"].as_array().map_or(0, |docs| {
        docs.iter()
            .filter(|d| {
                d["origin_path"]
                    .as_str()
                    .and_then(|p| std::path::Path::new(p).parent())
                    .is_some_and(std::path::Path::is_dir)
            })
            .count()
    })
}

/// How many files had no text, and how many docs changed while the files were
/// read (D370).
fn not_taken(result: &Value) -> (usize, usize) {
    let failed = result["failed"].as_array().map_or(&[][..], Vec::as_slice);
    let empty = |doc: &&Value| doc["reason"] == crate::memory_doc::NO_TEXT;
    let empties = failed.iter().filter(empty).count();
    (empties, failed.len() - empties)
}

/// The freshness line (D180) a `memory.refresh` outcome makes; an error is
/// logged and makes none. `dry_run` says whether the sweep was one, which the
/// line's wording follows.
pub fn refresh_line(
    result: Result<Value, crate::error::ApiError>,
    dry_run: bool,
) -> Option<String> {
    let result = match result {
        Ok(r) => r,
        Err(e) => {
            crate::log::line("mcp", &format!("memory refresh failed: {e}"));
            return None;
        }
    };
    let refreshed = result["refreshed"].as_array().map_or(0, Vec::len);
    let missing = missing_here(&result);
    let (empty, overtaken) = not_taken(&result);
    if refreshed == 0 && missing == 0 && empty + overtaken == 0 {
        return None;
    }
    let mut parts = Vec::new();
    if refreshed > 0 {
        let verb = if dry_run {
            "would be refreshed"
        } else {
            "refreshed"
        };
        parts.push(format!("{refreshed} doc(s) {verb} from disk"));
    }
    if missing > 0 {
        parts.push(format!(
            "{missing} source file(s) missing (tasqx memory import --refresh lists them)"
        ));
    }
    if empty > 0 {
        parts.push(format!(
            "{empty} source file(s) without text, their docs kept as they were (tasqx memory \
             import --refresh lists them)"
        ));
    }
    if overtaken > 0 {
        parts.push(format!(
            "{overtaken} doc(s) changed during the refresh and were left as they are"
        ));
    }
    Some(format!("memory: {}.", parts.join(", ")))
}
