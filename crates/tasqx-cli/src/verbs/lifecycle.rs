//! The verbs that move a task through its life: start, stop, claim, release,
//! adjust, done, cancel and reopen.

use serde_json::{json, Value};
use tasqx_core::ApiError;

use crate::backend::Backend;
use crate::theme::Ctx;
use crate::verbs::bulk::ask::{run_found, How};
use crate::verbs::bulk::suggest::{command as written, filtered, flags_of};
use crate::verbs::bulk::{chosen, run_bulk, Chosen};
use crate::verbs::echo::{echo_write, ids_in, titles_of};
use crate::{command, render, CmdOutcome};

/// Widen a `task.start` / `task.done` params object with whichever correlation
/// facts were given on the command line (#12, #72).
///
/// Mirrors `Correlation::apply` on the engine side deliberately: present keys
/// only, so a flagless `tasqx done 4` sends byte-for-byte the object it sent
/// before these flags existed, and the engine's `opt_str_nonempty` never has to
/// distinguish "absent" from "explicitly null".
pub(crate) fn apply_correlation(params: &mut Value, c: &command::CorrelationArgs) {
    for (key, value) in [
        ("client", &c.client),
        ("session_id", &c.session_id),
        ("transcript_path", &c.transcript_path),
    ] {
        if let Some(v) = value {
            params[key] = json!(v);
        }
    }
}

pub(crate) fn run_start(
    be: &mut Backend,
    ctx: &Ctx,
    r#ref: String,
    keep: bool,
    holder: Option<String>,
    correlation: &command::CorrelationArgs,
) -> CmdOutcome {
    let mut params = json!({ "ref": r#ref, "keep": keep });
    // D236: `--holder` sends `holder`, not `actor`: the start acts as that
    // claim holder and the clock is that holder's (its claims, its own
    // auto-stop), while D140's `actor` stays absent.
    if let Some(h) = holder {
        params["holder"] = json!(h);
    }
    apply_correlation(&mut params, correlation);
    echo_write(be, "task.start", &params, |be, result, task, now| {
        let titles = titles_of(be, &ids_in(result, "auto_stopped", Some("short_id")));
        render::started(ctx, result, task, &titles, now)
    })
}

/// D236: `--holder` as the call's `actor` and `--force-claim` as
/// `force_claim`, for the verbs that stop or close a task.
pub(crate) fn claim_params(params: &mut Value, holder: Option<String>, force_claim: bool) {
    if let Some(h) = holder {
        params["actor"] = json!(h);
    }
    if force_claim {
        params["force_claim"] = json!(true);
    }
}

pub(crate) fn run_claimed_ref(
    be: &mut Backend,
    ctx: &Ctx,
    method: &str,
    r#ref: String,
    holder: Option<String>,
    force_claim: bool,
    render: fn(&Ctx, &Value, &Value, jiff::Timestamp) -> String,
) -> CmdOutcome {
    let mut params = json!({ "ref": r#ref });
    claim_params(&mut params, holder, force_claim);
    echo_write(be, method, &params, |_, r, t, now| render(ctx, r, t, now))
}

/// D236: take, renew or take over a lease. With no `--holder` the core holds
/// it as `user`, the shell.
pub(crate) fn run_claim(
    be: &mut Backend,
    ctx: &Ctx,
    r#ref: String,
    lease: Option<String>,
    holder: Option<String>,
) -> CmdOutcome {
    let mut params = json!({ "ref": r#ref, "lease": lease });
    claim_params(&mut params, holder, false);
    echo_write(be, "task.claim", &params, |_, r, t, now| {
        render::claimed(ctx, r, t, now)
    })
}

pub(crate) fn run_adjust(
    be: &mut Backend,
    ctx: &Ctx,
    r#ref: String,
    delta: String,
    reason: String,
) -> CmdOutcome {
    let params = json!({ "ref": r#ref, "delta": delta, "reason": reason });
    echo_write(be, "task.adjust_tracked", &params, |_, r, t, now| {
        render::adjusted(ctx, r, t, now)
    })
}

/// Widen a `task.done` params object with whichever self-report facts were
/// given on the command line (#13, D50/D65).
///
/// Present keys only, same discipline as [`apply_correlation`]: a flagless
/// `tasqx done 4` sends byte-for-byte the object it sent before these flags
/// existed. Token counts are sent as JSON numbers, not strings — clap already
/// parsed and typed them as `i64`.
pub(crate) fn apply_self_report(params: &mut Value, r: &command::SelfReportArgs) {
    for (key, value) in [("tool", &r.tool), ("model", &r.model)] {
        if let Some(v) = value {
            params[key] = json!(v);
        }
    }
    for (key, value) in [
        ("input_tokens", r.input_tokens),
        ("output_tokens", r.output_tokens),
        ("cache_read_tokens", r.cache_read_tokens),
        ("cache_creation_tokens", r.cache_creation_tokens),
        ("total_tokens", r.total_tokens),
    ] {
        if let Some(v) = value {
            params[key] = json!(v);
        }
    }
}

pub(crate) fn run_done(
    be: &mut Backend,
    ctx: &Ctx,
    (words, how): (&[String], How),
    (force, force_claim): (bool, bool),
    holder: Option<String>,
    correlation: &command::CorrelationArgs,
    self_report: &command::SelfReportArgs,
) -> CmdOutcome {
    let mut params = json!({});
    if force {
        params["force"] = json!(true);
    }
    claim_params(&mut params, holder, force_claim);
    let mut own = json!({});
    apply_correlation(&mut own, correlation);
    apply_self_report(&mut own, self_report);
    let flags = how.with(flags_of(&params));
    let task = match chosen(be, words)? {
        Chosen::Named(tasks) => {
            let [task] = &tasks[..] else {
                one_at_a_time(&own, &written("done", &tasks, &[], &flags))?;
                return run_bulk(be, ctx, &tasks, &[("task.done", params)]);
            };
            task.clone()
        }
        Chosen::Found(found) => {
            one_at_a_time(&own, &filtered("done", words, &flags))?;
            return run_found(be, ctx, how, &found, &[("task.done", params)]);
        }
    };
    params["ref"] = json!(task);
    for (key, value) in own.as_object().into_iter().flatten() {
        params[key] = value.clone();
    }
    crate::work::codex_done_correlation(be, &mut params);
    let (result, text) = echo_write(be, "task.done", &params, |be, result, task, now| {
        let titles = titles_of(be, &ids_in(result, "unblocked", None));
        render::done(ctx, result, task, &titles, now)
    })?;
    note_the_hints(&result);
    // `tokens_hint` is for an agent, which reads it in the JSON; a person at
    // the terminal gets no line for it (D345).
    Ok((result, text))
}

/// Refuse the flags of `tasqx done` that say how one completion went: every
/// task would get them, and a token count would be counted once for each.
fn one_at_a_time(own: &Value, without: &str) -> Result<(), ApiError> {
    let own: Vec<_> = flags_of(own)
        .iter()
        .map(|(f, _)| format!("--{f}"))
        .collect();
    if own.is_empty() {
        return Ok(());
    }
    Err(ApiError::bad_request(format!(
        "these flags are about one completion, and each of the tasks would get them: {}. Finish \
         the tasks one at a time to give them, or all without them{without}",
        own.join(", ")
    )))
}

/// What a completion adds on stderr.
fn note_the_hints(result: &Value) {
    // The hint about the write goes to stderr, after the card (D126): the
    // card is the first thing under the prompt, and core's paragraph was 190
    // cells of stdout under every completion. `--json` keeps it whole.
    // D139's overrun goes out FIRST, on the same stderr channel and by the
    // same rule: it is the one thing on this response that might change what
    // the reader does next, and unlike the tokens hint it appears precisely
    // when the spend IS known.
    // D138's unproven completion, on the same stderr channel as the other two
    // and first of the three: an open criterion is the one that says the work
    // may not actually be finished.
    // D150's forced completion goes out first of all, on the same stderr
    // channel: `--force` overrode an edge the store held the caller to, and
    // naming which blockers were overridden is the one fact that says this
    // "done" did not take the normal path.
    if result.get("forced").and_then(Value::as_bool) == Some(true) {
        let blocked_by = ids_in(result, "blocked_by", Some("short_id"));
        let unicode = crate::theme::Caps::detect_stderr().unicode;
        if let Some(note) =
            render::forced_note(&blocked_by, crate::theme::detect_stderr_cols(), unicode)
        {
            crate::note_after_output(note);
        }
    }
    if let Some(hint) = result.get("checks_hint").and_then(Value::as_str) {
        let unicode = crate::theme::Caps::detect_stderr().unicode;
        if let Some(note) = render::checks_note(hint, crate::theme::detect_stderr_cols(), unicode) {
            crate::note_after_output(note);
        }
    }
    if let Some(hint) = result.get("budget_hint").and_then(Value::as_str) {
        let unicode = crate::theme::Caps::detect_stderr().unicode;
        if let Some(note) = render::budget_note(hint, crate::theme::detect_stderr_cols(), unicode) {
            crate::note_after_output(note);
        }
    }
}

/// `tasqx cancel`, of one task or several.
pub(crate) fn run_cancel(
    be: &mut Backend,
    ctx: &Ctx,
    (words, how): (&[String], How),
    mut params: Value,
) -> CmdOutcome {
    let task = match chosen(be, words)? {
        Chosen::Named(tasks) => {
            let [task] = &tasks[..] else {
                return run_bulk(be, ctx, &tasks, &[("task.cancel", params)]);
            };
            task.clone()
        }
        Chosen::Found(found) => {
            return run_found(be, ctx, how, &found, &[("task.cancel", params)]);
        }
    };
    params["ref"] = json!(task);
    run_simple_ref(be, ctx, "task.cancel", params)
}

/// A method taking only `{ref}` and returning `{short_id, status}`:
/// `task.cancel` and `task.reopen`, and the dependents each moved.
pub(crate) fn run_simple_ref(
    be: &mut Backend,
    ctx: &Ctx,
    method: &str,
    params: Value,
) -> CmdOutcome {
    echo_write(be, method, &params, |be, result, task, now| {
        let mut moved = ids_in(result, "unblocked", None);
        moved.extend(ids_in(result, "blocked", None));
        let titles = titles_of(be, &moved);
        let verb = match method {
            "task.cancel" => "cancelled",
            "task.reopen" => "reopened",
            other => other,
        };
        render::status_changed(ctx, verb, result, task, &titles, now)
    })
}
