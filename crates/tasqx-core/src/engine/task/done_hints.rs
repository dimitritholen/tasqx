//! The hints in `task.done`'s answer.

use super::*;

impl Engine {
    pub(super) fn done_hints(
        &self,
        out: &mut Value,
        task: &Task,
        usage_missing: bool,
        named_tool: &Option<String>,
        named_model: &Option<String>,
    ) -> Result<(), ApiError> {
        // D50: a completion with no self-report nudges the machine caller
        // toward the primary channel. Response key only — built after the
        // commit, so it can never leak into the done event — and it asserts
        // nothing about ownership or spend: whether tokens were spent at all
        // is exactly what nobody but the caller knows.
        // D65: three states, and the response names which one it is. Saying
        // only what is missing is what made the old refusal feel arbitrary —
        // a caller who supplied everything it could observe was told, twice,
        // about the one thing it could not.
        //
        // #211: the hint is a claim about the TASK's measurement state, not
        // about whether THIS call carried params — `usage.is_none()` alone
        // cannot tell "nobody has self-reported yet" from "a self-report
        // already covers this task via an earlier `token.add`, and this
        // particular completion just did not repeat it". The engine already
        // knows the difference (`attribution::compute_attribution` reads the
        // same `token_usage` rows to skip log-parse for exactly this task),
        // so the hint reads it too rather than contradicting a fact the
        // engine has in hand.
        // D138: an unproven completion is COUNTED, not blocked. Refusing here
        // breaks every caller that exists, makes `done` unreachable for
        // criteria nobody can mechanically prove (which is most of them), and
        // is authority a store called BETWEEN turns does not have — a refusal
        // is something the caller routes around, not something that stops the
        // work. D65 settled the shape: make the value change something rather
        // than refuse it. What gives this teeth is `report.outcomes`' own
        // `unproven` metric, where a maintainer sees the pattern instead of an
        // agent hitting one wall at a time.
        //
        // Silent when every check passed, including when there are no criteria
        // at all: a hint on the good path teaches the reader to stop reading
        // hints, and every completion that exists today must keep answering
        // exactly as it did.
        //
        // D205: a FAILED check is unproven too, and named apart from the open
        // ones — "nobody looked" and "it was looked at and failed" are
        // different news. The CLI prints the first clause, so both counts
        // live there.
        let (failed, still_open): (i64, i64) = self.conn.query_row(
            "SELECT COALESCE(SUM(state = 'failed'), 0), COALESCE(SUM(state = 'open'), 0) \
             FROM checks WHERE task_id = ?1",
            params![task.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if failed > 0 || still_open > 0 {
            let noun = |n: i64| if n == 1 { "check" } else { "checks" };
            let what = match (failed, still_open) {
                (0, o) => format!("{o} acceptance {} still open", noun(o)),
                (f, 0) => format!("{f} acceptance {} failed", noun(f)),
                (f, o) => format!("{f} acceptance {} failed and {o} still open", noun(f)),
            };
            out["checks_hint"] = json!(format!(
                "completed with {what}; nothing was blocked, and `report.outcomes` counts this \
                 as an unproven completion. Pass checks_passed (with evidence) on completion, \
                 or check.set them first."
            ));
        }
        // D139: an overrun is named where the caller will see it, and named
        // FIRST — it is the one thing on this response that might change what
        // the reader does next. It stops nothing: the completion already
        // happened, and a store an agent calls between turns could not have
        // stopped it anyway.
        if let Some(budget) = task.budget_tokens {
            let fresh = self.fresh_tokens(&task.id)?;
            if fresh > budget {
                out["budget_hint"] = json!(format!(
                    "over budget: {fresh} fresh tokens against a budget of {budget} \
                     (fresh = input + output + cache creation + any unsplit total; cache reads \
                     are not counted). \
                     Nothing was blocked — this is a size signal, and a task that blew its \
                     budget is usually one that was too big to hand to an agent whole."
                ));
            }
        }
        if usage_missing {
            let already_self_reported: bool = self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM token_usage WHERE task_id = ?1 AND source = ?2)",
                params![task.id, crate::tokens::SOURCE_SELF_REPORT],
                |r| r.get(0),
            )?;
            let recorded: Vec<&str> = [("tool", named_tool), ("model", named_model)]
                .into_iter()
                .filter_map(|(k, v)| v.as_ref().map(|_| k))
                .collect();
            out["tokens_hint"] = json!(if already_self_reported {
                "a self-report already covers this task; log-parse attribution still runs \
                 and takes over at higher confidence if it locates the transcript that \
                 measured this task (D188) — nothing further is needed here"
                    .to_string()
            } else if recorded.is_empty() {
                "no token counts were self-reported; log-parse attribution is \
                 a best-effort fallback — pass input_tokens/output_tokens/\
                 cache_read_tokens/cache_creation_tokens on completion for a \
                 reliable measurement"
                    .to_string()
            } else {
                format!(
                    "recorded {} on the completion event; no measurement was made because no \
                     token count was given — log-parse attribution is a best-effort fallback, \
                     and input_tokens/output_tokens/cache_read_tokens/cache_creation_tokens \
                     make it a measurement",
                    recorded.join(" and ")
                )
            });
        }
        Ok(())
    }
}
