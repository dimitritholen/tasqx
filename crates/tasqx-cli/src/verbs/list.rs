//! `tasqx list` and `tasqx agenda`: the task tables a filter selects.

use serde_json::json;
use tasqx_core::engine::task::SHELL_HOLDER;

use crate::backend::Backend;
use crate::theme::Ctx;
use crate::{render, CmdOutcome, AGENDA_DEFAULT_DAYS};

/// What `tasqx list` was given; the default is a bare `tasqx list`.
#[derive(Default)]
pub(crate) struct ListArgs<'a> {
    pub(crate) filter: &'a [String],
    pub(crate) sort: &'a [String],
    pub(crate) limit: Option<u64>,
    pub(crate) offset: Option<u64>,
    pub(crate) fields: &'a [String],
    pub(crate) holder: Option<String>,
}

/// Bare `tasqx` (and `tasqx list` with no filter) => the working set.
/// Otherwise `from_argv`, never `join(" ")`: the shell's argument boundaries
/// are information the filter parser needs, exactly as on the write path
/// (see `sugar::parse_add`). Joining loses which spaces the user quoted.
///
/// #149: a filter argv that joins to nothing (no argument at all, or one
/// that is empty or whitespace-only) takes the SAME `@working` default —
/// checked on the joined text, not on `filter.is_empty()` alone. `tasqx
/// list "$FILTER"` is the shape of every wrapper script and every
/// agent-generated command, and an unset or empty `$FILTER` hands this
/// function one empty-string argument rather than none. That argument used
/// to reach the engine as the literal empty filter, which D27/D35 correctly
/// read as "no filter" — matching everything, done and cancelled included —
/// silently widening "my open work" into the whole store with no error and
/// no way to tell the two answers apart in the output. The engine's own
/// reading of `filter:""` is untouched (D35's recorded exception still
/// holds for `tasqx api`/MCP callers); this is CLI sugar deciding what
/// string to send, same layer `filter.is_empty()` already lived at.
fn asked_filter(filter: &[String]) -> String {
    let joined = tasqx_core::filter::from_argv(filter);
    if joined.trim().is_empty() {
        "@working".to_string()
    } else {
        joined
    }
}

/// `sort`/`limit`/`offset`/`fields` map straight onto `task.list`'s own
/// params (`core.capabilities` has always listed all five; only the CLI
/// lacked a door to four of them). Absent (`sort` empty, `limit`/`offset`
/// `None`, `fields` empty) means exactly what it always meant, byte-for-byte
/// — a bare `tasqx list` still sends `{"sort":["-urgency"]}` and nothing
/// else, so this is additive rather than a reshaping of the old request.
pub(crate) fn run_list(
    be: &mut Backend,
    ctx: &Ctx,
    ListArgs {
        filter,
        sort,
        limit,
        offset,
        fields,
        holder,
    }: ListArgs,
) -> CmdOutcome {
    let filter_str = asked_filter(filter);
    let sort_keys: Vec<&str> = if sort.is_empty() {
        vec!["-urgency"]
    } else {
        sort.iter().map(String::as_str).collect()
    };
    let mut params = json!({ "filter": filter_str, "sort": sort_keys });
    if let Some(limit) = limit {
        params["limit"] = json!(limit);
    }
    if let Some(offset) = offset {
        params["offset"] = json!(offset);
    }
    if !fields.is_empty() {
        params["fields"] = json!(fields);
    }
    // D236: `--holder` makes this list choose work for that holder, so
    // `@working` leaves out claims anyone else holds. Without it the list is
    // a view: no claim exclusion, every claim shown with its holder.
    if let Some(h) = &holder {
        params["actor"] = json!(h);
    }
    let result = be.call("task.list", &params)?;
    if result["count"] == 0 {
        if let Some(hint) = spaced_tag_hint(&filter_str) {
            eprintln!("hint: {hint}");
        }
    }
    // Finding #4 (audit-2026-09): an empty result said only "No tasks.",
    // giving no way to tell "nothing pending" from "this filter excludes
    // everything" — the same distinction D55 already drew for `pick`.
    let now = crate::clock::now();
    let mut text = if fields.is_empty() {
        render::task_table_filtered(ctx, &result, now, Some(&filter_str))
    } else {
        render::projected_table(ctx, &result, now, &filter_str, fields)
    };
    let footer = render::cut_footer(ctx, &result, Some(&filter_str), sort, fields);
    text.push_str(&footer);
    // A row cut to `--fields` does not say whose the task is.
    if fields.is_empty() {
        let caller = holder.as_deref().unwrap_or(SHELL_HOLDER);
        text.push_str(&render::stalled_footer(ctx, &result, now, caller));
    }
    Ok((result, text))
}

/// The filter DSL for "not finished": every status `Status::is_open` calls open,
/// spelled as an `or` chain.
///
/// Derived from `Status::ALL` rather than written out, for the reason that
/// constant's own doc gives — the names used to live by hand in ten places, and
/// a status missing from one of them makes tasks stop appearing without anything
/// failing. There is no `@open` keyword in the grammar to lean on: `KEYWORDS` is
/// `@working` and `@blocked`, and neither is this set.
///
/// `triage` is open and left out (D238): a proposal has no date anyone has
/// agreed to, so it is neither scheduled nor overdue until it is accepted.
/// `tasqx agenda status:triage` names it and shows it.
pub(crate) fn open_statuses_filter() -> String {
    tasqx_core::types::Status::ALL
        .iter()
        .filter(|s| s.is_open() && **s != tasqx_core::types::Status::Triage)
        .map(|s| format!("status:{}", s.as_str()))
        .collect::<Vec<_>>()
        .join(" or ")
}

/// D210: `+needs paint` with the quotes eaten is the tag `needs` AND the title
/// word `paint`. When such a filter matched nothing, name the quoted spelling.
/// A hint on stderr and never an error: the filter is valid as parsed.
pub(crate) fn spaced_tag_hint(filter: &str) -> Option<String> {
    let words = tasqx_core::filter::split_words(filter, "filter").ok()?;
    words.windows(2).find_map(|w| {
        let (tag, next) = (&w[0], &w[1]);
        let bare = |x: &tasqx_core::filter::Word| !x.quoted && !x.text.contains(':');
        let sigil = tag.text.starts_with(['+', '-']) && tag.text.len() > 1 && bare(tag);
        let word = bare(next)
            && !next.text.starts_with(['+', '-', '@', '(', ')'])
            && !["and", "or"].contains(&next.text.to_lowercase().as_str());
        (sigil && word).then(|| {
            let (sign, name) = tag.text.split_at(1);
            format!(
                "`{} {}` is the tag {} AND the title word {:?}; for a tag containing a space \
                 write {sign}\"{name} {}\"",
                tag.text, next.text, tag.text, next.text, next.text
            )
        })
    })
}

/// `tasqx agenda` — the same question `list` asks, ordered by time.
///
/// # No new API method, deliberately
///
/// `task.list` already takes a filter and a sort (`dispatch::METHODS`), and this
/// verb needs nothing else FROM the store: the day grouping, the horizon and the
/// earlier-of-two-dates ordering are all functions of fields every row already
/// carries. An `agenda.*` method would be a second way to ask one question, and
/// D50 narrows the API on purpose — the surface that has to stay frozen for v1
/// is the one worth keeping small.
///
/// The ordering is not sent as a `sort` key for the same reason it could not be:
/// the agenda key is `min(due, scheduled)`, which is not in `engine::SORT_KEYS`
/// and would have to be added to the frozen contract to express a presentation
/// choice. `-urgency` is asked for instead — byte-identical to what [`run_list`]
/// sends — and `agenda_select` stable-sorts by the instant, so two tasks landing
/// at the same minute keep the urgency ranking the rest of the tool gives them.
///
/// # The filter default is NOT `list`'s, and the reason is a measured one
///
/// `list` defaults to `@working`, and `@working` is pending|active. A task with
/// a `scheduled` (or `wait`) date in the future sits in **backlog** until that
/// instant arrives — `types::effective_status` promotes it on the way out of the
/// store — so `@working` excludes, precisely, everything that is scheduled for
/// later. Driven against the real binary: `add "Quarterly deps audit"
/// scheduled:2026-08-04` then `agenda` on the 3rd showed no Tuesday at all. An
/// agenda that cannot show what is scheduled for tomorrow is not an agenda, so
/// the default here is every OPEN status instead — the same set minus nothing,
/// plus the backlog `@working` was built to hide from a "what can I do now" view.
///
/// The set is DERIVED from `Status::ALL` and `Status::is_open`, never typed out:
/// a sixth status would otherwise reach `list` and silently miss this view, which
/// is the drift `Status::ALL` exists to end (its own doc names the ten places the
/// names used to be spelled by hand).
///
/// # How a caller's own filter is combined with it
///
/// D24's resolution order, the one `report.summary` already uses: a caller who
/// named a status is taken literally, so `tasqx agenda status:done` shows done
/// tasks rather than an empty table; anything else is ANDed with the open set.
/// The question is asked of the PARSED tree via `Filter::constrains_status`,
/// because a lexical `contains("status")` both over-matches (`+status-page`) and
/// under-matches (`@working`).
///
/// Composed on the wire rather than applied to the rows after they arrive, so
/// the store does the narrowing it is good at — and so `tasqx agenda` on a store
/// with a thousand closed tasks does not report "1000 hidden" under every run.
///
/// A filter this build cannot parse is sent VERBATIM (`unwrap_or(true)`), so the
/// engine's refusal quotes the caller's words instead of parentheses this
/// function added — D45's rule about where a bad value is refused.
pub(crate) fn run_agenda(
    be: &mut Backend,
    ctx: &Ctx,
    filter: &[String],
    days: Option<usize>,
) -> CmdOutcome {
    let now = crate::clock::now();
    let asked = if filter.is_empty() {
        String::new()
    } else {
        tasqx_core::filter::from_argv(filter)
    };
    let names_status = tasqx_core::filter::Filter::parse(&asked, now)
        .map(|f| f.constrains_status())
        .unwrap_or(true);
    let filter_str = match (names_status, asked.is_empty()) {
        (true, _) => asked,
        (false, true) => open_statuses_filter(),
        // Parenthesised on both sides: the caller's filter may itself be an
        // `or`, and `a or b and c` would bind the default to `b` alone.
        (false, false) => format!("({asked}) and ({})", open_statuses_filter()),
    };

    // Every page, not task.list's default 100 (D110): an agenda has no
    // --limit/--offset to reach the rest with, and a horizon that silently
    // stopped at the hundredth task would be the lie #1126 is about.
    let result = crate::tui::pick_screen::candidates_in_pages(be, &filter_str, 10_000, None)?;

    let a = render::agenda_select(&result, days.unwrap_or(AGENDA_DEFAULT_DAYS), now);
    let text = render::agenda_text(ctx, &a);
    // The result the `--json` terminal prints is the agenda's own, not the raw
    // `task.list` answer: see `render::agenda_json` for why the two flags have
    // to describe one set of rows.
    Ok((render::agenda_json(&a), text))
}
