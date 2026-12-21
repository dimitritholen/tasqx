//! The byte budget of a `task.get` answer.

use serde_json::{json, Value};

use super::{
    answer::{task_too_large, tool_ok_text, tool_ok_with_view},
    limits::{ANNOTATION_BODY_CAP, ANNOTATION_PAGE, RESPONSE_BUDGET_BYTES},
    McpServer,
};
use crate::dispatch::dispatch;

impl McpServer<'_> {
    /// Fit a `task.get` response to [`RESPONSE_BUDGET_BYTES`], spending the
    /// duplicate JSON block before it spends any of the history.
    ///
    /// **Every answer, whatever page size it named (D148).** D66 exempted a
    /// caller who passed `annotations_limit`, on the argument that a request
    /// second-guessed is a caller who can never fetch a big page on purpose.
    /// Measured in the field, the exemption was not an escape hatch but the
    /// default failure: `{ref: 609, include_json: false, annotations_limit: 5}`
    /// answered 244,633 bytes against this 24,576-byte budget and the client
    /// refused the tool result, and the only way to discover the exemption was
    /// to trip it. The deliberate escape is now an argument that says what it
    /// does — `max_body_bytes`, named on the response that was cut — and a page
    /// the caller asked for is still answered in full whenever it fits, which
    /// is every ordinary read.
    ///
    /// # The order the budget spends in
    ///
    /// Under the default (D151) there is no JSON block to spend, so step 1 does
    /// not apply and the search starts at step 2 — the view alone at the page in
    /// hand, then a smaller page. `include_json` is the parameter that says
    /// which of the two runs; the steps themselves are the same either way.
    ///
    /// 1. both blocks at the page in hand — an ordinary task never notices this
    ///    function exists;
    /// 2. the view alone at that same page, because on a task whose bulk is
    ///    annotation prose the second block is that prose *again* (D49 renders
    ///    the same result twice, once formatted and once as escaped JSON), and
    ///    paying for a duplicate in history the reader never sees is the worse
    ///    trade;
    /// 3. the view alone, halving to a floor of one whole annotation.
    ///
    /// Dropping the JSON is a one-way door inside a single response: once gone
    /// it stays gone while the page shrinks, so the answer cannot flip shape
    /// halfway through its own search. D49's ordering is what makes this safe —
    /// the view leads *because* it is the block a model reads, so the block that
    /// survives is the one that was already doing the work.
    ///
    /// Bisection rather than extrapolation: bodies vary by orders of magnitude,
    /// so a size-per-row taken from the newest annotations is wrong in exactly
    /// the case that matters, while a measured yes/no per candidate is never
    /// wrong. Five dispatches is the worst case, each a read of one task from a
    /// local store, and only ever on a task already large enough to have failed
    /// outright.
    ///
    /// The floor is one whole annotation, and one annotation is now bounded
    /// too. D63 stopped here because the only lever below the floor was cutting
    /// a body, and prose that stops mid-sentence with nothing marking the cut is
    /// worse than an oversized answer — a judgement about an UNMARKED cut, and
    /// still the right one. [`ANNOTATION_BODY_CAP`] cuts with a marker carrying
    /// the body's real size and the exact call that returns every byte of it,
    /// so the floor sits under this budget by construction. It exceeds it only
    /// when the caller raised `max_body_bytes` themselves, which is the escape
    /// and is documented on that parameter.
    ///
    /// The bisection's upper bound is the page size in `args` — the caller's
    /// own, or the default this transport inserted — never the constant. Using
    /// [`ANNOTATION_PAGE`] would re-cut an explicit `annotations_limit: 40`
    /// down to 20 before measuring anything, turning the bound into a second
    /// page size the caller never asked for.
    ///
    /// `render` is a parameter rather than the fixed call to `task_detail` it
    /// once was, because D146 gave the answer a second spelling: the steps
    /// above are about how many BYTES a view costs and nothing about which view
    /// it is, so the card runs the identical budget instead of a second copy of
    /// it that would be the one nobody tests.
    pub(super) fn fit_to_budget(
        &self,
        first: Value,
        args: &Value,
        render: &dyn Fn(&Value) -> String,
        include_json: bool,
    ) -> Value {
        let json_len = |result: &Value| serde_json::to_string(result).map(|s| s.len()).unwrap_or(0);

        // The finished text is what is measured and what is sent: the notice
        // only exists when a JSON block the caller ASKED FOR was dropped (D72,
        // D151). Measuring the bare view and appending the notice afterwards is
        // how a view landing just under the limit once produced a response just
        // over it — the payload bound defeated by the sentence explaining it.
        let finish = |view: &str| {
            if include_json {
                view_only_text(view)
            } else {
                view.to_string()
            }
        };
        let fits = |view: &str| finish(view).len() <= RESPONSE_BUDGET_BYTES;
        let close = |view: &str| tool_ok_text(&finish(view));

        let view = render(&first);
        if include_json && view.len() + json_len(&first) <= RESPONSE_BUDGET_BYTES {
            return tool_ok_with_view(view, &first);
        }
        // Step 2: the same page, without the duplicate.
        if fits(&view) {
            return close(&view);
        }

        // Step 3: the largest page that fits, found by BISECTION rather than by
        // halving until something works. Halving lands on a power-of-two
        // fraction of the starting page and stops there, which on the shape
        // that provoked all this — a handful of very long bodies — overshoots
        // by a factor of two: it would show two annotations where four fit.
        // Same number of dispatches, an answer that is actually the largest.
        //
        // `hi` is the page this answer was produced at — the caller's explicit
        // `annotations_limit` or the default inserted for them — because the
        // search is for the largest page that fits AT OR BELOW what was asked
        // for. A caller who named 0 asked for a task's fields without its
        // history, and there is no page left to cut: whatever the view costs is
        // the task itself, and step 2 has already answered it.
        let mut view = view;
        let mut lo = 1u64;
        let mut hi = args
            .get("annotations_limit")
            .and_then(Value::as_u64)
            .unwrap_or(ANNOTATION_PAGE);
        if hi == 0 {
            return if fits(&view) {
                close(&view)
            } else {
                task_too_large(finish(&view).len(), "the task's own fields", &first)
            };
        }
        let mut best: Option<String> = None;
        while lo <= hi {
            let mid = lo + (hi - lo) / 2;
            let mut retry = args.clone();
            match retry.as_object_mut() {
                Some(obj) => obj.insert("annotations_limit".to_string(), json!(mid)),
                // Unreachable for a real call — `args` is the tool's arguments
                // object — and a fall-through beats a panic in a presentation
                // path that must never make a working call look broken.
                None => break,
            };
            let Ok(candidate) = dispatch(self.engine, "task.get", &retry) else {
                break;
            };
            let rendered = render(&candidate);
            if fits(&rendered) {
                best = Some(rendered);
                lo = mid + 1;
            } else {
                // `mid` is the floor and it still does not fit: one whole
                // annotation is larger than the budget, and cutting into a body
                // is the one thing this will not do.
                if mid == 1 {
                    view = rendered;
                    break;
                }
                hi = mid - 1;
            }
        }
        // D148's escape stands: a caller who raised `max_body_bytes` past the
        // default asked for one whole note on purpose. Under the default cap a
        // floor still over the budget is the task's own fields (D292).
        let raised = args
            .get("max_body_bytes")
            .and_then(Value::as_u64)
            .is_some_and(|n| n > ANNOTATION_BODY_CAP);
        match best {
            Some(best) => close(&best),
            None if raised || fits(&view) => close(&view),
            None => task_too_large(finish(&view).len(), "the task's own fields", &first),
        }
    }
}

/// The view plus the omission notice, as one block.
///
/// Only for the caller who passed `include_json: true` and was answered one
/// block anyway (D151): a response silently short of a block the caller ASKED
/// for is indistinguishable from a server that never sends JSON. The default
/// answer is the view alone and gets no notice, because nothing the caller
/// asked for was dropped and the view's own Annotations heading already says
/// what page it holds.
///
/// One function so the budget and the answer measure the same string. They did
/// not: `fit_to_budget` compared the bare view against
/// [`RESPONSE_BUDGET_BYTES`] and the notice was appended afterwards, so a view
/// landing just under the limit produced a response just over it — the payload
/// bound defeated by the sentence explaining the payload bound.
pub(super) fn view_only_text(view: &str) -> String {
    format!(
        "{view}\n_Machine-readable JSON omitted: you asked for both blocks and together they \
         exceeded this tool's response budget, so the budget spent the JSON first. The \
         rendered view above carries the same annotations — its Annotations heading says how \
         much of the history it holds, and names the `annotations_offset` that reads the rest. \
         The budget applies to every answer, whatever `annotations_limit` you name; the \
         rendered view alone is the default, and `include_json: true` is what spends the \
         budget on this duplicate before it spends it on history. A body longer than \
         `max_body_bytes` (default 16384) is cut IN THIS RESPONSE ONLY, marked with its real \
         size and the call that reads it whole._\n"
    )
}
