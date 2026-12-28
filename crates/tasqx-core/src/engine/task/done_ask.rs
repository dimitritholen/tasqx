//! What a `task.done` call asks for.

use super::*;

/// What a `task.done` call asks for, read before the lock.
pub(super) struct DoneAsk {
    pub(super) target: Value,
    pub(super) correlation: commands::Correlation,
    pub(super) usage: Option<tokens::NewTokenUsage>,
    /// The report's own `tool` and `model` (D65).
    pub(super) named: (Option<String>, Option<String>),
    pub(super) checks_passed: Vec<String>,
    pub(super) evidence: Option<String>,
    pub(super) annotation: Option<String>,
    pub(super) force: bool,
    pub(super) expected_rev: Option<i64>,
    pub(super) actor: Option<String>,
    pub(super) force_claim: bool,
}

pub(super) fn done_ask(p: &Value) -> Result<DoneAsk, ApiError> {
    // Pure params first (#12/#13): correlation metadata and any
    // self-reported token usage are validated before the write lock,
    // exactly like every other parse-then-lock mutation.
    let correlation = commands::parse_correlation(p)?;
    let report = commands::parse_self_report(p)?;
    // D65: `tool` and `model` are facts about the completion, kept whether
    // or not the caller could also count tokens. Read off the report before
    // it is consumed, because `into_usage` folds them into a measurement
    // that only exists when a count was given.
    let named = (report.tool.clone(), report.model.clone());
    let usage = report.into_usage(&correlation)?;
    // D138: which criteria this completion proved, and the one citation
    // covering them. Parsed here with the rest, before the lock.
    let checks_passed = opt_str_array(p, "checks_passed")?;
    let evidence = opt_str_nonempty(p, "evidence")?;
    // D291: a delivery note written in this transaction, before the
    // UPDATE, so the D165 pin below picks it as the newest live note.
    let annotation = opt_str_nonempty(p, "annotation")?;
    // D150: the override for a task whose dependencies are still open.
    // Absent is false, and false is the same thing as absent — there is no
    // "force: false" that means anything different from not asking.
    let force = opt_bool(p, "force")?.unwrap_or(false);
    let expected_rev = opt_i64(p, "expected_rev")?;
    // D236: `force` stays D150's (open dependencies); a claim is
    // overridden by its own flag.
    let actor = opt_str_nonempty(p, "actor")?;
    let force_claim = opt_bool(p, "force_claim")?.unwrap_or(false);
    Ok(DoneAsk {
        target: ref_param(p)?.clone(),
        correlation,
        usage,
        named,
        checks_passed,
        evidence,
        annotation,
        force,
        expected_rev,
        actor,
        force_claim,
    })
}
