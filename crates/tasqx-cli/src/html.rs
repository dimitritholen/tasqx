//! Self-contained HTML report (DESIGN.md §8, D212).
//!
//! One file: inline `<style>`, inline SVG, a system-font stack, one inline
//! script — zero external requests. It leads with what changed in a period
//! (a band of five numbers against the span before it), then a standup, a
//! per-project grid whose rows scope the page, a net-flow chart, outcomes and
//! a search over every task in scope.
//!
//! Every number is computed here in Rust from pure core reads
//! (`store.export`, `report.outcomes`, `task.list`) and rendered into the
//! markup — once for the whole report and once per project. The script picks
//! which of those blocks shows, searches a compact index of the tasks and
//! opens a task in an overlay; it never aggregates (D116's ruling against a
//! second roll-up in the browser).

use std::collections::HashSet;

use jiff::Timestamp;
use serde_json::{json, Value};
use tasqx_core::{dispatch, ApiError, Engine};

use crate::chart;
use crate::html::model::Model;
use crate::html::page::Page;
use crate::html::period::Period;
use crate::html::values::array_at;
use crate::theme::Theme;

mod band;
pub(crate) mod board;
#[cfg(test)]
pub(crate) mod guard;
mod model;
mod net_flow;
mod outcomes;
mod page;
mod palette;
mod period;
mod projects;
mod questions;
mod script;
mod search;
mod standup;
mod style;
mod values;
mod words;

pub(crate) use palette::{contrast_ratio, palette, relative_luminance};
#[cfg(test)]
use script::SCRIPT;
pub(crate) use values::{esc, humanize_iso};

/// Newest annotations embedded per task under `--with-notes`, and the
/// characters kept of each.
const ANNOTATIONS_PER_TASK: usize = 3;
const ANNOTATION_CHARS: usize = 2000;
/// Weekly bins the chart and the sparklines draw at most; a younger store
/// draws fewer, so no bin predates the store.
const MAX_BINS: i64 = 26;
/// Bins the phone-width chart keeps, newest last.
const NARROW_BINS: usize = 13;
/// Rows a standup list shows before "+N more".
const STANDUP_ROWS: usize = 6;
/// The inline script's ceiling in bytes, so growth is a red test rather than
/// a slow drift.
#[cfg(test)]
const SCRIPT_BUDGET: usize = 8 * 1024;

/// What `report --html` embeds beyond the default page.
#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    /// `--with-notes`: annotation bodies go into the file, behind a toggle.
    pub with_notes: bool,
    /// `--all`: cancelled tasks join the search index.
    pub all: bool,
}

/// `params` is the SAME payload the terminal `tasqx report` builds in
/// `report_params`, so a filter scopes both modes alike; `filter`, `since` and
/// `until` are read back out of it. Here `since`/`until` are the page's
/// period (D212), resolved to instants already.
pub fn generate(
    engine: &Engine,
    theme: &Theme,
    params: &Value,
    opts: Options,
) -> Result<String, ApiError> {
    generate_at(engine, theme, params, opts, crate::clock::now())
}

/// [`generate`] at an injected `now`, so a fixture renders the same page on
/// any calendar day.
fn generate_at(
    engine: &Engine,
    theme: &Theme,
    params: &Value,
    opts: Options,
    now: Timestamp,
) -> Result<String, ApiError> {
    let filter = params.get("filter").and_then(Value::as_str);
    let period = Period::new(params, now)?;
    let export = dispatch(engine, "store.export", &scoped(json!({}), filter))?;
    // The engine's own outcomes over the same period, so every figure in that
    // section is the one `report --outcomes --since … --until …` prints.
    let outcomes = dispatch(
        engine,
        "report.outcomes",
        &scoped(
            json!({
                "group_by": "project",
                "since": period.since.to_string(),
                "until": period.until.to_string(),
            }),
            filter,
        ),
    )?;
    // Blocked and startable are the engine's answers, not a re-derivation.
    let blocked = short_ids(engine, filter, "@blocked")?;
    let working = short_ids(engine, filter, "@working")?;
    let members = chart::members_of(&export, period::day_of(now));
    let model = Model::new(&export, &members, &blocked, &working, now, period);
    let page = Page {
        theme,
        filter,
        opts,
        m: &model,
        outcomes: &outcomes,
    };
    Ok(page.render())
}

/// Add `filter` to a params object, or leave it absent. Absent, not `null`:
/// core reads a missing key as "no filter" and would reject a null.
fn scoped(mut params: Value, filter: Option<&str>) -> Value {
    if let Some(f) = filter {
        params["filter"] = Value::String(f.to_string());
    }
    params
}

/// Every short id `task.list` answers for `extra` ANDed with the report's
/// filter, page by page. Parenthesised because the DSL has `or`.
fn short_ids(engine: &Engine, filter: Option<&str>, extra: &str) -> Result<HashSet<i64>, ApiError> {
    let f = match filter {
        Some(f) => format!("({f}) and {extra}"),
        None => extra.to_string(),
    };
    let mut out = HashSet::new();
    let mut offset = 0u64;
    loop {
        let page = dispatch(
            engine,
            "task.list",
            &json!({ "filter": f, "fields": ["short_id"], "offset": offset,
                     "limit": tasqx_core::engine::task::MAX_TASK_LIST_LIMIT }),
        )?;
        out.extend(
            array_at(&page, "tasks")
                .iter()
                .filter_map(|t| t.get("short_id").and_then(Value::as_i64)),
        );
        match page.get("next_offset").and_then(Value::as_u64) {
            Some(next) if next > offset => offset = next,
            _ => return Ok(out),
        }
    }
}

#[cfg(test)]
mod surface_tests;
#[cfg(test)]
mod tests;
