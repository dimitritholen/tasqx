//! The bounded walk over a tool's default roots, for a task that named no
//! transcript.

use std::path::{Path, PathBuf};

use jiff::Timestamp;

use super::Parser;
use crate::tokens::UsageSample;

#[cfg(test)]
mod tests;

/// Upper bound on transcript files inspected during discovery (no
/// `transcript_path`). Discovery is best-effort and low-confidence; this keeps a
/// pathological session directory from turning one tick into a long scan while
/// the engine lock is *not* held.
const MAX_DISCOVERY_FILES: usize = 256;

/// How deep the discovery walk recurses into a tool's roots. Real layouts are
/// shallow (`<root>/<project>/<file>.jsonl`, `<root>/YYYY/MM/DD/<file>.jsonl`);
/// a bound stops a symlink loop or a surprise deep tree from wedging a tick.
const MAX_DISCOVERY_DEPTH: usize = 6;

/// Best-effort discovery when no `transcript_path` was supplied: scan the tool's
/// default roots, bounded, and aggregate every readable file's samples. When
/// session ids are known, Claude Code and Codex read only the transcripts one
/// of them names (filename or line `sessionId`, `session_meta.id`), the one
/// anchor discovery has (D247 (b)); Gemini and Copilot carry none.
///
/// `widen` lets a Claude Code scan whose session ids name NO transcript read
/// the whole window, as it did before D247: a client may pass its own id,
/// not Claude Code's. A D247 fallback session passes false, since several of
/// them widened would each count the same window. Codex never widens.
pub(super) fn discover_samples(parser: Parser, sessions: &[&str], widen: bool) -> Vec<UsageSample> {
    let files = discover_candidates(&parser.default_roots(), MAX_DISCOVERY_FILES);
    let narrows = matches!(parser, Parser::ClaudeCode | Parser::Codex) && !sessions.is_empty();
    let matched: Vec<bool> = files
        .iter()
        .map(|f| narrows && sessions.iter().any(|sid| parser.session_matches(f, sid)))
        .collect();
    let scoped = narrows && (parser == Parser::Codex || !widen || matched.iter().any(|&m| m));
    let mut out = Vec::new();
    for (file, matched) in files.iter().zip(matched) {
        // Known-but-different session, or unreadable: skip it.
        if scoped && !matched {
            continue;
        }
        if let Ok(mut samples) = parser.samples_from_file(file) {
            out.append(&mut samples);
        }
    }
    out
}

/// Whether `path` sits directly under a `subagents/` directory — the shape
/// `tokens::claude_code::session_files` already reaches from its own main
/// file, so a candidate here must not be treated as a session of its own.
fn is_subagent_file(path: &Path) -> bool {
    path.parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        == Some("subagents")
}

/// Collect candidate transcript files under `roots`, newest first, capped at
/// `max`. Newest-first because a just-completed task's transcript is almost
/// always among the most recently written files, so the cap rarely bites.
fn discover_candidates(roots: &[PathBuf], max: usize) -> Vec<PathBuf> {
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    for root in roots {
        walk(root, 0, MAX_DISCOVERY_FILES * 8, &|_, _| true, &mut found);
    }
    found.sort_by_key(|(mtime, _)| std::cmp::Reverse(*mtime));
    found.truncate(max);
    found.into_iter().map(|(_, p)| p).collect()
}

/// Safety cap on [`locate_candidates`]: counts only ELIGIBLE files (main
/// sessions written at or after the window start), so ineligible noise can
/// never crowd a real session out. Set far above any real day's session
/// count; it exists only so a pathological tree cannot stall a tick.
const MAX_LOCATE_FILES: usize = 100_000;

/// Every main `*.jsonl` under `roots` whose mtime is at or after `since` —
/// `locate_transcripts_by_task_call`'s candidate set, deliberately NOT
/// capped by recency the way [`discover_candidates`] is (see that function's
/// doc). The subagent and mtime filters run INSIDE the walk, so only
/// eligible files count toward [`MAX_LOCATE_FILES`]: a real `~/.claude` with
/// thousands of old or subagent files must not drop a session by read order.
pub(crate) fn locate_candidates(roots: &[PathBuf], since: Timestamp) -> Vec<PathBuf> {
    let eligible = |p: &Path, mtime: std::time::SystemTime| {
        !is_subagent_file(p) && Timestamp::try_from(mtime).is_ok_and(|t| t >= since)
    };
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    for root in roots {
        walk(root, 0, MAX_LOCATE_FILES, &eligible, &mut found);
    }
    found.into_iter().map(|(_, p)| p).collect()
}

/// Recursive directory walk collecting the `*.jsonl` files `keep` accepts,
/// with their mtime. Bounded in depth and in `cap` kept files so a huge or
/// looping tree cannot stall a tick.
fn walk(
    dir: &Path,
    depth: usize,
    cap: usize,
    keep: &dyn Fn(&Path, std::time::SystemTime) -> bool,
    out: &mut Vec<(std::time::SystemTime, PathBuf)>,
) {
    if depth > MAX_DISCOVERY_DEPTH || out.len() >= cap {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            walk(&path, depth + 1, cap, keep, out);
        } else if ft.is_file() && path.extension().is_some_and(|e| e == "jsonl") {
            let mtime = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            if keep(&path, mtime) {
                out.push((mtime, path));
            }
        }
        if out.len() >= cap {
            return;
        }
    }
}
