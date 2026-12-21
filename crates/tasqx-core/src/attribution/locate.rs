//! A transcript found by the task's own start or done call (D188), and the
//! neighbours that share it.

use std::collections::HashSet;
use std::path::PathBuf;

use jiff::Timestamp;

use super::correlation::canonical_path;
use super::{locate_candidates, Parser};
use crate::tokens;

#[cfg(test)]
mod tests;

/// One candidate located neighbour for a task, carried alongside its
/// `PendingAttribution` by `pending_with_sessions` and
/// `compute_attribution_sessions` rather than as a field on it (#815: an
/// additive field would have been a `tasqx-core` API break outside a minor
/// bump). Every OTHER correlated task whose window overlaps this one but
/// which shares no known source with it (so it is not in
/// `PendingAttribution::foreign_windows`). Filled only for
/// a task D188 location could reach (Claude Code, no explicit path): once
/// this task's transcript is located, a neighbour whose own call is recorded
/// in the same file — or whose explicit path IS that file — shares it, and
/// its window contests exactly like a D50 foreign window. Enough to ask
/// `tokens::claude_code::contains_task_call` whether its own call sits in a
/// located file, and its window to contest with if so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocatedNeighbour {
    /// The neighbour's `#n`, one of the two spellings a call can name.
    pub short_id: i64,
    /// The neighbour's store id, the other spelling.
    pub task_id: String,
    /// The neighbour's `(window_start, window_end)`.
    pub window: (String, String),
    /// The neighbour's explicit transcript path, canonicalized, when it had one.
    pub canon_path: Option<PathBuf>,
}

/// The foreign windows for a task whose samples come from the `located`
/// files: its own D50 foreign windows plus every located neighbour that
/// shares one of those files — by explicit path, or by its own call recorded
/// in it (D188 treats the located file as the task's sample source).
///
/// Takes the two raw pieces (`foreign_windows`, `located_neighbours`) rather
/// than a whole `PendingAttribution`, so `locate_backfill`'s one-shot
/// repair path (#817) — which builds neither, only a `WindowScan` — can share
/// this exact contest with the live tick instead of re-implementing it.
pub(super) fn foreign_windows_with_located(
    foreign_windows: &[(String, String)],
    located_neighbours: &[LocatedNeighbour],
    located: &[PathBuf],
) -> Vec<(String, String)> {
    let canon: HashSet<PathBuf> = located.iter().map(|f| canonical_path(f)).collect();
    let mut out = foreign_windows.to_vec();
    out.extend(
        located_neighbours
            .iter()
            .filter(|n| {
                n.canon_path.as_ref().is_some_and(|c| canon.contains(c))
                    || located.iter().any(|f| {
                        tokens::claude_code::contains_task_call(
                            f,
                            &n.short_id.to_string(),
                            &n.task_id,
                            &n.window.0,
                            &n.window.1,
                        )
                    })
            })
            .map(|n| n.window.clone()),
    );
    out
}

/// D188: locate the session file(s) whose OWN records hold the tool_use that
/// started or completed this task, rather than guessing from time-window
/// overlap. Only Claude Code carries the evidence this needs today
/// (`tokens::claude_code::contains_task_call`); every other parser answers
/// empty and the caller falls back to `discover_samples`.
///
/// Candidates come from [`locate_candidates`], NOT `discover_candidates`'s
/// newest-256 cap: the #817 backfill re-attributes tasks completed days or
/// weeks ago, and a recency cap sorted on today's mtimes would push last
/// week's session out before `contains_task_call` ever got to read it. The
/// bound here is `mtime >= window_start` instead — a file that recorded the
/// call could not have been written before the task's own window began — and
/// [`tokens::claude_code::contains_task_call`]'s own timestamp-vs-window slack
/// check is what actually decides the match, not how new the file is.
///
/// A session's samples are its main file plus every `subagents/*.jsonl`
/// beside it ([`tokens::claude_code::session_files`]) — each counted once: a
/// subagent file is excluded from the candidate list itself (never treated as
/// a session of its own), and is only ever read as part of the main file it
/// belongs to. If the task's start and done calls landed in different session
/// files (a `/clear` between them), both files' samples are used.
pub(super) fn locate_transcripts_by_task_call(
    parser: Parser,
    short_id: &str,
    uuid: &str,
    window_start: &str,
    window_end: &str,
) -> Vec<PathBuf> {
    if parser != Parser::ClaudeCode {
        return Vec::new();
    }
    let Ok(since) = window_start.parse::<Timestamp>() else {
        return Vec::new();
    };
    let mains: Vec<PathBuf> = locate_candidates(&parser.default_roots(), since)
        .into_iter()
        .filter(|p| {
            tokens::claude_code::contains_task_call(p, short_id, uuid, window_start, window_end)
        })
        .collect();

    let mut files = Vec::new();
    let mut seen = HashSet::new();
    for main in mains {
        for f in tokens::claude_code::session_files(&main) {
            if seen.insert(f.clone()) {
                files.push(f);
            }
        }
    }
    files
}
