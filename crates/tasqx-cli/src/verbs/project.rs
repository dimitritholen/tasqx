//! `tasqx init`.

use serde_json::{json, Value};

use crate::backend::Backend;
use crate::theme::Ctx;
use crate::verbs::echo::run_call;
use crate::{render, CmdOutcome};

pub(crate) fn run_init(
    be: &mut Backend,
    ctx: &Ctx,
    name: String,
    desc: Option<String>,
) -> CmdOutcome {
    let mut params = json!({ "name": name });
    if let Some(d) = desc {
        params["description"] = Value::String(d);
    }
    run_call(be, ctx, "project.create", &params, render::project_created)
}
