//! `tasqx report`: its arguments, the summary and the HTML page.

use std::path::PathBuf;

use serde_json::{json, Value};
use tasqx_core::datetime::{self, Side};
use tasqx_core::{ApiError, Engine};

use crate::backend::Backend;
use crate::theme::Ctx;
use crate::{html, now_ts, render, CmdOutcome};

/// Build the `report.summary` params from the CLI's positional args plus the
/// `--all`/`--since`/`--until` flags. Split out of [`run_report`] so the
/// CLI→core contract can be asserted without standing up a backend.
///
/// `since`/`until` window WHEN the tracked time or token spend happened
/// (D97) — a different axis from the `completed.after:`/`completed.before:`
/// terms `rest` may carry, which window by task completion date instead.
/// Resolved through the one date parser every other date-shaped flag already
/// uses, at the real call-time `now` (D33), so `tasqx report --since -7d`
/// fails with a nameable message rather than a round trip to the engine.
pub(crate) fn report_params(
    args: &[String],
    all: bool,
    since: Option<String>,
    until: Option<String>,
    now: jiff::Timestamp,
) -> Result<Value, ApiError> {
    // First token, if a known group_by keyword, selects grouping; the rest is
    // the filter. Otherwise everything is the filter (group_by defaults).
    let mut group_by = tasqx_core::engine::SUMMARY_GROUP_BY[0].to_string();
    let mut rest: &[String] = args;
    if let Some(first) = args.first() {
        // The engine's own list, not a third copy. The MCP schema already
        // renders from this const; the CLI hard-coded the same three names, so
        // adding a fourth axis would have made the API accept it and the CLI
        // silently treat it as a filter token instead.
        if tasqx_core::engine::SUMMARY_GROUP_BY.contains(&first.as_str()) {
            group_by = first.clone();
            rest = &args[1..];
        } else if !first.chars().any(|c| ":+-@".contains(c)) {
            // Finding #11 (audit-2026-09): a bare word carrying no filter
            // sigil is a group_by ATTEMPT, not a filter term that happens to
            // be spelled wrong — `tasqx report tags` used to fall straight
            // into the filter parser and get back a wall of filter grammar
            // that never mentions grouping at all. Diagnose it here, naming
            // the three real axes, before the filter parser ever sees it. A
            // token that DOES look like filter syntax (`project:x`, `+api`,
            // `-tag`, `@working`) still falls through unchanged.
            return Err(ApiError::bad_request(format!(
                "unknown group_by {first:?} (expected {})",
                tasqx_core::engine::SUMMARY_GROUP_BY.join(", ")
            )));
        }
    }
    // D210: a bare word is a title term, so a SECOND axis name in the filter
    // (`report project priority`) would quietly narrow the report to titles
    // containing it. The axis is only legal as the first word; refuse the rest.
    if let Some(w) = rest
        .iter()
        .find(|w| tasqx_core::engine::SUMMARY_GROUP_BY.contains(&w.as_str()))
    {
        return Err(ApiError::bad_request(format!(
            "{w:?} is a group_by axis, and a report groups by one axis, as the first word; \
             to match titles containing {w:?} write title:{w}"
        )));
    }
    // Same reasoning as `group_by` above, and the same constant pattern:
    // `SUMMARY_METRICS` exists to stop the CLI keeping a private second copy of
    // this list. It had one anyway, sitting three lines from the import — so a
    // fifth metric would have reached the JSON API and the MCP schema while
    // `tasqx report` silently kept asking for four.
    let mut params = json!({
        "group_by": group_by,
        "metrics": tasqx_core::engine::SUMMARY_METRICS,
    });
    if !rest.is_empty() {
        params["filter"] = Value::String(tasqx_core::filter::from_argv(rest));
    }
    // Sent only when set: core already defaults `all` to false, and an explicit
    // `false` would be the same thing said twice.
    if all {
        params["all"] = Value::Bool(true);
    }
    if let Some(s) = since {
        params["since"] = Value::String(datetime::parse_moment(&s, now, Side::Start)?.to_string());
    }
    if let Some(u) = until {
        params["until"] = Value::String(datetime::parse_moment(&u, now, Side::End)?.to_string());
    }
    Ok(params)
}

/// What `tasqx report` was given, for the terminal report.
#[derive(Default)]
pub(crate) struct ReportArgs {
    pub(crate) args: Vec<String>,
    pub(crate) all: bool,
    pub(crate) since: Option<String>,
    pub(crate) until: Option<String>,
    pub(crate) metrics: Option<Vec<String>>,
    pub(crate) outcomes: bool,
}

pub(crate) fn run_report(
    be: &mut Backend,
    ctx: &Ctx,
    ReportArgs {
        args,
        all,
        since,
        until,
        metrics,
        outcomes,
    }: ReportArgs,
) -> CmdOutcome {
    let mut params = report_params(&args, all, since, until, now_ts())?;
    let group_by = params["group_by"]
        .as_str()
        .unwrap_or(tasqx_core::engine::SUMMARY_GROUP_BY[0])
        .to_string();
    if outcomes {
        // `report_params` seeds `metrics` with `SUMMARY_METRICS`, which is the
        // other method's vocabulary — sent here it would be refused by name
        // (D34), so it is dropped rather than translated. Omitting `metrics`
        // is what asks `report.outcomes` for all of its own, which is the
        // intended reading of the report anyway (D137). `all` is rejected at
        // the clap layer, so nothing removes it here.
        if let Some(obj) = params.as_object_mut() {
            obj.remove("metrics");
        }
        let result = be.call("report.outcomes", &params)?;
        let text = render::outcomes(ctx, &result, &group_by);
        return Ok((result, text));
    }
    let result = be.call("report.summary", &params)?;
    let text = render::report(ctx, &result, &group_by, metrics.as_deref());
    Ok((result, text))
}

/// `tasqx report --html`: write the self-contained HTML review.
///
/// The scope comes from [`report_params`] — the SAME builder the terminal path
/// uses — so the two output modes of one command cannot answer different
/// questions again. `since`/`until` resolve through the same date grammar,
/// and on the page they are its period (D212).
///
/// The page is grouped by project, because a project row is what scopes it;
/// a `status` or `priority` axis is refused rather than drawn as projects.
pub(crate) fn run_html_report(
    engine: &Engine,
    ctx: &Ctx,
    args: Vec<String>,
    (since, until): (Option<String>, Option<String>),
    opts: html::Options,
    out: Option<String>,
) -> CmdOutcome {
    let params = report_params(&args, opts.all, since, until, now_ts())?;
    if params["group_by"] != "project" {
        return Err(ApiError::bad_request(format!(
            "the HTML report is grouped by project, which is what scopes the page; drop {:?}, or use the terminal `tasqx report` for that axis",
            params["group_by"].as_str().unwrap_or_default()
        )));
    }
    let doc = html::generate(engine, &ctx.theme, &params, opts)?;
    match out {
        Some(path) => {
            if let Some(parent) = PathBuf::from(&path).parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            match std::fs::write(&path, &doc) {
                // The machine-relevant fact of this mode is where the file landed
                // — the one thing a script needs in order to do anything next.
                Ok(()) => Ok((
                    json!({ "path": path, "bytes": doc.len() }),
                    format!("Wrote self-contained HTML report → {path}\n"),
                )),
                Err(e) => Err(ApiError::internal(format!("cannot write {path}: {e}"))),
            }
        }
        None => Ok((
            json!({ "path": Value::Null, "bytes": doc.len(), "html": doc.clone() }),
            doc,
        )),
    }
}
