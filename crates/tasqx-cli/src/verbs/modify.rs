//! `tasqx modify`.

use serde_json::{json, Value};
use tasqx_core::{datetime, ApiError};

use crate::backend::Backend;
use crate::theme::Ctx;
use crate::verbs::add::{cut_project_name, name_the_cut};
use crate::verbs::echo::read_back_or_self;
use crate::verbs::lifecycle::claim_params;
use crate::{now_ts, render, sugar, CmdOutcome};

/// What `tasqx modify` was given: the task, its words and flags, the fields
/// to clear, and the D236 write guards (`--expected-rev`, `--holder`,
/// `--force-claim`).
pub(crate) struct ModifyArgs {
    pub(crate) r#ref: String,
    pub(crate) rest: Vec<String>,
    pub(crate) flags: sugar::AddFlags,
    pub(crate) clear: Vec<String>,
    pub(crate) expected_rev: Option<i64>,
    pub(crate) holder: Option<String>,
    pub(crate) force_claim: bool,
}

/// `tasqx modify <ref> [words / sugar] [--flags] [--clear FIELD]…`
///
/// Builds ONE `set` map and issues ONE `task.modify` — every field goes through
/// the same sugar parser and the same core date/duration/recurrence/reminder
/// parsers as `add`, so a token means the same thing in both verbs.
///
/// `+tag` is the one exception to one-verb-one-method: tags do not live in the
/// tasks row and `task.modify` has no `tags` field, so tags are applied with a
/// follow-up `tag.add`. Dropping them silently to preserve the purity of the
/// mapping would be the worse trade — the user typed `+tag` and meant it. They
/// are checked before the first of the two calls, so a tag that cannot be stored
/// does not leave half a change behind.
pub(crate) fn run_modify(
    be: &mut Backend,
    ctx: &Ctx,
    ModifyArgs {
        r#ref,
        rest,
        flags,
        clear,
        expected_rev,
        holder,
        force_claim,
    }: ModifyArgs,
) -> CmdOutcome {
    let parsed = sugar::parse_add(&rest, flags, sugar::ParseContext::Modify)?;
    // Taken before the fields are moved into `set`; see `name_the_cut`.
    let cut = cut_project_name(&parsed);
    let tags = sugar::checked_tags(parsed.tags)?;
    let now = now_ts();

    let mut set = serde_json::Map::new();

    // Clearing first, so a field named in BOTH is caught rather than resolved by
    // map-insertion order — "set it and clear it" is a mistake, not a precedence
    // question, and guessing an answer would be the un-forgiving kind of clever.
    for field in &clear {
        set.insert(field.clone(), Value::Null);
    }

    // Leftover bare words are the new title. An explicit empty title can't be
    // expressed (and shouldn't be): no words means "leave the title alone".
    if !parsed.title.is_empty() {
        set.insert("title".into(), Value::String(parsed.title.clone()));
    }
    if let Some(p) = parsed.project {
        guard_set_and_clear(&set, "project", &p)?;
        set.insert("project".into(), Value::String(p));
    }
    if let Some(p) = parsed.priority {
        guard_set_and_clear(&set, "priority", &p)?;
        set.insert("priority".into(), Value::String(p));
    }
    for (field, when) in [
        ("due", parsed.due),
        ("scheduled", parsed.scheduled),
        ("wait", parsed.wait),
    ] {
        if let Some(when) = when {
            guard_set_and_clear(&set, field, &when)?;
            set.insert(field.into(), datetime::parse_when(&when, now)?.into());
        }
    }
    if let Some(r) = parsed.recurrence {
        guard_set_and_clear(&set, "recurrence", &r)?;
        // Validated + normalized by the core, exactly as in task.add.
        set.insert("recurrence".into(), Value::String(r));
    }
    // Stays symbolic: an offset must re-anchor when `due` moves (§9).
    if let Some(r) = parsed.remind {
        guard_set_and_clear(&set, "remind", &r)?;
        set.insert("remind".into(), Value::String(r));
    }
    if let Some(e) = parsed.estimate {
        guard_set_and_clear(&set, "estimate", &e)?;
        set.insert(
            "estimate".into(),
            Value::String(datetime::parse_duration(&e)?),
        );
    }
    // `parsed.tracked` is always `flags.tracked` verbatim (D98): a correction
    // is meaningful only on an existing task, so it has no inline sugar and
    // `run_add` always passes `None`.
    if let Some(t) = parsed.tracked {
        guard_set_and_clear(&set, "tracked", &t)?;
        set.insert(
            "tracked".into(),
            Value::String(datetime::parse_duration(&t)?),
        );
    }

    // D139, the same shape as `tracked` above: flag-only, so `run_add` passes
    // `None` and the scanner never fills it.
    if let Some(n) = parsed.budget_tokens {
        guard_set_and_clear(&set, "budget_tokens", &n.to_string())?;
        set.insert("budget_tokens".into(), json!(n));
    }

    if set.is_empty() && tags.is_empty() {
        return Err(ApiError::bad_request(
            "modify needs something to change — a title, inline sugar (due:friday, !high, \
             +tag, est:4h), a flag, or --clear <field>",
        ));
    }

    let mut result = Value::Null;
    if !set.is_empty() {
        let mut params = json!({ "ref": r#ref, "set": Value::Object(set.clone()) });
        if let Some(rev) = expected_rev {
            params["expected_rev"] = Value::from(rev);
        }
        claim_params(&mut params, holder, force_claim);
        result = be
            .call("task.modify", &params)
            .map_err(|e| name_the_cut(e, cut.as_deref()))?;
    }

    // Tags: a second call, and deliberately AFTER the modify — if the modify is
    // rejected (bad value, or a lost `expected_rev` race) nothing at all should
    // have happened, and a tag applied first would survive the failure.
    if !tags.is_empty() {
        result = add_tags(be, &r#ref, &tags, result)?;
    }

    let task = with_saved_title(read_back_or_self(be, &result), &result);
    let mut text = render::modified(ctx, &task, &set, &tags, crate::clock::now());
    text.push_str(&render::replaced_title(ctx, &result, &task));
    Ok((result, text))
}

/// Add `tags`, and put them in the `saved` result of the `task.modify` before it,
/// which is null when there was none.
fn add_tags(
    be: &mut Backend,
    task: &str,
    tags: &[String],
    mut saved: Value,
) -> Result<Value, ApiError> {
    let added = be
        .call("tag.add", &json!({ "ref": task, "tags": tags }))
        .map_err(|e| name_the_saved(e, &saved))?;
    if saved.is_null() {
        return Ok(added);
    }
    if let Some(tags) = added.get("tags") {
        saved["tags"] = tags.clone();
    }
    Ok(saved)
}

/// `task` with the title this command stored. The read after the write can fail,
/// or find the title that another writer gave the task since. Then the revision
/// is that of this command's write too: with the newer one, `--expected-rev`
/// would overwrite an edit that the card did not show.
fn with_saved_title(mut task: Value, result: &Value) -> Value {
    if let Some(title) = result["set"].get("title") {
        if task["title"] != *title {
            task["_rev"] = result["_rev"].clone();
        }
        task["title"] = title.clone();
    }
    task
}

/// The error of a `tag.add` that came after a `task.modify` which was stored:
/// it has to say so, because no card is printed. A daemon that did not answer in
/// time can have stored the tags, so it does not say that they are missing.
fn name_the_saved(e: ApiError, result: &Value) -> ApiError {
    if result.is_null() {
        return e;
    }
    let title = match (result["set"]["title"].as_str(), &result["previous_title"]) {
        (Some(new), Value::String(old)) => format!(" The title is now {new:?}, it was {old:?}."),
        _ => String::new(),
    };
    ApiError::new(
        e.code,
        format!(
            "{} — the tag update could not be confirmed, but the other changes were saved.{title}",
            e.message
        ),
        e.data,
    )
}

/// Reject "set X and clear X in one command". Both were typed on purpose and
/// they contradict; picking a winner would silently discard half the intent.
pub(crate) fn guard_set_and_clear(
    set: &serde_json::Map<String, Value>,
    field: &str,
    value: &str,
) -> Result<(), ApiError> {
    if set.get(field) == Some(&Value::Null) {
        return Err(ApiError::bad_request(format!(
            "cannot both set and clear `{field}` (got --clear {field} and a value of {value:?})"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
