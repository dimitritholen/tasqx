//! What `redo` did again.

use jiff::Timestamp;
use serde_json::Value;

use crate::render::echo::card::{draw, outcome, Card};
use crate::render::echo::fact::Fact;
use crate::render::echo::fit::Give;
use crate::render::echo::undone::verb_of;
use crate::render::{change, s, san, ShortIds};
use crate::theme::Ctx;

/// One change that `tasqx redo` made again, in the words `tasqx history` has for
/// it.
pub fn redone(ctx: &Ctx, event: &Value, task: &Value, ids: &ShortIds, now: Timestamp) -> String {
    // An undone `add` is on the task as cancelled, and comes back as a `reopen`.
    let op = match s(event, "op").as_str() {
        "reopen" => "add".to_string(),
        op => op.to_string(),
    };
    let said = format!("redid {}", san(verb_of(&op)));
    let mut card = Card::new(task, outcome(ctx, &said));
    let words = change(ctx, &s(event, "op"), &event["payload"], ids, now);
    if !words.is_empty() {
        card.detail.push((Fact::detail(ctx, &words), Give::Cut));
    }
    draw(ctx, card, now)
}

/// The last line of `tasqx redo`: it happened now, as a step of its own (D394).
pub fn redone_step(result: &Value) -> String {
    format!(
        "Step {} is done again, now, as step {}. `tasqx undo` takes it back.\n",
        result["redone"], result["step"]
    )
}
