//! What a `task.modify` asks for, validated against the task it modifies.

use super::refusal::article_for_status;
use super::*;

/// What a `task.modify` `set` object asks for, validated against the task
/// it modifies.
pub(super) struct ModifyPlan {
    pub(super) priority: Option<Priority>,
    pub(super) due: Option<String>,
    pub(super) scheduled: Option<String>,
    pub(super) wait: Option<String>,
    pub(super) remind_effective: Option<String>,
    pub(super) assignments: Vec<(&'static str, Value)>,
    pub(super) cancelling: bool,
    pub(super) project_target: Option<String>,
    pub(super) new_tracked_seconds: Option<i64>,
}

impl Engine {
    pub(super) fn plan_modify(
        set: &serde_json::Map<String, Value>,
        task: &Task,
        now_ts: Timestamp,
    ) -> Result<ModifyPlan, ApiError> {
        // Whitelist of modifiable columns; recompute urgency if inputs change.
        let mut priority = task.priority;
        let mut due = task.due.clone();
        // #141/#142: the EFFECTIVE post-merge values, so the cross-field
        // checks below see the same task `task_add` would have seen, whether
        // this call named the field or is only affecting it by leaving it
        // alone (a `due` change against an untouched `wait`, or vice versa).
        let mut scheduled = task.scheduled.clone();
        let mut wait = task.wait.clone();
        let mut remind_effective = task.remind.clone();
        let mut assignments: Vec<(&str, Value)> = Vec::new();
        // Set when the only sanctioned lifecycle edit — cancellation — is requested.
        let mut cancelling = false;
        // D23: the project this modify moves the task into, if any (None for an
        // unchanged or cleared project). Validated inside the write tx of `modify.rs`.
        let mut project_target: Option<String> = None;
        // D98: a `tracked` correction, resolved to whole seconds. Kept apart
        // from `assignments` because `tracked_seconds` is an INTEGER column —
        // `update_column` only knows TEXT and NULL, the shape every
        // other whitelisted field stores its value as.
        let mut new_tracked_seconds: Option<i64> = None;

        for (k, v) in set {
            match k.as_str() {
                "title" => {
                    // D36: the SAME rule `task.add` and `store.import` apply.
                    // This arm used to accept any string, so `set:{title:""}`
                    // wrote a store that exported fine and then failed its own
                    // import — D12's round trip breakable from the API.
                    // D13: `title` is deliberately NOT clearable — "a task with
                    // no title is not a task" — which the CLI enforces by
                    // leaving `title` out of `CLEARABLE`, so `--clear title`
                    // dies at parse time. `set:{title:null}` is this API's
                    // spelling of that same request, and it used to fall
                    // through to the generic wrong-type message ("send a string
                    // or omit `title`"), which describes a type mistake rather
                    // than the rule actually being enforced. A caller trying to
                    // erase a title was told nothing about erasing being the
                    // refused part. One request, one answer, on both surfaces.
                    if v.is_null() {
                        return Err(ApiError::bad_request(
                            "title cannot be cleared — a task with no title is not a task; send a new title, or cancel the task if it is not real work",
                        ));
                    }
                    let s = req_str_value("title", Some(v))?;
                    assignments.push(("title", Value::String(s)));
                }
                "priority" => {
                    if v.is_null() {
                        priority = None;
                        assignments.push(("priority", Value::Null));
                    } else {
                        let s = v
                            .as_str()
                            .ok_or_else(|| ApiError::bad_request("priority must be a string"))?;
                        let pr = Priority::parse(s).ok_or_else(|| {
                            ApiError::bad_request(format!(
                                "invalid priority: {s} (expected one of: {})",
                                Priority::accepted()
                            ))
                        })?;
                        priority = Some(pr);
                        assignments.push(("priority", Value::String(pr.as_str().to_string())));
                    }
                }
                "project" => {
                    // `project` is the only nullable field with no parser in
                    // front of it, so an empty string used to sail through and
                    // become a nameless bucket distinct from NULL. Reject it at
                    // the edge, exactly as due/scheduled/wait/estimate do, and
                    // keep `--clear project` the one way to empty the field.
                    if v.as_str().is_some_and(|s| s.trim().is_empty()) {
                        return Err(ApiError::bad_request(
                            "project cannot be empty — use `--clear project` to remove it",
                        ));
                    }
                    // D23: a move must land somewhere the project list shows,
                    // exactly as an add must. Validated in `modify.rs` inside the write
                    // transaction, not here, so a racing `project.archive`
                    // serializes against it (`null` clears and needs no check).
                    project_target = v.as_str().map(str::to_string);
                    assignments.push(("project", nullable_string(v, "project")?));
                }
                "due" => {
                    let norm = nullable_when(v, "due", now_ts)?;
                    due = norm.as_str().map(str::to_string);
                    assignments.push(("due", norm));
                }
                "scheduled" => {
                    let norm = nullable_when(v, "scheduled", now_ts)?;
                    scheduled = norm.as_str().map(str::to_string);
                    assignments.push(("scheduled", norm));
                }
                "wait" => {
                    let norm = nullable_when(v, "wait", now_ts)?;
                    wait = norm.as_str().map(str::to_string);
                    assignments.push(("wait", norm));
                }
                "estimate" => assignments.push(("estimate", nullable_duration(v, "estimate")?)),
                "tracked" => {
                    // D98: the audit's "tracked time can never be corrected"
                    // gap — a timer left running overnight banks hours onto a
                    // task with no way back once anything else is logged
                    // (`undo` reaches only the immediately preceding event).
                    // Same duration grammar `estimate` takes, but resolved to
                    // seconds rather than stored as the ISO string itself: the
                    // column is `tracked_seconds`, read back as arithmetic
                    // everywhere (`report.summary`'s `tracked_total`,
                    // `task.stop`'s running total), not as text. `null`
                    // clears it to zero — there is no "never tracked" state
                    // distinct from `PT0S`, so a cleared task reads exactly
                    // like one that was never timed.
                    new_tracked_seconds = Some(if v.is_null() {
                        0
                    } else {
                        let s = v.as_str().ok_or_else(|| {
                            ApiError::bad_request("tracked must be a string or null")
                        })?;
                        let iso = datetime::parse_duration(s)?;
                        duration_secs(&iso).ok_or_else(|| {
                            ApiError::bad_request(format!("tracked duration out of range: {s}"))
                        })?
                    });
                }
                "recurrence" => {
                    // Set a rule (validated + normalized) or clear it with null
                    // — the sanctioned "stop recurring" path (DESIGN §10, D2).
                    if v.is_null() {
                        assignments.push(("recurrence", Value::Null));
                    } else {
                        let s = v.as_str().ok_or_else(|| {
                            ApiError::bad_request("recurrence must be a string or null")
                        })?;
                        let norm = recur::rule_to_string(&recur::parse_rule(s)?);
                        assignments.push(("recurrence", Value::String(norm)));
                    }
                }
                "remind" => {
                    // Set a reminder (validated + normalized, same parser as
                    // task.add) or clear it with null — the "stop reminding me"
                    // path (§9). A relative offset re-anchors automatically when
                    // `due` changes, so it is stored symbolically, not resolved.
                    if v.is_null() {
                        remind_effective = None;
                        assignments.push(("remind", Value::Null));
                    } else {
                        let s = v.as_str().ok_or_else(|| {
                            ApiError::bad_request("remind must be a string or null")
                        })?;
                        let norm = remind::spec_to_string(&remind::parse_remind(s, now_ts)?);
                        remind_effective = Some(norm.clone());
                        assignments.push(("remind", Value::String(norm)));
                    }
                }
                "budget_tokens" => {
                    // D139. Null clears it (D13's rule: `--clear` is the only
                    // way to unset), and a negative one is refused where it is
                    // parsed rather than stored and puzzled over later (D45) —
                    // a negative threshold would make `over` true on a task
                    // nobody has spent anything on.
                    if v.is_null() {
                        assignments.push(("budget_tokens", Value::Null));
                    } else {
                        let n = v.as_i64().filter(|n| *n >= 0).ok_or_else(|| {
                            ApiError::bad_request(
                                "budget_tokens must be a non-negative integer, or null to clear",
                            )
                        })?;
                        assignments.push(("budget_tokens", json!(n)));
                    }
                }
                "status" => {
                    // `status` in a modify is NOT a general lifecycle backdoor.
                    // The only transition it may drive is cancellation (DESIGN
                    // §7: "Cancellation goes through task.modify status:cancelled").
                    // Every other target (active/done/pending/backlog) must go
                    // through task.start/stop/done so their invariants
                    // (single-active D6, completed timestamp, interval closing)
                    // are enforced — otherwise this would produce
                    // invariant-violating rows.
                    let s = v
                        .as_str()
                        .ok_or_else(|| ApiError::bad_request("status must be a string"))?;
                    let st = Status::parse(s)
                        .ok_or_else(|| ApiError::bad_request(format!("invalid status: {s}")))?;
                    if st != Status::Cancelled {
                        return Err(ApiError::bad_request(format!(
                            "status can only be set to 'cancelled' via modify; \
                             use task.start/stop/done for other transitions (got {s})"
                        )));
                    }
                    // Cancel is only valid from a non-terminal state.
                    match task.status {
                        s if s.is_open() => {}
                        other => {
                            return Err(ApiError::conflict(format!(
                                "cannot cancel {} {} task",
                                article_for_status(other),
                                other.as_str()
                            )));
                        }
                    }
                    cancelling = true;
                    assignments.push(("status", Value::String(st.as_str().to_string())));
                }
                other => {
                    return Err(ApiError::bad_request(format!(
                        "field not modifiable: {other} (modifiable: {}, move_due)",
                        Self::MODIFIABLE_FIELDS.join(", ")
                    )));
                }
            }
        }
        Ok(ModifyPlan {
            priority,
            due,
            scheduled,
            wait,
            remind_effective,
            assignments,
            cancelling,
            project_target,
            new_tracked_seconds,
        })
    }
}
