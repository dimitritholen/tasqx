//! The terminals and the task the echo tests draw with.

use jiff::Timestamp;
use serde_json::{json, Value};

use crate::theme;
use crate::theme::{Caps, Ctx};

pub(super) fn now() -> Timestamp {
    "2026-09-11T12:00:00Z".parse().unwrap()
}

/// A terminal with Unicode and no escapes, so widths are plain widths.
pub(super) fn unicode(cols: usize) -> Ctx {
    Ctx::new(
        theme::default_theme(),
        Caps {
            depth: theme::ColorDepth::None,
            ansi: false,
            unicode: true,
        },
    )
    .with_cols(cols)
}

/// NO_COLOR on a terminal: escapes, but bold is the only one left.
pub(super) fn no_color(cols: usize) -> Ctx {
    Ctx::new(
        theme::default_theme(),
        Caps {
            depth: theme::ColorDepth::None,
            ansi: true,
            unicode: true,
        },
    )
    .with_cols(cols)
}

pub(super) fn plain(cols: usize) -> Ctx {
    Ctx::new(theme::default_theme(), Caps::PLAIN).with_cols(cols)
}

pub(super) fn task() -> Value {
    json!({
        "short_id": 50, "title": "Fix token refresh race on Android",
        "status": "pending", "priority": "H", "urgency": 17.2,
        "project": "mobile", "due": "2026-09-12T17:00:00Z", "estimate": "PT4H",
        "tags": ["bug", "urgent"], "_rev": 3, "blocked": false,
        "unmet_blockers": [],
    })
}

pub(super) fn set(pairs: &[(&str, Value)]) -> serde_json::Map<String, Value> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect()
}

/// Every stretch of bold on a painted line.
pub(super) fn bold_runs(line: &str) -> Vec<String> {
    let mut runs = Vec::new();
    let mut rest = line;
    while let Some(i) = rest.find("\u{1b}[1") {
        let after = &rest[i..];
        let start = after.find('m').unwrap() + 1;
        let end = after[start..]
            .find('\u{1b}')
            .map_or(after.len(), |e| start + e);
        runs.push(after[start..end].to_string());
        rest = &after[end..];
    }
    runs
}
