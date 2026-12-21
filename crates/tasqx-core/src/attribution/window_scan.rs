//! Every correlated task's window, and which other tasks contest it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::correlation::{canonical_path, shares_sample_source, DoneInfo};
use super::done_scan::correlated_done_scan;
use super::window::parse_window;
use super::LocatedNeighbour;
use crate::engine::Engine;
use crate::error::ApiError;

#[cfg(test)]
mod tests;

/// The correlated-window map: every task with a correlated `done` event, its
/// `[window_start, window_end]`, and which OTHER tasks share its sample
/// source. ONE builder, shared by the live pending build
/// (`pending_with_sessions`) and the D50 Decision 3 recompute
/// (`Engine::token_recompute`), so the migration can never disagree with the
/// live tick about what a window is or who contests it.
pub(crate) struct WindowScan {
    pub(super) correlated: HashMap<String, DoneInfo>,
    /// Earliest `start` instant per correlated task.
    pub(super) starts: HashMap<String, String>,
    /// task_id -> (short_id, created) — `created` is the window-start fallback.
    pub(super) meta: HashMap<String, (i64, String)>,
    /// Every correlated task's `(task_id, window_start, window_end)`, sorted
    /// for stable foreign-window order.
    pub(super) windows: Vec<(String, String, String)>,
}

impl WindowScan {
    /// The full scan. `pending_with_sessions` runs the two halves itself so
    /// it can return early on an all-attributed store; everyone else takes
    /// this one door.
    pub(crate) fn build(engine: &Engine) -> Result<Self, ApiError> {
        Self::finish(engine, correlated_done_scan(engine)?)
    }

    /// The second half: canonicalize paths and assemble the windows for an
    /// already-scanned correlated map.
    pub(super) fn finish(
        engine: &Engine,
        mut correlated: HashMap<String, DoneInfo>,
    ) -> Result<Self, ApiError> {
        let conn = engine.conn();

        // 2b. Canonicalize each DISTINCT transcript path string once (a stat per
        //     path, memoized — never per pair), so `shares_sample_source` compares
        //     file identity instead of spelling.
        {
            let mut canon_memo: HashMap<String, PathBuf> = HashMap::new();
            for info in correlated.values_mut() {
                if let Some(tp) = &info.transcript_path {
                    let canon = canon_memo
                        .entry(tp.clone())
                        .or_insert_with(|| canonical_path(Path::new(tp)));
                    info.canon_path = Some(canon.clone());
                }
            }
        }

        // 3. Earliest `start` instant per correlated task (window start) — attributed
        //    neighbours included, their windows are needed as foreign. First by rowid
        //    wins, so a start/stop/start task uses the beginning of its first interval.
        let mut starts: HashMap<String, String> = HashMap::new();
        {
            let mut stmt = conn.prepare(
                "SELECT entity_id, payload, ts FROM events WHERE op = 'start' ORDER BY rowid",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?;
            for r in rows {
                let (task_id, payload, ts) = r?;
                if !correlated.contains_key(&task_id) {
                    continue;
                }
                let started = payload
                    .as_deref()
                    .and_then(|p| serde_json::from_str::<Value>(p).ok())
                    .and_then(|v| {
                        v.get("interval_started")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                    })
                    .unwrap_or(ts);
                starts.entry(task_id).or_insert(started);
            }
        }
        for (task_id, info) in &correlated {
            if let Some(started) = &info.fallback_start {
                starts.insert(task_id.clone(), started.clone());
            }
        }

        // 4. short_id + created for the window-start fallback. One query, mapped.
        let mut meta: HashMap<String, (i64, String)> = HashMap::new();
        {
            let mut stmt = conn.prepare("SELECT id, short_id, created FROM tasks")?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?;
            for r in rows {
                let (id, short_id, created) = r?;
                if correlated.contains_key(&id) {
                    meta.insert(id, (short_id, created));
                }
            }
        }

        // 5. Every correlated task's window, pending or not, sorted for stable
        //    foreign_windows order: `(task_id, window_start, window_end)`.
        let mut windows: Vec<(String, String, String)> = correlated
            .keys()
            .filter_map(|task_id| {
                let (_, created) = meta.get(task_id)?;
                let window_start = starts.get(task_id).unwrap_or(created).clone();
                let window_end = correlated[task_id].completed.clone();
                Some((task_id.clone(), window_start, window_end))
            })
            .collect();
        windows.sort();

        Ok(WindowScan {
            correlated,
            starts,
            meta,
            windows,
        })
    }

    /// The `(window_start, window_end)` of one correlated task; `None` when
    /// the task has no correlated `done` (or, degenerately, no task row).
    pub(crate) fn window_for(&self, task_id: &str) -> Option<(&str, &str)> {
        self.windows
            .iter()
            .find(|(id, _, _)| id == task_id)
            .map(|(_, ws, we)| (ws.as_str(), we.as_str()))
    }

    /// The `client` a correlated task's `done` named, when it named one and
    /// the task is correlated at all. `token_recompute`'s `locate` candidate
    /// set (#817) needs this to pre-filter to a client `locate_backfill` can
    /// actually act on (Claude Code only, today) WITHOUT reaching into
    /// `DoneInfo`'s other private fields from outside this module.
    pub(crate) fn client_for(&self, task_id: &str) -> Option<&str> {
        self.correlated.get(task_id)?.client.as_deref()
    }

    /// Whether a correlated task's `done` carried an EXPLICIT
    /// `transcript_path` (non-empty). `classify_task`'s D188 parity guard
    /// (#817) needs this to tell a `locate`d row — HIGH confidence, no
    /// explicit path, the call itself is the only anchor — apart from a HIGH
    /// row `recompute_measurement` could still re-verify against a named
    /// file (an explicit path whose file later vanished must still downgrade,
    /// not be left alone).
    /// Whether the task's `done` fell back to its starts' session ids (D247):
    /// those ids are its sample source, so `tokens.recompute` never locates it.
    pub(crate) fn falls_back_to_sessions(&self, task_id: &str) -> bool {
        self.correlated
            .get(task_id)
            .is_some_and(|info| !info.fallback_sessions.is_empty())
    }

    /// The windows of every OTHER task that read `session_id`, its own or as
    /// a fallback: what contests one D247 fallback session's samples.
    pub(super) fn session_windows_for(
        &self,
        task_id: &str,
        session_id: &str,
    ) -> Vec<(String, String)> {
        self.windows
            .iter()
            .filter(|(other_id, _, _)| {
                let other = &self.correlated[other_id];
                other_id != task_id
                    && (other.session_id.as_deref() == Some(session_id)
                        || other
                            .fallback_sessions
                            .iter()
                            .any(|(sid, _)| sid == session_id))
            })
            .map(|(_, ws, we)| (ws.clone(), we.clone()))
            .collect()
    }

    pub(crate) fn has_explicit_transcript_path(&self, task_id: &str) -> bool {
        self.correlated
            .get(task_id)
            .and_then(|info| info.transcript_path.as_deref())
            .is_some_and(|s| !s.is_empty())
    }

    /// The windows of every OTHER task drawing samples from the same
    /// transcript or session — contested-sample refusal needs them all,
    /// attributed neighbours included (D50).
    pub(crate) fn foreign_windows_for(&self, task_id: &str) -> Vec<(String, String)> {
        let Some(info) = self.correlated.get(task_id) else {
            return Vec::new();
        };
        self.windows
            .iter()
            .filter(|(other_id, _, _)| {
                other_id != task_id && shares_sample_source(info, &self.correlated[other_id])
            })
            .map(|(_, ws, we)| (ws.clone(), we.clone()))
            .collect()
    }
}

impl WindowScan {
    /// The [`LocatedNeighbour`] set `pending_with_sessions` carries
    /// alongside `task_id`'s `PendingAttribution`: every other correlated
    /// task whose window overlaps its own and that
    /// [`foreign_windows_for`](Self::foreign_windows_for) did not already
    /// return. An unparseable window overlaps nothing, as an unparseable
    /// foreign window contests nothing.
    pub(super) fn located_neighbours_for(&self, task_id: &str) -> Vec<LocatedNeighbour> {
        let Some(info) = self.correlated.get(task_id) else {
            return Vec::new();
        };
        let Some((ws, we)) = self
            .window_for(task_id)
            .and_then(|(ws, we)| parse_window(ws, we))
        else {
            return Vec::new();
        };
        self.windows
            .iter()
            .filter(|(other_id, os, oe)| {
                other_id != task_id
                    && !shares_sample_source(info, &self.correlated[other_id])
                    // D247: a fallback task's call in another agent's
                    // transcript is a plain `tasqx done` run from there, not
                    // evidence that it read that agent's samples.
                    && self.correlated[other_id].fallback_sessions.is_empty()
                    && parse_window(os, oe).is_some_and(|(os, oe)| os <= we && oe >= ws)
            })
            .filter_map(|(other_id, os, oe)| {
                let (short_id, _) = self.meta.get(other_id)?;
                Some(LocatedNeighbour {
                    short_id: *short_id,
                    task_id: other_id.clone(),
                    window: (os.clone(), oe.clone()),
                    canon_path: self.correlated[other_id].canon_path.clone(),
                })
            })
            .collect()
    }
}
