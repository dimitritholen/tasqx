//! The answer of a call: the dispatch outcome as the view or the JSON the
//! caller asked for, handed to the budget that fits its kind.

use serde_json::{json, Value};

use super::addenda::{RETRO, START_MEMORY_LIMIT};
use super::answer::{
    fence, too_large, tool_error_with_data, tool_ok, tool_ok_text, tool_ok_with_view,
};
use super::error_text::mcp_surface_message;
use super::fit_list::paged_rows;
use super::limits::{ANNOTATION_BODY_CAP, ANNOTATION_PAGE, RESPONSE_BUDGET_BYTES};
use super::narrow::strip_rank;
use super::prepare::{PreparedCall, View};
use super::spec::{Render, ToolSpec};
use super::{budget, cut_body, echo, McpServer};
use crate::dispatch::dispatch;

/// What `dispatch` hands back, named so the prepare/dispatch/present seam
/// reads as the pipeline it is.
type DispatchOutcome = Result<Value, crate::error::ApiError>;

impl McpServer<'_> {
    /// The card options every card this transport draws is drawn with (D146).
    ///
    /// Always `Borders::Unicode`, never read off a capability: `Borders::Ascii`
    /// exists for a destination that mangles box-drawing glyphs — a legacy
    /// console, a proportional font — and there is no such destination here.
    /// An MCP response is read in a chat surface, and this server has no
    /// terminal to ask about anyway. `now` is the caller's, stamped once in
    /// `present`, so a card and the detail view beside it cannot disagree
    /// about what "2 hours ago" means.
    fn card_opts(&self, now: jiff::Timestamp) -> crate::markdown::CardOpts {
        crate::markdown::CardOpts {
            detail: crate::markdown::DetailOpts {
                time: self.time_format,
                now,
            },
            borders: crate::markdown::Borders::Unicode,
        }
    }

    /// Fit the dispatch outcome into a tool response — the post-dispatch half
    /// of the seam `prepare_args` is the pre-dispatch half of.
    pub(super) fn present(
        &self,
        spec: &ToolSpec,
        prepared: &PreparedCall,
        outcome: DispatchOutcome,
    ) -> Value {
        match outcome {
            Ok(result) => self.present_ok(spec, prepared, result),
            Err(e) => {
                let code = serde_json::to_value(e.code)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_string))
                    .unwrap_or_else(|| "internal".to_string());
                let message = mcp_surface_message(e.message, e.data.as_ref());
                tool_error_with_data(&code, message, e.data)
            }
        }
    }

    /// [`Self::present`] for a call the engine answered.
    fn present_ok(&self, spec: &ToolSpec, prepared: &PreparedCall, mut result: Value) -> Value {
        // D154: the bm25 float, dropped from every hit unless the
        // caller asked for it. FIRST, before anything below measures
        // or renders: the brief hands its result to
        // `fit_brief_to_budget`, so a strip that ran afterwards would
        // leave the JSON block the caller paid for wider than the one
        // this is supposed to send. The re-dispatched candidates that
        // bisection measures need no strip of their own — they are
        // rendered and never serialized, and `markdown` prints no
        // `rank`.
        //
        // Keyed on the method, so the default of `false` for the
        // sixteen tools that do not advertise the argument can never
        // reach a result that has nothing to do with memory.
        if let (false, Some(at)) = (prepared.include_rank, spec.present.strip_rank_at) {
            strip_rank(result.pointer_mut(at));
        }
        // D222: the retrospective, on every completion. A read-scope
        // connection never gets here (`scope_refusal` refuses the
        // tool), so the block is write-scope only by construction.
        if spec.present.retro && prepared.include_retro {
            result["retro"] = json!(RETRO);
        }
        if spec.present.closing_card && prepared.view == View::Card {
            return self.closing_card(result);
        }
        if let Some(render) = &spec.present.render {
            return self.rendered(render, prepared, result);
        }
        Self::narrow_rows(spec, prepared, &mut result);
        self.add_working_rulings(spec, prepared, &mut result);
        // D292: the budget holds for a page the caller sized too; an
        // explicit `limit` is a ceiling, not a promise, and `next_offset`
        // names the first row it did not send.
        if let Some(rows_key) = paged_rows(spec.method) {
            return self.fit_list_to_budget(result, &prepared.args, rows_key);
        }
        if matches!(spec.method, "report.summary" | "report.outcomes") {
            return budget::fit_report(spec.method, &prepared.args, result);
        }
        if spec.present.fit_body {
            return match cut_body::fit_body(spec.method, &prepared.args, result) {
                Ok(read) => tool_ok(&read),
                Err(refusal) => refusal,
            };
        }
        // D186: the same addendum on the task a caller just created,
        // scoped to the project it actually landed in (`task.add`'s
        // own `project` field, D21) rather than the session's —
        // a task can be filed under a project the session is not in.
        if spec.present.created_rulings {
            let titles = self.rulings_titles(result["project"].as_str());
            if !titles.is_empty() {
                result["rulings"] = json!(titles);
            }
        }
        // D186: `tasqx_start_timer` gains the same memory half
        // `task.brief` computes, at a smaller page (D186's own
        // `START_MEMORY_LIMIT`) — the call an agent that skips
        // `task.brief` actually makes. A failed read-back (the ref
        // could not be re-resolved, which `task.start` above already
        // proved possible) is silently omitted rather than failing a
        // completed start, the same degradation D153's card read
        // uses.
        if spec.present.start_memory && prepared.include_memory {
            if let Ok(mut memory) = self
                .engine
                .task_start_memory(&prepared.args, Some(START_MEMORY_LIMIT))
            {
                // D154's own rank strip, inline: `tasqx_start_timer`
                // advertises no `include_rank` of its own — a caller
                // wanting the bm25 float already has `task.brief` and
                // `tasqx_search_memory` for it — so there is no
                // opt-in to check and the float is dropped every time.
                strip_rank(memory.get_mut("hits"));
                result["memory"] = memory;
            }
        }
        if let Some(hint) = self.nulls_hint(prepared) {
            result[echo::NULLS_HINT] = json!(hint);
        }
        tool_ok(&echo::fit_echo(spec.method, result, RESPONSE_BUDGET_BYTES))
    }

    // D153: the closing card, drawn from the task as it is
    // AFTER completion, so it carries the Delivered row and the
    // check states. `task.done`'s frozen result has no task in it
    // to render, so the task is read back here with the same
    // annotation bounds the transport gives `task.get` — the card
    // is the one `tasqx_get_task view: "card"` would draw. A
    // failed re-read leaves the view empty, which
    // `tool_ok_with_view` degrades to the plain JSON: presentation
    // cannot make a completion that really happened look broken.
    //
    // No bisection: a card has no page to cut, its lines are fixed
    // 72-column geometry and only its row COUNT (checks, blockers,
    // dependents) can grow. So the budget is a single measure —
    // card plus JSON — and a card that would breach it is replaced
    // by a one-line notice naming the read that draws it. The JSON
    // is what must arrive, and a block the caller asked for is
    // never dropped silently (D72).
    fn closing_card(&self, result: Value) -> Value {
        let card_opts = self.card_opts(crate::clock::now());
        let read = json!({
            "ref": result["short_id"],
            "annotations_limit": ANNOTATION_PAGE,
            "max_body_bytes": ANNOTATION_BODY_CAP,
        });
        let mut card = dispatch(self.engine, "task.get", &read)
            .map(|task| fence(&crate::markdown::task_card(&task, &card_opts)))
            .unwrap_or_default();
        let json_len = serde_json::to_string(&result).map(|s| s.len()).unwrap_or(0);
        if card.len() + json_len > RESPONSE_BUDGET_BYTES {
            let read = if card.len() > RESPONSE_BUDGET_BYTES {
                let whole = json!({ "ref": result["short_id"] });
                format!(
                    "No tool can draw it. To read the task, {}",
                    budget::api_call("task.get", &whole)
                )
            } else {
                format!(
                    "`tasqx_get_task` with `ref: {}` and `view: \"card\"` draws it",
                    result["short_id"]
                )
            };
            card = format!(
                "Closing card omitted: with the completion result it would exceed \
                     this tool's response budget. {read}.\n"
            );
        }
        let room = RESPONSE_BUDGET_BYTES.saturating_sub(card.len());
        tool_ok_with_view(card, &echo::fit_echo("task.done", result, room))
    }

    /// The three rendered surfaces: the brief, the pick and the task detail,
    /// each spelled as the caller asked and fitted to the budget.
    fn rendered(&self, render: &Render, prepared: &PreparedCall, result: Value) -> Value {
        match render {
            // The one rendered surface. Keyed on the method rather than the
            // tool name to match the `task.modify`/`task.start` checks
            // above; exactly one tool maps to `task.get`, so this is the
            // same set either way.
            Render::Brief => {
                let now = crate::clock::now();
                let opts = crate::markdown::DetailOpts {
                    time: self.time_format,
                    now,
                };
                let card_opts = self.card_opts(now);
                // Only the TASK half is a card. The tail — what each
                // prerequisite concluded, what this releases, what the
                // store remembers — is the markdown it always was, and is
                // appended OUTSIDE the fence, because a fence around prose
                // is a code block around sentences.
                let render = |r: &Value| match prepared.view {
                    View::Markdown => crate::markdown::task_brief(r, &opts),
                    View::Card => {
                        let card = fence(&crate::markdown::task_card(r, &card_opts));
                        card + &crate::markdown::brief_tail_text(r)
                    }
                };
                self.fit_brief_to_budget(result, &prepared.args, &render, prepared.include_json)
            }
            // D213: small by construction (one summary, at most five
            // 200-character notes and the active tasks), so no budget
            // bisection; the view leads and the JSON follows on request.
            Render::Next => {
                let opts = crate::markdown::DetailOpts {
                    time: self.time_format,
                    now: crate::clock::now(),
                };
                let view = crate::markdown::task_next(&result, &opts);
                let json = match prepared.include_json {
                    true => budget::json_size(&result),
                    false => 0,
                };
                // Small by construction but for a huge title (D332).
                if view.len() + json > RESPONSE_BUDGET_BYTES {
                    let lever = budget::api_call("task.next", &prepared.args);
                    return too_large(view.len() + json, "this pick, with its titles,", &lever);
                }
                if prepared.include_json {
                    tool_ok_with_view(view, &result)
                } else {
                    tool_ok_text(&view)
                }
            }
            Render::Detail => {
                // Stamped HERE, never inside the renderer: that is what
                // keeps `task_detail` and `task_card` pure and their golden
                // tests stable.
                let now = crate::clock::now();
                let opts = crate::markdown::DetailOpts {
                    time: self.time_format,
                    now,
                };
                let card_opts = self.card_opts(now);
                // D146: one renderer chosen here, then handed to the budget
                // whole, so D66's three steps run over whichever view the
                // caller asked for instead of being written twice.
                let render = |r: &Value| match prepared.view {
                    View::Markdown => crate::markdown::task_detail(r, &opts),
                    View::Card => fence(&crate::markdown::task_card(r, &card_opts)),
                };
                // The view-only answer (D151's default) runs the SAME
                // budget, and this is where it used to return early
                // instead: unbounded but for D148's body cap, which as an
                // opt-in was survivable and as the default would hand a
                // client a twenty-annotation page of 16 KB bodies. What it
                // does not get is the omission notice — nothing the caller
                // asked for was dropped, and saying "both blocks together
                // exceeded this tool's response budget" over a 400-byte
                // answer is a false sentence AND a ~300-byte bill.
                self.fit_to_budget(result, &prepared.args, &render, prepared.include_json)
            }
        }
    }
}
