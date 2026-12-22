//! The verbs that print one task: show, brief, next and why.

use serde_json::{json, Value};
use tasqx_core::engine::task::SHELL_HOLDER;
use tasqx_core::markdown::{Borders, CardOpts, DetailOpts};

use crate::backend::Backend;
use crate::theme::Ctx;
use crate::verbs::echo::read_back;
use crate::{render, CmdOutcome};

pub(crate) fn run_show(
    be: &mut Backend,
    ctx: &Ctx,
    r#ref: String,
    card: bool,
    ascii: bool,
) -> CmdOutcome {
    let result = be.call("task.get", &json!({ "ref": r#ref }))?;
    let text = if card {
        tasqx_core::markdown::task_card(&result, &card_opts(ctx, ascii))
    } else {
        render::task_detail(ctx, &result, crate::clock::now())
    };
    Ok((result, text))
}

/// [`CardOpts`] for `--card`/`--ascii` (D146): borders never follow
/// `ctx.caps.unicode` — the card is a document, not a screen, and
/// `tasqx show 42 --card | pbcopy` is the main use, where a pipe makes caps
/// `PLAIN`. `--ascii` is the explicit fallback instead.
fn card_opts(ctx: &Ctx, ascii: bool) -> CardOpts {
    CardOpts {
        detail: DetailOpts {
            time: ctx.time_format,
            now: crate::clock::now(),
        },
        borders: if ascii {
            Borders::Ascii
        } else {
            Borders::Unicode
        },
    }
}

/// `tasqx brief <ref>` (D136) — the task, what its prerequisites concluded,
/// and memory under a query derived from the task itself.
pub(crate) fn run_brief(
    be: &mut Backend,
    ctx: &Ctx,
    r#ref: String,
    memory_limit: Option<u64>,
    card: bool,
    ascii: bool,
) -> CmdOutcome {
    let mut params = json!({ "ref": r#ref });
    if let Some(n) = memory_limit {
        params["memory_limit"] = json!(n);
    }
    let result = be.call("task.brief", &params)?;
    let text = if card {
        tasqx_core::markdown::task_brief_card(&result, &card_opts(ctx, ascii))
    } else {
        render::task_brief(ctx, &result, crate::clock::now())
    };
    Ok((result, text))
}

/// `tasqx next [filter…]` — the "what now" button, optionally scoped.
///
/// Unlike `list`/`pick`, the caller's filter does not REPLACE `@working`; it is
/// ANDed onto it. `next`'s whole value is skipping blocked and backlog work, and
/// a caller who narrows to one project still wants that: `tasqx next
/// project:fin-9695` must not resurrect a blocked task in that project the way
/// `tasqx list project:fin-9695` (which shows every status once a filter is
/// given) would if used as a substitute. Parenthesised so a caller's own `or`
/// binds correctly (`@working and (a or b)`, not `@working and a or b`).
pub(crate) fn run_next(
    be: &mut Backend,
    ctx: &Ctx,
    filter: &[String],
    card: bool,
    ascii: bool,
    holder: Option<String>,
) -> CmdOutcome {
    // D213: the pick is `task.next`'s, the one implementation `tasqx_next`
    // shares; the caller's words become its `filter`, and it ANDs them onto
    // `@working` itself.
    let mut params = json!({});
    if !filter.is_empty() {
        params["filter"] = json!(tasqx_core::filter::from_argv(filter));
    }
    // D236: whose claims stay in the pick; absent is the engine's `user`.
    if let Some(h) = &holder {
        params["actor"] = json!(h);
    }
    let next = be.call("task.next", &params)?;
    let (mut result, mut text) = picked(be, ctx, &next, card.then_some(ascii));
    // D359: said after whatever was picked, and when nothing was.
    if let Some(stalled) = next.get("stalled") {
        let caller = holder.as_deref().unwrap_or(SHELL_HOLDER);
        let now = crate::clock::now();
        text.push_str(&render::stalled_note(ctx, stalled, now, caller));
        result["stalled"] = stalled.clone();
    }
    Ok((result, text))
}

/// The pick of a `task.next` answer, as JSON and as text. `card` is `--card`,
/// holding whether it draws in ASCII.
fn picked(be: &mut Backend, ctx: &Ctx, next: &Value, card: Option<bool>) -> (Value, String) {
    // Re-wrapped as the `task.list` envelope this command has always answered
    // with, so `--json` and the renderer below are unchanged.
    let tasks: Vec<Value> = next["task"]
        .as_object()
        .map_or_else(Vec::new, |_| vec![next["task"].clone()]);
    let total = next["total"].as_u64().unwrap_or(0);
    let result = json!({
        "count": tasks.len(),
        "total": total,
        "next_offset": if total > 1 { json!(1) } else { Value::Null },
        "store_empty": next["store_empty"],
        "tasks": tasks,
    });
    if let Some(ascii) = card {
        // A `task.list` row carries none of what a card draws — no checks, no
        // unmet_blockers, no annotations (D146's card wants what `show` reads,
        // not what `list` rows carry) — so `--card` re-reads the picked task
        // through `task.get`, same as `card_opts`' callers in `run_show`. When
        // that succeeds, the task.get result becomes BOTH the card and the
        // JSON half of this call: `tasqx next --json --card` answers with the
        // full task, not the `task.list` envelope plain `next` returns.
        let picked = result
            .get("tasks")
            .and_then(Value::as_array)
            .and_then(|tasks| tasks.first());
        if let Some(full) = picked.and_then(|t| read_back(be, t)) {
            let text = tasqx_core::markdown::task_card(&full, &card_opts(ctx, ascii));
            return (full, text);
        }
    }
    let text = render::next_task(ctx, &result, crate::clock::now());
    (result, text)
}

pub(crate) fn run_why(
    be: &mut Backend,
    ctx: &Ctx,
    r#ref: String,
    card: bool,
    ascii: bool,
) -> CmdOutcome {
    // #150: `--json` used to be a bare `task.get` result, which never carried
    // the terms `urgency` sums — only the total the human form already showed.
    // `explain: true` is the additive opt-in (D56/D1) that puts the breakdown
    // on the wire, so the machine form answers the question the command name
    // promises instead of handing back the one number the caller already had.
    let result = be.call("task.get", &json!({ "ref": r#ref, "explain": true }))?;
    let text = if card {
        // The card already carries the title as its header row, so `--card`
        // follows it with `why_terms` alone rather than `why`'s own header +
        // terms — printing the title twice would be the one thing a reader
        // pasting this into a document does not want repeated.
        format!(
            "{}\n{}",
            tasqx_core::markdown::task_card(&result, &card_opts(ctx, ascii)),
            render::why_terms(ctx, &result, crate::clock::now())
        )
    } else {
        render::why(ctx, &result, crate::clock::now())
    };
    Ok((result, text))
}
