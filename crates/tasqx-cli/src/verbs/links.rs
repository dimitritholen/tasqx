//! `tasqx tag`, `untag`, `dep` and `undep`: what a task is linked to.

use serde_json::json;
use tasqx_core::ApiError;

use crate::backend::Backend;
use crate::theme::Ctx;
use crate::verbs::bulk::pick::{pick, range};
use crate::verbs::bulk::run_bulk;
use crate::verbs::bulk::suggest::{command, filtered, is_filter};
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
    let number = r#ref.parse::<i64>().is_ok();
    if !number && (is_filter(&r#ref) || range(&r#ref).is_some()) {
        return Err(only_numbers(verb, &r#ref, tags));
    }
    let picked = pick(be, &words, false)?;
    let tasks = picked.tasks();
    let tags = &words[picked.taken..];
    if tags.is_empty() {
        return Err(no_tag(verb, be, &words));
    }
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

/// After a filter nothing would tell its words from the tags.
fn only_numbers(verb: &str, first: &String, tags: &[String]) -> ApiError {
    let flag = |tag: &String| {
        let name = tag.strip_prefix('+').unwrap_or(tag);
        ("tag".to_string(), Some(name.to_string()))
    };
    let names: Vec<_> = tags.iter().map(flag).collect();
    // In `tag +old +new` the second can be a part of the filter or the tag.
    let filters = std::iter::once(first).chain(tags);
    let unclear = filters.filter(|word| is_filter(word)).count() > 1;
    let way = match verb {
        "tag" if unclear => ". `modify` can tag the tasks of a filter: the filter first, and then \
             `--tag` with each new tag"
            .to_string(),
        "tag" => format!(
            ". `modify` can tag the tasks of a filter or a range{}",
            filtered("modify", std::slice::from_ref(first), &names)
        ),
        _ => String::new(),
    };
    ApiError::bad_request(format!(
        "{verb} takes the numbers of the tasks, not a range or a filter{way}"
    ))
}

/// `tag 2 2026`: the last number can have been meant as the tag.
fn no_tag(verb: &str, be: &mut Backend, words: &[String]) -> ApiError {
    let meant = match words {
        [tasks @ .., last] if !tasks.is_empty() => match pick(be, tasks, false) {
            Ok(tasks) => command(verb, &tasks.tasks(), &[format!("+{last}")], &[]),
            Err(e) => return e,
        },
        _ => String::new(),
    };
    ApiError::bad_request(format!(
        "no tag is named, only tasks — name the tag after them. A tag of digits needs its plus\
         {meant}"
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
