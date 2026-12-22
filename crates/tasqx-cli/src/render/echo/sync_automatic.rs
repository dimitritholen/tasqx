//! What `tasqx sync --status` says of automatic sync (D366).

use jiff::Timestamp;
use serde_json::Value;

use crate::render::echo::card::outcome;
use crate::render::echo::fact::Fact;
use crate::render::echo::project::{note_line, record};
use crate::render::echo::sync::{came_in, remote_stands};
use crate::render::{day_ago, field_ts, san_multiline};
use crate::theme::Ctx;

/// A line for on or off, and one for each thing there is to do. Nothing for a
/// store that is not set up: there is nothing to turn on yet.
pub fn sync_automatic(ctx: &Ctx, result: &Value, now: Timestamp) -> String {
    let standing = &result["automatic"];
    if result["set_up"] != true || !standing.is_object() {
        return String::new();
    }
    let mut facts = vec![outcome(ctx, "automatic")];
    if standing["on"] != true {
        facts.push(Fact::role(ctx, "card.label", "off"));
        let how = "tasqx config set sync.automatic true turns it on";
        facts.push(Fact::detail(ctx, how));
        return record(ctx, None, facts, Vec::new());
    }
    facts.push(Fact::new("on", "on"));
    facts.extend(last_one(ctx, &standing["last"], now));
    let mut out = record(ctx, None, facts, Vec::new());
    if standing["daemon"] != true {
        let start = "It runs only while `tasqx daemon` does, and no daemon answered this command. \
                     Start `tasqx daemon` and leave it running.";
        out.push_str(&note_line(ctx, start));
    }
    out + &failure(ctx, &standing["failed"], now)
}

/// When the last one that went well was, and what it did.
fn last_one(ctx: &Ctx, last: &Value, now: Timestamp) -> Vec<Fact> {
    let Some(at) = field_ts(last, "at") else {
        return vec![Fact::role(ctx, "card.label", "has not synced yet")];
    };
    let did = &last["did"];
    let mut facts = vec![Fact::role(
        ctx,
        "card.label",
        &format!("last ran {}", moment_ago(at, now)),
    )];
    facts.extend(came_in(ctx, did));
    facts.push(remote_stands(ctx, did));
    facts
}

/// Why it does not go well, since when, and whose turn it is.
fn failure(ctx: &Ctx, failed: &Value, now: Timestamp) -> String {
    let Some(message) = failed["message"].as_str() else {
        return String::new();
    };
    let since = field_ts(failed, "since").map(|at| moment_ago(at, now));
    let since = since.unwrap_or_else(|| "a while ago".to_string());
    let failed_so = match failed["tries"].as_u64() {
        None | Some(1) => format!("It failed {since}"),
        Some(tries) => format!("{tries} tries failed, the first {since}"),
    };
    let next = match failed["for_a_person"] == true {
        true => "It waits for you to solve this. `tasqx sync` tries again at once.",
        false => "It tries again by itself. `tasqx sync` tries at once.",
    };
    let message = message.strip_prefix("sync: ").unwrap_or(message);
    let why = san_multiline(&format!("{failed_so}: {message}"));
    note_line(ctx, &why) + &note_line(ctx, next)
}

/// A moment of today by how long ago it was, and an earlier one as its day. A
/// clock that was put back since makes it now.
fn moment_ago(at: Timestamp, now: Timestamp) -> String {
    match (now.as_second() - at.as_second()) / 60 {
        minutes if minutes < 1 => "just now".to_string(),
        minutes if minutes < 60 => format!("{minutes} min ago"),
        minutes if minutes < 24 * 60 => format!("{} h ago", minutes / 60),
        _ => day_ago(at, now),
    }
}

#[cfg(test)]
mod tests;
