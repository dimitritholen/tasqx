//! `tasqx modify`.

use serde_json::{json, Value};
use tasqx_core::{datetime, ApiError};

use crate::backend::Backend;
use crate::theme::Ctx;
use crate::verbs::add::{cut_project_name, name_the_cut};
use crate::verbs::bulk::ask::{run_found, How};
use crate::verbs::bulk::choose::Choice;
use crate::verbs::bulk::pick::{pick, Picked};
use crate::verbs::bulk::{call_bulk, run_bulk_shown};
use crate::verbs::echo::read_back_or_self;
use crate::verbs::lifecycle::claim_params;
use crate::{now_ts, render, sugar, CmdOutcome};

mod several;
use several::{flags_of, nothing_to_change, refuse, Typed};

/// What `tasqx modify` was given: the task, its words and flags, the fields
/// to clear, and the D236 write guards (`--expected-rev`, `--holder`,
/// `--force-claim`).
pub(crate) struct ModifyArgs {
    pub(crate) r#ref: String,
    pub(crate) rest: Vec<String>,
    /// How many of `rest` follow the first task with no flag between.
    pub(crate) together: usize,
    pub(crate) how: How,
    pub(crate) flags: sugar::AddFlags,
    pub(crate) move_due: Option<String>,
    pub(crate) clear: Vec<String>,
    pub(crate) expected_rev: Option<i64>,
    pub(crate) holder: Option<String>,
    pub(crate) force_claim: bool,
}

/// What a `modify` changes, its words parsed.
struct Asked {
    parsed: sugar::ParsedAdd,
    move_due: Option<String>,
    clear: Vec<String>,
    expected_rev: Option<i64>,
    holder: Option<String>,
    force_claim: bool,
}

/// `tasqx modify <ref>… [words / sugar] [--flags] [--clear FIELD]…`
///
/// Every field goes through the same sugar parser and the same core
/// date/duration/recurrence/reminder parsers as `add`, so a token means the same
/// thing in both verbs. Tags do not live in the tasks row and `task.modify` has no
/// `tags` field, so they are a change of their own: with another change, or on
/// several tasks, all of it is one `task.bulk` and so one step.
pub(crate) fn run_modify(be: &mut Backend, ctx: &Ctx, args: ModifyArgs) -> CmdOutcome {
    let words = [std::slice::from_ref(&args.r#ref), &args.rest].concat();
    let (how, together) = (args.how, 1 + args.together);
    let picked = pick(be, &words, true)?;
    // Behind a filter every word is part of it, and only flags make the change.
    let inline = if picked.none {
        words.len()
    } else {
        picked.taken
    };
    let mut asked = asked_of(&words[inline..], args)?;
    let flags = how.with(flags_of(&asked));
    // Taken before the fields are moved into `set`; see `name_the_cut`.
    let cut = cut_project_name(&asked.parsed);
    let tags = sugar::checked_tags(std::mem::take(&mut asked.parsed.tags))?;
    let set = fields_of(&mut asked)?;
    let typed = Typed {
        words: &words,
        picked: &picked,
        together,
    };
    let filter = refuse(&typed, &asked, &flags)?;
    if set.is_empty() && tags.is_empty() {
        return Err(nothing_to_change(picked.none, typed.several()));
    }
    let new = (&set, &tags[..]);
    match filter {
        None if picked.tasks().len() == 1 && !picked.has_range() => {
            save_and_show(be, ctx, &picked.typed[0], new, asked)
        }
        filter => run_several(
            be,
            ctx,
            (picked, filter, how),
            &changes_of(&set, &tags, asked),
        ),
    }
    .map_err(|e| name_the_cut(e, cut.as_deref()))
}

fn run_several(
    be: &mut Backend,
    ctx: &Ctx,
    (picked, filter, how): (Picked, Option<Choice>, How),
    changes: &[(&str, Value)],
) -> CmdOutcome {
    let choice = match filter {
        Some(filter) => filter,
        None if picked.has_range() => Choice::Numbers(picked),
        None => {
            let tasks = picked.tasks();
            let sets = changes.iter().any(|(method, _)| *method == "task.modify");
            let before = match how.json || !sets {
                true => Vec::new(),
                false => as_they_are(be, &tasks),
            };
            return run_bulk_shown(be, ctx, &tasks, changes, &before);
        }
    };
    run_found(be, ctx, how, &choice, changes)
}

fn save_and_show(
    be: &mut Backend,
    ctx: &Ctx,
    task: &str,
    (set, tags): (&serde_json::Map<String, Value>, &[String]),
    asked: Asked,
) -> CmdOutcome {
    let result = save_one(be, task, (set, tags), asked)?;
    let task = with_saved_title(read_back_or_self(be, &result), &result);
    let mut set = set.clone();
    if set.remove("move_due").is_some() {
        set.insert("due".into(), result["set"]["due"].clone());
    }
    let mut text = render::modified(ctx, &task, &set, tags, crate::clock::now());
    text.push_str(&render::replaced_title(ctx, &result, &task));
    Ok((result, text))
}

fn asked_of(words: &[String], args: ModifyArgs) -> Result<Asked, ApiError> {
    let parsed = sugar::parse_add(words, args.flags, sugar::ParseContext::Modify)?;
    // Before a refusal suggests a command, which would have both in it too.
    let due = parsed.due.is_some() || args.clear.iter().any(|f| f == "due");
    if due && args.move_due.is_some() {
        return Err(ApiError::bad_request(
            "a due date is set or cleared, or moved with --move-due, not both",
        ));
    }
    Ok(Asked {
        parsed,
        move_due: args.move_due,
        clear: args.clear,
        expected_rev: args.expected_rev,
        holder: args.holder,
        force_claim: args.force_claim,
    })
}

/// The tasks that get a line of their own, for the `was` in it. One that cannot
/// be read is no error.
fn as_they_are(be: &mut Backend, tasks: &[String]) -> Vec<Value> {
    let read = |t: &String| {
        be.call("task.get", &json!({ "ref": t, "annotations_limit": 0 }))
            .ok()
    };
    tasks.iter().take(render::SHOWN).filter_map(read).collect()
}

/// The `set` of `task.modify`.
fn fields_of(asked: &mut Asked) -> Result<serde_json::Map<String, Value>, ApiError> {
    let now = now_ts();
    let p = &mut asked.parsed;
    // Clearing first, so a field named in BOTH is caught rather than resolved by
    // map-insertion order — "set it and clear it" is a mistake, not a precedence
    // question, and guessing an answer would be the un-forgiving kind of clever.
    let cleared = asked.clear.iter().map(|f| (f.clone(), Value::Null));
    let mut set: serde_json::Map<_, _> = cleared.collect();
    // Bare words are the new title; without them it stays as it is.
    if !p.title.is_empty() {
        set.insert("title".into(), json!(p.title));
    }
    let given = [
        ("project", p.project.take()),
        ("priority", p.priority.take()),
        ("due", p.due.take()),
        ("move_due", asked.move_due.take()),
        ("scheduled", p.scheduled.take()),
        ("wait", p.wait.take()),
        // Validated and normalized by the core, exactly as in task.add.
        ("recurrence", p.recurrence.take()),
        ("remind", p.remind.take()),
        ("estimate", p.estimate.take()),
        // Flags only (D98, D139): a correction has no inline sugar.
        ("tracked", p.tracked.take()),
        ("budget_tokens", p.budget_tokens.map(|n| n.to_string())),
    ];
    for (field, value) in given {
        let Some(value) = value else { continue };
        guard_set_and_clear(&set, field, &value)?;
        // An offset stays symbolic: it must re-anchor when `due` moves (§9).
        let offset = field == "remind" && value.trim_start().starts_with(['+', '-']);
        let stored = match field {
            "due" | "scheduled" | "wait" | "remind" if !offset => {
                json!(datetime::parse_when(&value, now)?)
            }
            "estimate" | "tracked" => json!(datetime::parse_duration(&value)?),
            "budget_tokens" => json!(p.budget_tokens),
            _ => json!(value),
        };
        set.insert(field.into(), stored);
    }
    Ok(set)
}

fn changes_of(
    set: &serde_json::Map<String, Value>,
    tags: &[String],
    asked: Asked,
) -> Vec<(&'static str, Value)> {
    let mut changes = Vec::new();
    if !set.is_empty() {
        let mut params = json!({ "set": set });
        claim_params(&mut params, asked.holder, asked.force_claim);
        changes.push(("task.modify", params));
    }
    if !tags.is_empty() {
        changes.push(("tag.add", json!({ "tags": tags })));
    }
    changes
}

/// Change one task, and answer as `task.modify` or `tag.add` does. A field and a
/// tag together are one step; the answer then has the tags and the last revision.
fn save_one(
    be: &mut Backend,
    task: &str,
    (set, tags): (&serde_json::Map<String, Value>, &[String]),
    asked: Asked,
) -> Result<Value, ApiError> {
    let rev = asked.expected_rev;
    let mut entry = json!({ "ref": task });
    if let Some(rev) = rev {
        entry["expected_rev"] = json!(rev);
    }
    let mut changes = changes_of(set, tags, asked);
    // `tag.add` has no `expected_rev` of its own.
    if let ([(method, params)], true) = (&mut changes[..], tags.is_empty() || rev.is_none()) {
        for (key, value) in entry.as_object().into_iter().flatten() {
            params[key] = value.clone();
        }
        return be.call(method, params);
    }
    let answer = call_bulk(be, &[entry], &changes, false).map_err(only_refusal)?;
    let row = &answer["tasks"][0];
    let mut result = row["results"][0].clone();
    if let Some(tagged) = row["results"].get(1) {
        result["tags"] = tagged["tags"].clone();
        result["_rev"] = row["_rev"].clone();
    }
    Ok(result)
}

/// The refusal of the one task of a bulk, as its own method words it.
fn only_refusal(e: ApiError) -> ApiError {
    let Some([only]) = e
        .data
        .as_ref()
        .and_then(|d| d["refused"].as_array())
        .map(Vec::as_slice)
    else {
        return e;
    };
    let message = only["message"].as_str().unwrap_or(&e.message);
    let data = Some(only["data"].clone()).filter(|d| !d.is_null());
    ApiError::new(e.code, message, data)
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
