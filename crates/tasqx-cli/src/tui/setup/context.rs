//! What the focused item does when it is installed: effect, access, target.

use super::app::Row;
use super::body::INDENT;
use crate::render::{self, truncate, wrap_words};
use crate::setup::Status;

/// One part of what the context band says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Part {
    /// What Enter does with the item as it is checked now.
    Effect,
    /// The same, when that is losing what the user has there, or when
    /// something there is wrong.
    Loud,
    Access,
    Target,
}

/// What the item under the cursor does, grants and writes, wrapped to the
/// room beside it: the consequence next to the choice, before anything is
/// written (task #79).
pub(super) fn context(r: &Row, ticked: bool, width: usize, unicode: bool) -> Vec<(Part, String)> {
    let tool = r.item.tool;
    let label = tool.label;
    let mcp = r.item.skill.is_none();
    let effect = match (&r.status, ticked, mcp) {
        (Status::Unreadable(_), ..) => {
            format!("{label}'s config cannot be read, so setup leaves it alone.")
        }
        (Status::NotInstalled, false, _) => "Not checked: Enter leaves it out.".to_string(),
        (Status::NotInstalled, true, true) => {
            format!("Enter registers the MCP server with {label}.")
        }
        (Status::NotInstalled, true, false) => format!("Enter adds this skill to {label}."),
        (Status::Installed | Status::Current, ..) => {
            "Already in place: Enter changes nothing.".to_string()
        }
        (Status::Differs, false, true) => {
            "Not checked: your own tasqx registration stays.".to_string()
        }
        (Status::Differs, false, false) => {
            "Not checked: your SKILL.md stays, an older copy or your edit.".to_string()
        }
        (Status::Differs, true, true) => {
            "Enter replaces your tasqx registration, which runs something else.".to_string()
        }
        (Status::Differs, true, false) => {
            "Enter overwrites your SKILL.md, an older copy or your edit. No backup.".to_string()
        }
    };
    let access = if mcp {
        // What is not checked, and not there yet, grants nothing: say `if`.
        let lead = match r.status {
            Status::Unreadable(_) => "If registered, write access to every project:",
            Status::Installed => "Write access to every project:",
            _ if ticked => "Write access to every project:",
            _ => "If checked, write access to every project:",
        };
        format!("{lead} {label} can add, change and delete tasks, notes and memory.")
    } else {
        format!(
            "Grants no access: a guide {label} reads on {}.",
            if r.item.base == "retro" {
                "a session's lessons"
            } else {
                "tracking work in tasqx"
            }
        )
    };
    // A cell stays free at the right edge.
    let room = width.saturating_sub(INDENT + 1).max(1);
    let part = match (&r.status, ticked) {
        (Status::Differs, true) | (Status::Unreadable(_), _) => Part::Loud,
        _ => Part::Effect,
    };
    let mut out = Vec::new();
    for (part, text) in [(part, effect), (Part::Access, access)] {
        for line in wrap_words(&text, room) {
            out.push((part, truncate(&line, room, unicode)));
        }
    }
    // A path is not wrapped: its end is what tells it from its siblings. What
    // goes with it follows on the same line where both fit.
    let (lead, tail) = match (&r.status, mcp) {
        (Status::Unreadable(_), _) => ("Fix", ", then run setup again.".to_string()),
        (_, true) => ("Goes to", format!(", through `{} mcp add`.", tool.bin)),
        (_, false) => ("Goes to", String::new()),
    };
    let one = format!("{lead} {}{tail}", r.target);
    if render::width(&one) <= room {
        out.push((Part::Target, one));
    } else {
        let left = room.saturating_sub(render::width(lead) + 1);
        let path = render::tail_fit(&r.target, left, unicode);
        out.push((Part::Target, format!("{lead} {path}")));
        if !tail.is_empty() {
            let tail = truncate(tail.trim_start_matches(", "), room, unicode);
            out.push((Part::Target, tail));
        }
    }
    out
}
