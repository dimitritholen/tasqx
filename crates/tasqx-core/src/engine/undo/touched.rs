//! What a change wrote, so that `undo` finds the later change in its way.

use super::change::Change;
use super::*;
use crate::engine::field_merge::group_of;

/// What one event wrote. `whole` is the task with all there is on it, also for
/// an op this build does not know.
struct Touched {
    whole: bool,
    parts: Vec<String>,
}

/// Whether taking `change` back would take `later` along or overwrite it.
pub(super) fn goes_with(change: &Change, later: &Change) -> bool {
    // The next occurrence that a completion made goes away with all it has.
    if change
        .spawn
        .as_ref()
        .is_some_and(|next| next.entity_id == later.entity_id)
    {
        return !touched(later).parts.is_empty() || touched(later).whole;
    }
    // The undo of an `add` cancels the task and so loses nothing on it (D392).
    // `revert_add` looks at what others did with it.
    if change.op == "add" {
        // A count is in nobody else's way, but whoever sent it worked on this.
        let counted = later.op == "token.add";
        let theirs = touched(later);
        let wrote = theirs.whole || !theirs.parts.is_empty() || counted;
        return wrote && change.entity_id == later.entity_id && change.actor == later.actor;
    }
    collide(change, later)
}

/// Whether the two wrote the same. An `add` that is done again only opens its
/// task (D394).
pub(super) fn collide(change: &Change, later: &Change) -> bool {
    let (mine, theirs) = (touched(change), touched(later));
    if theirs.whole || mine.whole {
        return change.entity_id == later.entity_id;
    }
    mine.parts.iter().any(|part| theirs.parts.contains(part))
}

/// A note can move to another task and its id is unique, so its part does not
/// name the task. Every other part does. The columns go by the groups of a
/// merge (D189): `due` and `wait` are checked against each other.
fn touched(change: &Change) -> Touched {
    let payload = &change.payload;
    let on_task = |part: &str| format!("{} {part}", change.entity_id);
    let parts = match change.op.as_str() {
        "add" => vec![on_task("status")],
        "start" | "reopen" | "accept" | "claim" | "takeover" => vec![on_task("status")],
        "done" if payload["checks_before"].is_array() => {
            vec![on_task("status"), on_task("time"), on_task("checks")]
        }
        "stop" | "cancel" | "done" => vec![on_task("status"), on_task("time")],
        "adjust_tracked" => vec![on_task("time")],
        "modify" => columns(payload).map(on_task).collect(),
        "tag.add" | "tag.remove" => {
            let tags = payload["added"].as_array().or(payload["tags"].as_array());
            let tags = tags.into_iter().flatten().filter_map(Value::as_str);
            tags.map(|tag| on_task(&format!("tag {tag}"))).collect()
        }
        "dependency.add" | "dependency.remove" => {
            let to = payload["depends_on"].as_str().unwrap_or("");
            vec![on_task(&format!("edge {to}"))]
        }
        "annotation.add" | "annotation.update" | "annotation.move" | "annotation.remove" => {
            vec![format!("note {}", payload["id"].as_str().unwrap_or(""))]
        }
        "check.add" | "check.set" | "check.remove" => vec![on_task("checks")],
        "token.correct" | "token.remove" => vec![on_task("tokens")],
        "renew" | "release" | "token.add" | "tokens.attributed" | "reminded" => vec![],
        _ => {
            return Touched {
                whole: true,
                parts: vec![],
            }
        }
    };
    Touched {
        whole: false,
        parts,
    }
}

/// The groups of the columns a `modify` wrote. Tracked time is in none, because a
/// merge adds it up.
fn columns(payload: &Value) -> impl Iterator<Item = &'static str> + '_ {
    let set = payload["before"].as_object().or(payload.as_object());
    let names = set.into_iter().flat_map(|set| set.keys());
    names.map(|name| group_of(name).unwrap_or("time"))
}
