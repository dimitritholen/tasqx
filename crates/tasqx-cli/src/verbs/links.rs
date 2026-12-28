//! `tasqx tag`, `untag`, `dep` and `undep`: what a task is linked to.

use serde_json::json;
use tasqx_core::ApiError;

use crate::backend::Backend;
use crate::theme::Ctx;
use crate::verbs::bulk::pick::{pick, Picked};
use crate::verbs::bulk::run_bulk;
use crate::verbs::bulk::suggest::{command, is_filter, no_filter, whole_id};
use crate::verbs::echo::echo_write;
use crate::{render, sugar, CmdOutcome};

/// `tasqx tag` / `tasqx untag`, the two spellings of one params shape.
///
/// One function for both, the way [`run_dep`] serves `dep`/`undep`: the params
/// are identical and only the method name differs, so two copies would be two
/// places for the tag normalisation to fall out of step.
///
/// The words go through [`sugar::tag_arguments`] and not straight onto the wire,
/// which is what makes `tasqx tag 42 +api` and `tasqx modify 42 +api` name the
/// same tag. Sending `+api` verbatim would have created a tag literally called
/// `+api`, invisible next to the `api` the sugar path writes and unreachable by
/// the `+api` filter token.
pub(crate) fn run_tag(
    be: &mut Backend,
    ctx: &Ctx,
    method: &str,
    r#ref: String,
    tags: &[String],
) -> CmdOutcome {
    let verb = match method {
        "tag.add" => "tag",
        _ => "untag",
    };
    let words = [std::slice::from_ref(&r#ref), tags].concat();
    if is_filter(&r#ref) && r#ref.parse::<i64>().is_err() {
        return Err(no_filter(&words[..1], &[]));
    }
    let picked = pick(be, &words)?;
    let tasks = picked.tasks();
    let tags = &words[picked.taken..];
    if tags.is_empty() {
        return Err(no_tag(verb, picked));
    }
    whole_id(&picked, &command(verb, &tasks, tags, &[]))?;
    let names = sugar::tag_arguments(tags)?;
    let [task] = &tasks[..] else {
        return run_bulk(be, ctx, &tasks, &[(method, json!({ "tags": names }))]);
    };
    let change = match method {
        "tag.add" => render::Change::Added,
        _ => render::Change::Removed,
    };
    echo_write(
        be,
        method,
        &json!({ "ref": task, "tags": names }),
        |_, r, t, now| render::tag_changed(ctx, r, t, change, &names, now),
    )
}

/// `tag 2 2026`: the last number can have been meant as the tag.
fn no_tag(verb: &str, mut picked: Picked) -> ApiError {
    let last = picked.typed.pop().unwrap_or_default();
    let tasks = picked.tasks();
    if tasks.is_empty() || last.parse::<i64>().is_err() {
        return ApiError::bad_request(
            "no tag is named, only tasks — name the tag after the last task",
        );
    }
    let tag = [format!("+{last}")];
    ApiError::bad_request(format!(
        "no tag is named, only tasks — name the tag after them. A tag of digits needs its plus: \
         `{}`",
        command(verb, &tasks, &tag, &[])
    ))
}

pub(crate) fn run_dep(
    be: &mut Backend,
    ctx: &Ctx,
    method: &str,
    r#ref: String,
    depends_on: String,
) -> CmdOutcome {
    let change = match method {
        "dependency.add" => render::Change::Added,
        _ => render::Change::Removed,
    };
    echo_write(
        be,
        method,
        &json!({ "ref": r#ref, "depends_on": depends_on }),
        |_, r, t, now| render::dep_changed(ctx, r, t, change, &depends_on, now),
    )
}
