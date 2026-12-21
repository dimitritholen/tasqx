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
pub(super) fn json_size(v: &Value) -> usize {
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

/// How long a string and a list may be in an echo that has to shrink, tried in
/// order until the answer fits. Strings go first: one huge value is what an
/// echo is over by, and a list that stays whole keeps every id in it.
const ECHO_CAPS: &[(usize, usize)] = &[
    (8_192, usize::MAX),
    (2_048, usize::MAX),
    (512, usize::MAX),
    (128, usize::MAX),
    (128, 64),
    (128, 8),
    (80, 0),
];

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

/// `v` with each string within `string` bytes and each list within `list`
/// entries, at any depth.
fn shrink(v: &Value, string: usize, list: usize) -> Value {
    match v {
        Value::String(s) => json!(cut_middle(s, string)),
        Value::Array(rows) => rows
            .iter()
            .take(list)
            .map(|r| shrink(r, string, list))
            .collect(),
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, v)| (k.clone(), shrink(v, string, list)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// The last check on every tool answer (D332): whatever its own path did not
/// fit is cut here, so no answer passes the budget. An answer that fits, which
/// is every ordinary one, is returned as it is.
///
/// What reaches this is an echo: a write that answers with the name or body it
/// stored, or a refusal that quotes an argument. A caller who raised
/// `max_body_bytes` past the default asked for the bytes on purpose (D148) and
/// is answered as asked.
pub(super) fn fit_answer(args: &Value, answer: Value) -> Value {
    if answer["isError"] == json!(true) {
        return fit_refusal(answer);
    }
    let raised = args["max_body_bytes"]
        .as_u64()
        .is_some_and(|n| n > ANNOTATION_BODY_CAP);
    let texts: Vec<&str> = answer["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|block| block["text"].as_str())
        .collect();
    if raised || texts.iter().map(|t| t.len()).sum::<usize>() <= RESPONSE_BUDGET_BYTES {
        return answer;
    }
    // The JSON block, when there is one, is the last; a view may lead it.
    let echo = texts
        .last()
        .and_then(|t| serde_json::from_str::<Value>(t).ok())
        .filter(Value::is_object);
    let views = &texts[..texts.len() - usize::from(echo.is_some())];
    let room = match echo {
        Some(_) => RESPONSE_BUDGET_BYTES / 2,
        None => RESPONSE_BUDGET_BYTES,
    } / views.len().max(1);
    let mut blocks: Vec<String> = views.iter().map(|view| cut_view(view, room)).collect();
    if let Some(echo) = echo {
        let room = RESPONSE_BUDGET_BYTES - blocks.iter().map(String::len).sum::<usize>();
        blocks.push(cut_echo(&echo, room));
    }
    // Only the text changes: `isError: false` stays, as on an answer that fits.
    let mut answer = answer;
    answer["content"] = blocks
        .into_iter()
        .map(|text| json!({ "type": "text", "text": text }))
        .collect();
    answer
}

/// A refusal within the budget, counted over both places it says the same
/// thing in: the text block and `structuredContent`.
fn fit_refusal(answer: Value) -> Value {
    if json_size(&answer) <= RESPONSE_BUDGET_BYTES {
        return answer;
    }
    ECHO_CAPS
        .iter()
        .map(|(string, list)| {
            // `content` is this server's own one-block list, never cut as one.
            let mut cut = shrink(&answer, *string, usize::MAX);
            cut["structuredContent"] = shrink(&answer["structuredContent"], *string, *list);
            cut
        })
        .find(|cut| json_size(cut) <= RESPONSE_BUDGET_BYTES)
        .unwrap_or_else(|| {
            let code = answer.pointer("/structuredContent/error/code");
            tool_error(
                code.and_then(Value::as_str).unwrap_or("bad_request"),
                cut_middle(
                    answer["content"][0]["text"].as_str().unwrap_or_default(),
                    512,
                ),
            )
        })
}

/// A rendered view within `room` bytes, ending on a line that says it was cut.
fn cut_view(view: &str, room: usize) -> String {
    const NOTE: &str = "…\n\n_Cut here to fit this tool's response budget. The store is whole: \
                        read the rest with a narrower call, or with the CLI, which has no limit._\n";
    if view.len() <= room {
        return view.to_string();
    }
    format!("{}{NOTE}", prefix(view, room - NOTE.len()))
}

/// A write's JSON echo within `room` bytes, with `response_cut` saying what was
/// done to it. The call itself landed whole, which the note has to say, or an
/// agent repeats it.
fn cut_echo(echo: &Value, room: usize) -> String {
    let noted = |mut cut: Value, string: usize, list: usize| {
        let lists = match list {
            usize::MAX => String::new(),
            n => format!(" and lists past {n} entries"),
        };
        cut["response_cut"] = json!(format!(
            "The call succeeded and the store holds every byte. Only this answer is cut, to fit \
             the {RESPONSE_BUDGET_BYTES}-byte response budget: values past {string} bytes{lists}."
        ));
        cut.to_string()
    };
    ECHO_CAPS
        .iter()
        .map(|(string, list)| noted(shrink(echo, *string, *list), *string, *list))
        .find(|text| text.len() <= room)
        .unwrap_or_else(|| noted(json!({}), 0, 0))
}
