//! Fitting the answers that have no page of their own to
//! [`RESPONSE_BUDGET_BYTES`] (D332): the two reports, and whatever a write or
//! a refusal echoes back. The paged and rendered reads are cut in `mcp.rs`.

use super::*;

/// The bytes the names of a report's left-out groups may take, a sixth of the
/// budget: enough for a few hundred ordinary names, and the rest stays for the
/// groups themselves.
const OMITTED_NAMES_BYTES: usize = 4_096;

/// A name longer than this is cut in `omitted_groups`.
const OMITTED_NAME_BYTES: usize = 120;

/// The serialized size of `v`, the unit the budget counts.
fn json_size(v: &Value) -> usize {
    serde_json::to_string(v).map_or(0, |s| s.len())
}

/// `s` cut to at most `max` bytes on a character boundary.
fn prefix(s: &str, max: usize) -> &str {
    let mut end = max.min(s.len());
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Fit a report to the budget. A report has no pages, so the groups that do
/// not fit are left out and named: `groups_omitted` counts them,
/// `omitted_groups` names them as far as [`OMITTED_NAMES_BYTES`] reaches, and
/// `groups_hint` says how to read them. The groups kept are the first in the
/// report's own order, past any that is over the budget by itself.
pub(super) fn fit_report(args: &Value, first: Value) -> Value {
    if json_size(&first) <= RESPONSE_BUDGET_BYTES {
        return tool_ok(&first);
    }
    let mut base = first;
    let groups = match base["groups"].take() {
        Value::Array(groups) => groups,
        _ => Vec::new(),
    };
    // Read off the request: `report.summary` does not echo it.
    let axis = args["group_by"]
        .as_str()
        .unwrap_or(crate::engine::SUMMARY_GROUP_BY[0]);
    let small: Vec<bool> = groups
        .iter()
        .map(|g| json_size(g) <= RESPONSE_BUDGET_BYTES)
        .collect();
    let cut = |keep: usize| -> Value {
        let (mut shown, mut left) = (Vec::new(), Vec::new());
        for (g, small) in groups.iter().zip(&small) {
            if *small && shown.len() < keep {
                shown.push(g);
            } else {
                left.push(g[axis].as_str().unwrap_or_default());
            }
        }
        let mut page = base.clone();
        page["groups"] = json!(shown);
        page["groups_omitted"] = json!(left.len());
        let mut room = OMITTED_NAMES_BYTES;
        let names: Vec<String> = left
            .iter()
            .map(|name| match prefix(name, OMITTED_NAME_BYTES) {
                whole if whole.len() == name.len() => whole.to_string(),
                cut => format!("{cut}…"),
            })
            .take_while(|name| {
                let size = json!(name).to_string().len() + 1;
                let fits = size <= room;
                room = room.saturating_sub(size);
                fits
            })
            .collect();
        page["groups_hint"] = json!(report_hint(axis, &left, names.len()));
        page["omitted_groups"] = json!(names);
        page
    };
    let floor = cut(0);
    if json_size(&floor) > RESPONSE_BUDGET_BYTES {
        return too_large(
            json_size(&floor),
            "the answer's own fields, such as the echoed filter,",
            "send a shorter `filter`",
        );
    }
    // The most groups that fit, by bisection: a group's row is longer than its
    // entry among the left-out names, so an answer only grows with each one.
    let (mut best, mut lo, mut hi) = (floor, 1, small.iter().filter(|s| **s).count());
    while lo <= hi {
        let mid = lo + (hi - lo) / 2;
        let candidate = cut(mid);
        if json_size(&candidate) <= RESPONSE_BUDGET_BYTES {
            best = candidate;
            lo = mid + 1;
        } else {
            hi = mid - 1;
        }
    }
    tool_ok(&best)
}

/// How to read the groups `left` out of a report by `axis`, of which the first
/// `named` are named. The example is the first one a filter can name.
fn report_hint(axis: &str, left: &[&str], named: usize) -> String {
    let example = left
        .iter()
        .find(|name| name.len() <= OMITTED_NAME_BYTES && **name != "(none)")
        .map(|name| {
            let quoted = name.replace('\\', "\\\\").replace('"', "\\\"");
            format!(", e.g. `{axis}:\"{quoted}\"`")
        })
        .unwrap_or_default();
    let unnamed = match left.len() - named {
        0 => String::new(),
        n => format!(
            " {n} more are not named here; `tasqx_browse` `list_projects` lists every project."
        ),
    };
    format!(
        "{} groups did not fit the {RESPONSE_BUDGET_BYTES}-byte response budget. Read them by \
         naming them in `filter`{example}, joined with `or`, or send fewer `metrics` so more \
         groups fit.{unnamed}",
        left.len()
    )
}
