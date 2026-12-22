//! What `list` and `next` say about active tasks without progress (D359).

use jiff::Timestamp;
use serde_json::Value;
use tasqx_core::engine::task::{stalled_of, SHELL_HOLDER};
use tasqx_core::markdown::{stalled_line, StalledWords};

use crate::render::{prose, san};
use crate::theme::Ctx;

/// Whether every shell passes `name` on as it is: letters, digits and a few
/// signs. The first is a letter or digit, because a name that begins with `-`
/// is a flag, with `@` a PowerShell splat and with `/` a path to Git Bash.
fn is_plain(name: &str) -> bool {
    name.starts_with(char::is_alphanumeric)
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || "._:@/-".contains(c))
}

/// The commands, for `caller` at a terminal: a named one passes its name on.
fn commands(caller: &str) -> StalledWords {
    let holder = match caller {
        SHELL_HOLDER => String::new(),
        named if is_plain(named) => format!(" --holder {named}"),
        _ => " --holder <your name>".to_string(),
    };
    StalledWords {
        all: "`tasqx list @stalled`",
        own: format!(
            "Finish with `tasqx done <ref>{holder}`, stop with `tasqx stop <ref>{holder}`, \
             or go on and say so with `tasqx annotate <ref> <text>`."
        ),
        loose: "Ask whoever started it whether the work has stopped before you finish or stop it.",
        rev: false,
    }
}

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
pub(crate) fn stalled_note(ctx: &Ctx, stalled: &Value, now: Timestamp, caller: &str) -> String {
    let line = san(&stalled_line(stalled, now, &commands(caller)));
    format!("\n{}", prose(ctx, Some("warn"), &line, ""))
}

/// [`stalled_note`] for the rows of a `task.list` answer as `caller` reads them;
/// empty when none is stalled.
pub(crate) fn stalled_footer(ctx: &Ctx, listed: &Value, now: Timestamp, caller: &str) -> String {
    let rows = listed["tasks"].as_array().map_or(&[][..], Vec::as_slice);
    stalled_of(rows, caller).map_or_else(String::new, |s| stalled_note(ctx, &s, now, caller))
}

#[cfg(test)]
mod tests;
