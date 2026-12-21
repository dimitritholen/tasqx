//! `task.add`'s params, parsed and normalized before anything is written.

use super::field_rules::{check_dates_not_inverted, check_remind_has_anchor};
use super::*;

/// `task.add`'s params, each parsed and normalized before anything is
/// written, so a bad spec fails the add cleanly (see [`Engine::task_add`]).
pub(super) struct AddParams<'p> {
    pub(super) title: String,
    pub(super) explicit_project: Option<String>,
    pub(super) priority: Option<Priority>,
    pub(super) due: Option<String>,
    pub(super) scheduled: Option<String>,
    pub(super) wait: Option<String>,
    pub(super) estimate: Option<String>,
    pub(super) tags: Vec<String>,
    pub(super) checks: Vec<String>,
    pub(super) dep_refs: &'p [Value],
    pub(super) recurrence: Option<String>,
    pub(super) remind: Option<String>,
    pub(super) budget_tokens: Option<i64>,
    pub(super) triage: bool,
    pub(super) discovered_from: Option<&'p Value>,
    pub(super) client: Option<String>,
    /// D291: the task's first note, written in the adding transaction.
    pub(super) annotation: Option<String>,
}

/// Parse `task.add`'s params into [`AddParams`].
pub(super) fn parse_add_params(
    p: &Value,
    now_ts: jiff::Timestamp,
) -> Result<AddParams<'_>, ApiError> {
    let title = req_str(p, "title")?;
    // Gap fix A1: with no explicit project, inherit the default set by
    // `project.create` (init). An explicit project always wins.
    // D23: the selected project is validated in `add.rs`, inside the transaction.
    // This covers explicit input and the inherited default alike.
    // D35: `project: ""` used to read as "no project given" and INHERIT the
    // default — the caller who named a project got a different one. D18
    // refused the same string on `task.modify`; `add` never did.
    let explicit_project = opt_str_nonempty(p, "project")?;
    let priority = match opt_str_nonempty(p, "priority")? {
        Some(s) => Some(Priority::parse(&s).ok_or_else(|| {
            ApiError::bad_request(format!(
                "invalid priority: {s} (expected one of: {})",
                Priority::accepted()
            ))
        })?),
        None => None,
    };
    let due = opt_when(p, "due", now_ts)?;
    let scheduled = opt_when(p, "scheduled", now_ts)?;
    let wait = opt_when(p, "wait", now_ts)?;
    let estimate = match opt_str_nonempty(p, "estimate")? {
        Some(s) => Some(datetime::parse_duration(&s)?),
        None => None,
    };
    let tags = normalize_tags(opt_str_array(p, "tags")?)?;
    let checks = opt_str_array(p, "checks")?;
    if checks.iter().any(|c| c.trim().is_empty()) {
        return Err(ApiError::bad_request("a check cannot be blank"));
    }
    let dep_refs = opt_array(p, "depends_on")?.map_or(&[][..], |v| v.as_slice());
    // Recurrence rule (optional). Validate + normalize before storing so a
    // bad rule fails the add cleanly and the stored form is canonical.
    let recurrence = match opt_str_nonempty(p, "recurrence")? {
        Some(s) => Some(recur::rule_to_string(&recur::parse_rule(&s)?)),
        None => None,
    };
    // Reminder spec (§9). Validated + normalized here, exactly like
    // recurrence, so a bad spec fails the add cleanly and the stored form is
    // canonical. Accepts a `due`-anchored offset (`-1h`) or any NL date; the
    // absolute branch resolves against this add's `now` (see `crate::remind`).
    let remind = match opt_str_nonempty(p, "remind")? {
        Some(s) => Some(remind::spec_to_string(&remind::parse_remind(&s, now_ts)?)),
        None => None,
    };
    // D139: a size gauge over fresh tokens. Refused negative at the parse
    // boundary (D45) rather than stored and puzzled over later.
    let budget_tokens = match opt_i64(p, "budget_tokens")? {
        Some(n) if n < 0 => {
            return Err(ApiError::bad_request(
                "budget_tokens must be a non-negative integer",
            ))
        }
        other => other,
    };

    // #141/#142: validated together, once every date field has resolved,
    // so the message can name the actual instants rather than the raw
    // strings the caller typed.
    check_dates_not_inverted(due.as_deref(), scheduled.as_deref(), wait.as_deref())?;
    check_remind_has_anchor(remind.as_deref(), due.as_deref())?;
    // D238: a proposal is filed in triage, out of `@working` until it is
    // accepted. `pending` is the default and the only other value: the
    // computed backlog of `add.rs` is a date's doing, not a caller's choice.
    let triage = match opt_str_nonempty(p, "status")?.as_deref() {
        None | Some("pending") => false,
        Some("triage") => true,
        Some(other) => {
            return Err(ApiError::bad_request(format!(
                "task.add takes status `pending` or `triage` (got {other:?}); a date holds \
             a task in backlog, and the other statuses are reached by their verbs"
            )))
        }
    };
    let discovered_from = p.get("discovered_from").filter(|v| !v.is_null());
    let client = opt_str_nonempty(p, "client")?;
    let annotation = opt_str_nonempty(p, "annotation")?;
    Ok(AddParams {
        title,
        explicit_project,
        priority,
        due,
        scheduled,
        wait,
        estimate,
        tags,
        checks,
        dep_refs,
        recurrence,
        remind,
        budget_tokens,
        triage,
        discovered_from,
        client,
        annotation,
    })
}
