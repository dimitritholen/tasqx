//! What a `done` event says about where its samples are, and when two of them
//! draw from the same source.

use std::path::{Path, PathBuf};

/// The correlation facts carried by one `done` event, extracted tolerantly.
pub(super) struct DoneInfo {
    pub(super) completed: String,
    pub(super) client: Option<String>,
    pub(super) transcript_path: Option<String>,
    pub(super) session_id: Option<String>,
    /// D247: the distinct session ids on the task's starts since its previous
    /// `done`, filled only when this `done` carried no correlation of its own
    /// (a plain `tasqx done` after `tasqx work`). Empty otherwise.
    /// Each as `(session_id, client)`, the client of the latest start that
    /// named that session.
    pub(super) fallback_sessions: Vec<(String, Option<String>)>,
    /// D247: the first of those sessions' starts. A fallback window begins
    /// here, not at the task's first start: an earlier completion banked what
    /// came before it, and only Claude Code samples carry an id to refuse it by.
    pub(super) fallback_start: Option<String>,
    pub(super) self_reported: bool,
    /// True when a `tokens.attributed` marker already sits past this task's
    /// latest correlated `done`: the task is no longer pending, but its window
    /// still contests samples on a shared source, so it is retained in the scan
    /// as a foreign window rather than dropped.
    pub(super) attributed: bool,
    /// [`transcript_path`](Self::transcript_path) canonicalized (filesystem
    /// identity when the file exists, lexical normalization when it does not),
    /// filled in one memoized pass after the done-event scan. Sharing a sample
    /// source is a question about the FILE, so `dir/t.jsonl` and
    /// `dir/./t.jsonl` — or a symlink spelling — must compare equal; a string
    /// comparison of the raw path let two spellings of one file bank the same
    /// spend twice.
    pub(super) canon_path: Option<PathBuf>,
    /// True for an entry synthesized from a currently-ACTIVE task's open
    /// interval rather than a `done` event (#207). Such an entry has no real
    /// completion — [`completed`](Self::completed) holds the scan's own `now`,
    /// standing in for "not over yet" — and exists *only* to make the task's
    /// still-running window visible to `WindowScan::foreign_windows_for`.
    /// `pending_with_sessions` skips these: there is no `done` to attribute,
    /// and a window with no known end is exactly the case D50's contest rule
    /// must see, not one it can resolve.
    pub(super) open: bool,
}

/// Whether two completions draw their samples from the same source: the same
/// transcript FILE (canonicalized paths, so two spellings of one file match),
/// or an equal non-null `session_id`. Two `None`s are NOT a match — an absent
/// key identifies nothing.
pub(super) fn shares_sample_source(a: &DoneInfo, b: &DoneInfo) -> bool {
    let sessions = |d: &DoneInfo| {
        d.session_id
            .clone()
            .into_iter()
            .chain(d.fallback_sessions.iter().map(|(sid, _)| sid.clone()))
            .collect::<Vec<_>>()
    };
    let theirs = sessions(b);
    (a.canon_path.is_some() && a.canon_path == b.canon_path)
        || sessions(a).iter().any(|s| theirs.contains(s))
}

/// One path string's identity for [`shares_sample_source`]:
/// `std::fs::canonicalize` when the file exists (resolves symlinks and dot
/// segments against the real filesystem), falling back to a purely lexical
/// normalization when it does not — a transcript that has not been flushed yet
/// must still contest its own other spellings.
pub(super) fn canonical_path(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| lexical_normalize(p))
}

/// Resolve `.` and `..` segments without touching the filesystem. `..` pops a
/// preceding normal component; at a root it is dropped (`/..` is `/`), and in
/// a relative path with nothing left to pop it is kept, so distinct locations
/// stay distinct.
fn lexical_normalize(p: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                let popped =
                    matches!(out.components().next_back(), Some(Component::Normal(_))) && out.pop();
                if !popped && !out.has_root() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}
