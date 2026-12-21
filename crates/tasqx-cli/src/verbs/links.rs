//! `tasqx tag`, `untag`, `dep` and `undep`: what a task is linked to.

use serde_json::json;

use crate::backend::Backend;
use crate::theme::Ctx;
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
    let names = sugar::tag_arguments(tags)?;
    let change = match method {
        "tag.add" => render::Change::Added,
        _ => render::Change::Removed,
    };
    echo_write(
        be,
        method,
        &json!({ "ref": r#ref, "tags": names }),
        |_, r, t, now| render::tag_changed(ctx, r, t, change, &names, now),
    )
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
