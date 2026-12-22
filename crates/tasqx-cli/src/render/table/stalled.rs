//! What `list` and `next` say about active tasks without progress (D359).

use jiff::Timestamp;
use serde_json::Value;
use tasqx_core::engine::task::stalled_of;
use tasqx_core::markdown::{stalled_line, StalledWords};

use crate::render::{prose, san};
use crate::theme::Ctx;

/// The commands, for a person at a terminal.
const COMMANDS: StalledWords = StalledWords {
    all: "`tasqx list @stalled`",
    act: "Finish with `tasqx done <ref>`, stop with `tasqx stop <ref>`, \
          or go on and say so with `tasqx annotate <ref> <text>`.",
};

/// The rail glyph of a task without progress: the running mark, hollow.
pub(crate) fn stalled_glyph(unicode: bool) -> &'static str {
    if unicode {
        "▷"
    } else {
        "~"
    }
}

/// The note for a `stalled` object, set off from what is above it by a blank
/// line.
pub(crate) fn stalled_note(ctx: &Ctx, stalled: &Value, now: Timestamp) -> String {
    let line = san(&stalled_line(stalled, now, &COMMANDS));
    format!("\n{}", prose(ctx, Some("warn"), &line, ""))
}

/// [`stalled_note`] for the rows of a `task.list` answer as `caller` reads them;
/// empty when none is stalled.
pub(crate) fn stalled_footer(ctx: &Ctx, listed: &Value, now: Timestamp, caller: &str) -> String {
    let rows = listed["tasks"].as_array().map_or(&[][..], Vec::as_slice);
    stalled_of(rows, caller).map_or_else(String::new, |s| stalled_note(ctx, &s, now))
}

#[cfg(test)]
mod tests;
