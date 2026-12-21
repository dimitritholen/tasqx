//! Fitting the answers that have no page of their own to
//! [`RESPONSE_BUDGET_BYTES`] (D332): the two reports and what a refusal
//! quotes. What a write echoes back is fitted in `echo.rs`, a stored body in
//! `cut_body.rs`, the paged and rendered reads in `fit_list.rs`,
//! `fit_task.rs` and `fit_brief.rs`.
//!
//! The budget is about what the model reads, so it counts the decoded text
//! blocks of an answer, a success and a refusal alike.

use serde_json::{json, Value};

use super::answer::{too_large, tool_ok};
use super::limits::RESPONSE_BUDGET_BYTES;

/// The bytes the names of a report's left-out groups may take, a sixth of the
/// budget: enough for a few hundred ordinary names, and the rest stays for the
/// groups themselves.
const OMITTED_NAMES_BYTES: usize = 4_096;

/// A name longer than this is cut in `omitted_groups`.
const OMITTED_NAME_BYTES: usize = 120;

/// The bytes of `v` as the JSON text block that carries it.
pub(super) fn json_size(v: &Value) -> usize {
    serde_json::to_string(v).map_or(0, |s| s.len())
}

/// An id as a caller writes it: a string bare, a number as its digits.
pub(super) fn plain(id: &Value) -> String {
    id.as_str().map_or_else(|| id.to_string(), str::to_string)
}

/// `s` cut to at most `max` bytes on a character boundary.
fn prefix(s: &str, max: usize) -> &str {
    let mut end = max.min(s.len());
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// The JSON API call that answers whole what this transport could not, as an
/// instruction: the envelope `tasqx api` reads on stdin. Params too long to
/// repeat are described instead.
pub(super) fn api_call(method: &str, params: &Value) -> String {
    let envelope = json!({ "tasqx": "1", "method": method, "params": params }).to_string();
    if envelope.len() > 1_024 {
        return format!("call `tasqx api` with method `{method}` and these same arguments");
    }
    format!("send `{envelope}` to `tasqx api` on stdin")
}

/// Fit a report to the budget. A report has no pages, so the groups that do
/// not fit are left out and named: `groups_omitted` counts them,
/// `omitted_groups` names them as far as [`OMITTED_NAMES_BYTES`] reaches, and
/// `groups_hint` says how to read them. Each group is tried on its own in the
/// report's order, so one that does not fit never hides the ones after it.
pub(super) fn fit_report(method: &str, args: &Value, mut report: Value) -> Value {
    if json_size(&report) <= RESPONSE_BUDGET_BYTES {
        return tool_ok(&report);
    }
    let groups = match report["groups"].take() {
        Value::Array(groups) => groups,
        _ => Vec::new(),
    };
    let page = |kept: &[bool]| report_page(method, args, &report, &groups, kept);
    let mut kept = vec![false; groups.len()];
    let frame = json_size(&page(&kept));
    let Some(mut room) = RESPONSE_BUDGET_BYTES.checked_sub(frame) else {
        let lever = format!("send a shorter `filter`, or {}", api_call(method, args));
        return too_large(
            frame,
            "the report's own fields, such as the echoed filter,",
            &lever,
        );
    };
    for (group, kept) in groups.iter().zip(&mut kept) {
        // A comma goes with every group.
        let size = json_size(group) + 1;
        if size <= room {
            room -= size;
            *kept = true;
        }
    }
    let mut fitted = page(&kept);
    // Other groups are named once some are kept, and their names may be longer.
    while json_size(&fitted) > RESPONSE_BUDGET_BYTES {
        let Some(last) = kept.iter().rposition(|k| *k) else {
            break;
        };
        kept[last] = false;
        fitted = page(&kept);
    }
    tool_ok(&fitted)
}

/// `report` with the `kept` groups, the others named.
fn report_page(
    method: &str,
    args: &Value,
    report: &Value,
    groups: &[Value],
    kept: &[bool],
) -> Value {
    // Read off the request: `report.summary` does not echo it.
    let axis = args["group_by"]
        .as_str()
        .unwrap_or(crate::engine::SUMMARY_GROUP_BY[0]);
    let of = |wanted: bool| {
        groups
            .iter()
            .zip(kept)
            .filter(move |(_, kept)| **kept == wanted)
            .map(|(group, _)| group)
    };
    let left: Vec<&str> = of(false)
        .map(|g| g[axis].as_str().unwrap_or_default())
        .collect();
    let named = omitted_names(&left);
    let mut page = report.clone();
    page["groups"] = of(true).cloned().collect();
    page["groups_omitted"] = json!(left.len());
    page["groups_hint"] = json!(report_hint(method, args, axis, &left, named.len()));
    page["omitted_groups"] = json!(named);
    page
}

/// The first of the names in `left` that fit [`OMITTED_NAMES_BYTES`], a long
/// one shortened and ending in `…`.
fn omitted_names(left: &[&str]) -> Vec<String> {
    let mut room = OMITTED_NAMES_BYTES;
    left.iter()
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
        .collect()
}

/// How to read the groups `left` out of a report by `axis`, of which the first
/// `named` are named. The example is the first one a filter can name, inside
/// the caller's own filter.
fn report_hint(method: &str, args: &Value, axis: &str, left: &[&str], named: usize) -> String {
    let own = match args["filter"].as_str().map(str::trim) {
        None | Some("") => String::new(),
        Some(own) if own.len() > 512 => "(<your filter>) and ".to_string(),
        Some(own) => format!("({own}) and "),
    };
    let short = |name: &&&str| name.len() <= OMITTED_NAME_BYTES;
    let example = left
        .iter()
        .find(|name| short(name) && **name != "(none)")
        .map(|name| {
            let quoted = name.replace('\\', "\\\\").replace('"', "\\\"");
            format!(", e.g. `{own}{axis}:\"{quoted}\"`")
        })
        .unwrap_or_default();
    let shortened = match left[..named].iter().filter(|name| !short(name)).count() {
        0 => String::new(),
        n => format!(
            " {n} of the names are shortened, ending in `…`; a filter takes the whole name."
        ),
    };
    let unnamed = match left.len() - named {
        0 => String::new(),
        n => format!(" {n} more are not named here."),
    };
    format!(
        "{} groups did not fit the {RESPONSE_BUDGET_BYTES}-byte response budget.{shortened}{unnamed} \
         Read them here by naming some in `filter`{example}, or send fewer `metrics`. For every \
         group whole, one too large for this tool included, {}.",
        left.len(),
        api_call(method, args)
    )
}

/// `s` within about `cap` bytes: its start and its end around how much was
/// left out. Both ends, because a refusal quotes the argument in the middle
/// and says what it takes at the end.
pub(super) fn cut_middle(s: &str, cap: usize) -> String {
    if s.len() <= cap {
        return s.to_string();
    }
    let head = prefix(s, cap / 2);
    let mut from = s.len() - cap / 2;
    while !s.is_char_boundary(from) {
        from += 1;
    }
    let left_out = from - head.len();
    format!("{head}…[{left_out} bytes left out]…{}", &s[from..])
}

/// `, N of them failed`, for a list of checks that holds failed ones: a failed
/// check is never left out without a word.
pub(super) fn failed_note(checks: &Value) -> String {
    let rows = checks.as_array().map_or(&[][..], Vec::as_slice);
    match rows.iter().filter(|c| c["state"] == "failed").count() {
        0 => String::new(),
        n => format!(", {n} of them failed"),
    }
}
