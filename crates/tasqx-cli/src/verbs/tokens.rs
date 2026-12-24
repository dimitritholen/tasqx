//! `tasqx tokens`.

use serde_json::{json, Value};

use crate::backend::Backend;
use crate::command::TokensAction;
use crate::theme::Ctx;
use crate::{render, CmdOutcome};

/// `tasqx tokens recompute [--apply]` (DESIGN.md §12-D50, Decision 3).
///
/// The polarity flip happens here and nowhere else: the CLI speaks opt-in
/// destruction (`--apply`) while the engine speaks opt-out safety
/// (`dry_run`, defaulting true). Sending `dry_run` explicitly rather than
/// omitting it keeps this command's behaviour pinned to its own flag instead
/// of to whatever default a future engine revision ships.
pub(crate) fn run_tokens(be: &mut Backend, ctx: &Ctx, action: &TokensAction) -> CmdOutcome {
    match action {
        TokensAction::Recompute { apply } => {
            let result = be.call("tokens.recompute", &json!({ "dry_run": !apply }))?;
            let text = render::tokens_recompute(ctx, &result);
            Ok((result, text))
        }
        TokensAction::Add { .. } => add_count(be, action),
    }
}

/// `tasqx tokens add` (D167): a count that arrives after completion, without a
/// hand-built `tasqx api` envelope. A person typing a number is a self-report,
/// so it is stored as one, at the grade `task.done` gives the same claim.
fn add_count(be: &mut Backend, action: &TokensAction) -> CmdOutcome {
    let TokensAction::Add {
        r#ref,
        total,
        input,
        output,
        cache_read,
        cache_creation,
        tool,
        model,
        correct,
        holder,
    } = action
    else {
        unreachable!("the caller matched `Add`");
    };
    let mut params = json!({
        "ref": r#ref,
        "tool": tool,
        "source": tasqx_core::tokens::SOURCE_SELF_REPORT,
        "confidence": tasqx_core::tokens::CONFIDENCE_MEDIUM,
    });
    for (key, value) in [
        ("total_tokens", total.map(Value::from)),
        ("input_tokens", input.map(Value::from)),
        ("output_tokens", output.map(Value::from)),
        ("cache_read_tokens", cache_read.map(Value::from)),
        ("cache_creation_tokens", cache_creation.map(Value::from)),
        ("model", model.clone().map(Value::from)),
        ("actor", holder.clone().map(Value::from)),
        ("correct", correct.then_some(json!(true))),
    ] {
        if let Some(v) = value {
            params[key] = v;
        }
    }
    let result = be.call("token.add", &params)?;
    let text = render::token_added(&result);
    Ok((result, text))
}
