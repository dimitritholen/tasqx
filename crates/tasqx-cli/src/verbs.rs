//! The thin verb handlers: each `run_*` translates one clap command into one
//! JSON-API call and hands the (result, rendering) pair back to the Exit
//! terminal in lib.rs. Thin is the property — anything that starts deciding
//! here instead of in core is a second dispatch path, which is the wrong
//! turn CLAUDE.md warns about.

use super::*;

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
    let result = be.call("project.create", &params)?;
    let text = render::project_created(ctx, &result);
    Ok((result, text))
}

/// Say that the project name may have been CUT, when it may have been.
///
/// The core answers a missing project with `no project named X (create it with
/// `tasqx init X`)`, which is right when X is what the user typed. From an
/// unquoted `project:` sugar token it is not: the token ends at the first space,
/// so `project:My "Big" Project` asked about `My` and the message then advised
/// creating a project that already existed under a longer name — confidently
/// naming a fragment as though the user had typed it.
///
/// We cannot tell a typo from a truncation here, so the message stops claiming
/// to. It says where the name came from and gives the spelling that names a
/// whole one; the `init` advice is kept, because a typo is still the likelier
/// case and it is now offered rather than asserted.
/// Takes the name rather than the whole `ParsedAdd` because `modify` has already
/// moved its fields into the `set` map by the time the call fails, and both
/// verbs must answer this identically (§12-D13).
pub(crate) fn name_the_cut(e: ApiError, cut_name: Option<&str>) -> ApiError {
    if e.code != ErrorCode::NotFound {
        return e;
    }
    let Some(name) = cut_name else { return e };
    if !e.message.starts_with("no project named") {
        return e;
    }
    ApiError::new(
        e.code,
        format!(
            "no project named {name:?} — but that is only the part of a `project:` token \
             before the first space, so a name with spaces must be quoted: \
             project:\"{name} …\". If {name:?} really is the whole name, create it with \
             `tasqx init {name:?}`."
        ),
        e.data,
    )
}

/// The project name IF it might have been cut short by the sugar tokenizer.
pub(crate) fn cut_project_name(parsed: &sugar::ParsedAdd) -> Option<String> {
    parsed
        .project_may_be_truncated
        .then(|| parsed.project.clone())
        .flatten()
}

/// #228.15: `import -` reads canonical JSON from stdin; `add -` used to see no
/// such convention and file a task literally titled "-", silently swallowing
/// whatever was piped in. `-` means stdin everywhere else in this binary, and
/// `add` has no bulk path of its own for a caller to reach for instead, so a
/// bare `-` is refused here rather than accepted as a title one character
/// long — pointing at the surface that already owns bulk input, rather than
/// teaching `add` a second, partial one (a canonical-JSON round trip already
/// covers the batch case via `tasqx export | tasqx import -`).
const ADD_DASH_IS_NOT_A_TITLE: &str = "`add` does not read stdin; `-` would become a task titled \
     \"-\". Pipe canonical JSON into `tasqx import -` instead (see `tasqx import --help`).";

/// `add --triage` and `--discovered-from` (D238): what a proposal carries
/// beside the fields the sugar parser reads.
pub(crate) struct Proposal {
    pub triage: bool,
    pub discovered_from: Option<String>,
}

pub(crate) fn run_add(
    be: &mut Backend,
    ctx: &Ctx,
    title: Vec<String>,
    proposal: Proposal,
    flags: sugar::AddFlags,
) -> CmdOutcome {
    if title == ["-"] {
        return Err(ApiError::bad_request(ADD_DASH_IS_NOT_A_TITLE));
    }
    let parsed = sugar::parse_add(&title, flags, sugar::ParseContext::Add)?;
    let cut = cut_project_name(&parsed);

    let now = now_ts();
    let mut params = json!({ "title": parsed.title });
    if let Some(p) = parsed.project {
        params["project"] = Value::String(p);
    }
    if let Some(p) = parsed.priority {
        params["priority"] = Value::String(p);
    }
    if let Some(d) = parsed.due {
        params["due"] = Value::String(datetime::parse_when(&d, now)?);
    }
    if let Some(s) = parsed.scheduled {
        params["scheduled"] = Value::String(datetime::parse_when(&s, now)?);
    }
    if let Some(w) = parsed.wait {
        params["wait"] = Value::String(datetime::parse_when(&w, now)?);
    }
    if let Some(r) = parsed.recurrence {
        params["recurrence"] = Value::String(r);
    }
    if let Some(r) = parsed.remind {
        params["remind"] = Value::String(r);
    }
    if let Some(e) = parsed.estimate {
        params["estimate"] = Value::String(datetime::parse_duration(&e)?);
    }
    if let Some(n) = parsed.budget_tokens {
        params["budget_tokens"] = json!(n);
    }
    if !parsed.tags.is_empty() {
        params["tags"] = Value::Array(parsed.tags.into_iter().map(Value::String).collect());
    }
    if proposal.triage {
        params["status"] = json!(tasqx_core::types::Status::Triage.as_str());
    }
    if let Some(r) = proposal.discovered_from {
        params["discovered_from"] = json!(r);
    }
    let result = be
        .call("task.add", &params)
        .map_err(|e| name_the_cut(e, cut.as_deref()))?;
    let mut fallback = result.clone();
    fallback["title"] = Value::String(parsed.title.clone());
    let task = read_back(be, &result).unwrap_or(fallback);
    let text = render::added(ctx, &task, crate::clock::now());
    render::similar_notes(&result)
        .into_iter()
        .for_each(crate::note_after_output);
    Ok((result, text))
}

/// The task a write just touched, as `task.get` reads it back (D126): the
/// echo is a card, and D56 froze the write results without the facts a card
/// draws. `None` when the read fails; every caller then renders from the
/// write's own result rather than erroring, since the write succeeded.
pub(crate) fn read_back(be: &mut Backend, result: &Value) -> Option<Value> {
    result
        .get("short_id")
        .and_then(Value::as_i64)
        .and_then(|sid| be.call("task.get", &json!({ "ref": sid })).ok())
}

/// The titles of the other tasks a write moved (auto-stopped, released,
/// re-blocked), for the lines under its card. A task that cannot be read
/// prints its id alone.
pub(crate) fn titles_of(be: &mut Backend, ids: &[i64]) -> render::Titles {
    ids.iter()
        .filter_map(|&n| {
            let t = be.call("task.get", &json!({ "ref": n })).ok()?;
            Some((n, t.get("title")?.as_str()?.to_string()))
        })
        .collect()
}

/// The short ids in one array field of a write's result.
pub(crate) fn ids_in(result: &Value, key: &str, inner: Option<&str>) -> Vec<i64> {
    result
        .get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| match inner {
                    Some(k) => v.get(k).and_then(Value::as_i64),
                    None => v.as_i64(),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// What `tasqx modify` was given: the task, its words and flags, the fields
/// to clear, and the D236 write guards (`--expected-rev`, `--holder`,
/// `--force-claim`).
pub(crate) struct ModifyArgs {
    pub(crate) r#ref: String,
    pub(crate) rest: Vec<String>,
    pub(crate) flags: sugar::AddFlags,
    pub(crate) clear: Vec<String>,
    pub(crate) expected_rev: Option<i64>,
    pub(crate) holder: Option<String>,
    pub(crate) force_claim: bool,
}

/// `tasqx modify <ref> [words / sugar] [--flags] [--clear FIELD]…`
///
/// Builds ONE `set` map and issues ONE `task.modify` — every field goes through
/// the same sugar parser and the same core date/duration/recurrence/reminder
/// parsers as `add`, so a token means the same thing in both verbs.
///
/// `+tag` is the one exception to one-verb-one-method: tags do not live in the
/// tasks row and `task.modify` has no `tags` field, so tags are applied with a
/// follow-up `tag.add`. Dropping them silently to preserve the purity of the
/// mapping would be the worse trade — the user typed `+tag` and meant it.
pub(crate) fn run_modify(
    be: &mut Backend,
    ctx: &Ctx,
    ModifyArgs {
        r#ref,
        rest,
        flags,
        clear,
        expected_rev,
        holder,
        force_claim,
    }: ModifyArgs,
) -> CmdOutcome {
    let parsed = sugar::parse_add(&rest, flags, sugar::ParseContext::Modify)?;
    let cut = cut_project_name(&parsed);
    let now = now_ts();

    let mut set = serde_json::Map::new();

    for field in &clear {
        set.insert(field.clone(), Value::Null);
    }

    if !parsed.title.is_empty() {
        set.insert("title".into(), Value::String(parsed.title.clone()));
    }
    if let Some(p) = parsed.project {
        guard_set_and_clear(&set, "project", &p)?;
        set.insert("project".into(), Value::String(p));
    }
    if let Some(p) = parsed.priority {
        guard_set_and_clear(&set, "priority", &p)?;
        set.insert("priority".into(), Value::String(p));
    }
    if let Some(d) = parsed.due {
        guard_set_and_clear(&set, "due", &d)?;
        set.insert("due".into(), Value::String(datetime::parse_when(&d, now)?));
    }
    if let Some(s) = parsed.scheduled {
        guard_set_and_clear(&set, "scheduled", &s)?;
        set.insert(
            "scheduled".into(),
            Value::String(datetime::parse_when(&s, now)?),
        );
    }
    if let Some(w) = parsed.wait {
        guard_set_and_clear(&set, "wait", &w)?;
        set.insert("wait".into(), Value::String(datetime::parse_when(&w, now)?));
    }
    if let Some(r) = parsed.recurrence {
        guard_set_and_clear(&set, "recurrence", &r)?;
        set.insert("recurrence".into(), Value::String(r));
    }
    if let Some(r) = parsed.remind {
        guard_set_and_clear(&set, "remind", &r)?;
        set.insert("remind".into(), Value::String(r));
    }
    if let Some(e) = parsed.estimate {
        guard_set_and_clear(&set, "estimate", &e)?;
        set.insert(
            "estimate".into(),
            Value::String(datetime::parse_duration(&e)?),
        );
    }
    if let Some(t) = parsed.tracked {
        guard_set_and_clear(&set, "tracked", &t)?;
        set.insert(
            "tracked".into(),
            Value::String(datetime::parse_duration(&t)?),
        );
    }

    if let Some(n) = parsed.budget_tokens {
        guard_set_and_clear(&set, "budget_tokens", &n.to_string())?;
        set.insert("budget_tokens".into(), json!(n));
    }

    if set.is_empty() && parsed.tags.is_empty() {
        return Err(ApiError::bad_request(
            "modify needs something to change — a title, inline sugar (due:friday, !high, \
             +tag, est:4h), a flag, or --clear <field>",
        ));
    }

    let mut result = Value::Null;
    if !set.is_empty() {
        let mut params = json!({ "ref": r#ref, "set": Value::Object(set.clone()) });
        if let Some(rev) = expected_rev {
            params["expected_rev"] = Value::from(rev);
        }
        claim_params(&mut params, holder, force_claim);
        result = be
            .call("task.modify", &params)
            .map_err(|e| name_the_cut(e, cut.as_deref()))?;
    }

    if !parsed.tags.is_empty() {
        let tag_params = json!({ "ref": r#ref, "tags": parsed.tags.clone() });
        let tag_result = be.call("tag.add", &tag_params)?;
        if result.is_null() {
            result = tag_result;
        } else if let Some(tags) = tag_result.get("tags") {
            result["tags"] = tags.clone();
        }
    }

    let task = read_back(be, &result).unwrap_or_else(|| result.clone());
    let text = render::modified(ctx, &task, &set, &parsed.tags, crate::clock::now());
    Ok((result, text))
}

/// Reject "set X and clear X in one command". Both were typed on purpose and
/// they contradict; picking a winner would silently discard half the intent.
pub(crate) fn guard_set_and_clear(
    set: &serde_json::Map<String, Value>,
    field: &str,
    value: &str,
) -> Result<(), ApiError> {
    if set.get(field) == Some(&Value::Null) {
        return Err(ApiError::bad_request(format!(
            "cannot both set and clear `{field}` (got --clear {field} and a value of {value:?})"
        )));
    }
    Ok(())
}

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
    let joined = tasqx_core::filter::from_argv(filter);
    let filter_str = if joined.trim().is_empty() {
        "@working".to_string()
    } else {
        joined
    };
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
    if let Some(h) = holder {
        params["actor"] = json!(h);
    }
    let result = be.call("task.list", &params)?;
    if result["count"] == 0 {
        if let Some(hint) = spaced_tag_hint(&filter_str) {
            eprintln!("hint: {hint}");
        }
    }
    let mut text =
        render::task_table_filtered(ctx, &result, crate::clock::now(), Some(&filter_str));
    text.push_str(&render::cut_footer(ctx, &result, Some(&filter_str), sort));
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
        (false, false) => format!("({asked}) and ({})", open_statuses_filter()),
    };

    let result = crate::pick_screen::candidates_in_pages(be, &filter_str, 10_000, None)?;

    let a = render::agenda_select(&result, days.unwrap_or(AGENDA_DEFAULT_DAYS), now);
    let text = render::agenda_text(ctx, &a);
    Ok((render::agenda_json(&a), text))
}

/// Widen a `task.start` / `task.done` params object with whichever correlation
/// facts were given on the command line (#12, #72).
///
/// Mirrors `Correlation::apply` on the engine side deliberately: present keys
/// only, so a flagless `tasqx done 4` sends byte-for-byte the object it sent
/// before these flags existed, and the engine's `opt_str_nonempty` never has to
/// distinguish "absent" from "explicitly null".
pub(crate) fn apply_correlation(params: &mut Value, c: &command::CorrelationArgs) {
    for (key, value) in [
        ("client", &c.client),
        ("session_id", &c.session_id),
        ("transcript_path", &c.transcript_path),
    ] {
        if let Some(v) = value {
            params[key] = json!(v);
        }
    }
}

pub(crate) fn run_start(
    be: &mut Backend,
    ctx: &Ctx,
    r#ref: String,
    keep: bool,
    holder: Option<String>,
    correlation: &command::CorrelationArgs,
) -> CmdOutcome {
    let mut params = json!({ "ref": r#ref, "keep": keep });
    if let Some(h) = holder {
        params["holder"] = json!(h);
    }
    apply_correlation(&mut params, correlation);
    let result = be.call("task.start", &params)?;
    let task = read_back(be, &result).unwrap_or_else(|| result.clone());
    let titles = titles_of(be, &ids_in(&result, "auto_stopped", Some("short_id")));
    let text = render::started(ctx, &result, &task, &titles, crate::clock::now());
    Ok((result, text))
}

/// D236: `--holder` as the call's `actor` and `--force-claim` as
/// `force_claim`, for the verbs that stop or close a task.
pub(crate) fn claim_params(params: &mut Value, holder: Option<String>, force_claim: bool) {
    if let Some(h) = holder {
        params["actor"] = json!(h);
    }
    if force_claim {
        params["force_claim"] = json!(true);
    }
}

pub(crate) fn run_stop(
    be: &mut Backend,
    ctx: &Ctx,
    r#ref: String,
    holder: Option<String>,
    force_claim: bool,
) -> CmdOutcome {
    let mut params = json!({ "ref": r#ref });
    claim_params(&mut params, holder, force_claim);
    let result = be.call("task.stop", &params)?;
    let task = read_back(be, &result).unwrap_or_else(|| result.clone());
    let text = render::stopped(ctx, &result, &task, crate::clock::now());
    Ok((result, text))
}

/// D236: take, renew or take over a lease. With no `--holder` the core holds
/// it as `user`, the shell.
pub(crate) fn run_claim(
    be: &mut Backend,
    ctx: &Ctx,
    r#ref: String,
    lease: Option<String>,
    holder: Option<String>,
) -> CmdOutcome {
    let mut params = json!({ "ref": r#ref, "lease": lease });
    claim_params(&mut params, holder, false);
    let result = be.call("task.claim", &params)?;
    let task = read_back(be, &result).unwrap_or_else(|| result.clone());
    let text = render::claimed(ctx, &result, &task, crate::clock::now());
    Ok((result, text))
}

/// D236: give a claim up; only its holder can.
pub(crate) fn run_release(
    be: &mut Backend,
    ctx: &Ctx,
    r#ref: String,
    holder: Option<String>,
    force_claim: bool,
) -> CmdOutcome {
    let mut params = json!({ "ref": r#ref });
    claim_params(&mut params, holder, force_claim);
    let result = be.call("task.release", &params)?;
    let task = read_back(be, &result).unwrap_or_else(|| result.clone());
    let text = render::claim_released(ctx, &result, &task, crate::clock::now());
    Ok((result, text))
}

pub(crate) fn run_adjust(
    be: &mut Backend,
    ctx: &Ctx,
    r#ref: String,
    delta: String,
    reason: String,
) -> CmdOutcome {
    let params = json!({ "ref": r#ref, "delta": delta, "reason": reason });
    let result = be.call("task.adjust_tracked", &params)?;
    let task = read_back(be, &result).unwrap_or_else(|| result.clone());
    let text = render::adjusted(ctx, &result, &task, crate::clock::now());
    Ok((result, text))
}

/// Widen a `task.done` params object with whichever self-report facts were
/// given on the command line (#13, D50/D65).
///
/// Present keys only, same discipline as [`apply_correlation`]: a flagless
/// `tasqx done 4` sends byte-for-byte the object it sent before these flags
/// existed. Token counts are sent as JSON numbers, not strings — clap already
/// parsed and typed them as `i64`.
pub(crate) fn apply_self_report(params: &mut Value, r: &command::SelfReportArgs) {
    for (key, value) in [("tool", &r.tool), ("model", &r.model)] {
        if let Some(v) = value {
            params[key] = json!(v);
        }
    }
    for (key, value) in [
        ("input_tokens", r.input_tokens),
        ("output_tokens", r.output_tokens),
        ("cache_read_tokens", r.cache_read_tokens),
        ("cache_creation_tokens", r.cache_creation_tokens),
        ("total_tokens", r.total_tokens),
    ] {
        if let Some(v) = value {
            params[key] = json!(v);
        }
    }
}

pub(crate) fn run_done(
    be: &mut Backend,
    ctx: &Ctx,
    r#ref: String,
    (force, force_claim): (bool, bool),
    holder: Option<String>,
    correlation: &command::CorrelationArgs,
    self_report: &command::SelfReportArgs,
) -> CmdOutcome {
    let mut params = json!({ "ref": r#ref });
    if force {
        params["force"] = json!(true);
    }
    claim_params(&mut params, holder, force_claim);
    apply_correlation(&mut params, correlation);
    crate::work::codex_done_correlation(be, &mut params);
    apply_self_report(&mut params, self_report);
    let result = be.call("task.done", &params)?;
    let task = read_back(be, &result).unwrap_or_else(|| result.clone());
    let titles = titles_of(be, &ids_in(&result, "unblocked", None));
    let text = render::done(ctx, &result, &task, &titles, crate::clock::now());
    if result.get("forced").and_then(Value::as_bool) == Some(true) {
        let blocked_by = ids_in(&result, "blocked_by", Some("short_id"));
        let unicode = crate::theme::Caps::detect_stderr().unicode;
        if let Some(note) =
            render::forced_note(&blocked_by, crate::theme::detect_stderr_cols(), unicode)
        {
            crate::note_after_output(note);
        }
    }
    if let Some(hint) = result.get("checks_hint").and_then(Value::as_str) {
        let unicode = crate::theme::Caps::detect_stderr().unicode;
        if let Some(note) = render::checks_note(hint, crate::theme::detect_stderr_cols(), unicode) {
            crate::note_after_output(note);
        }
    }
    if let Some(hint) = result.get("budget_hint").and_then(Value::as_str) {
        let unicode = crate::theme::Caps::detect_stderr().unicode;
        if let Some(note) = render::budget_note(hint, crate::theme::detect_stderr_cols(), unicode) {
            crate::note_after_output(note);
        }
    }
    if let Some(note) = result
        .get("tokens_hint")
        .and_then(Value::as_str)
        .and_then(|h| {
            let unicode = crate::theme::Caps::detect_stderr().unicode;
            render::tokens_note(h, crate::theme::detect_stderr_cols(), unicode)
        })
    {
        crate::note_after_output(note);
    }
    Ok((result, text))
}

pub(crate) fn run_show(
    be: &mut Backend,
    ctx: &Ctx,
    r#ref: String,
    card: bool,
    ascii: bool,
) -> CmdOutcome {
    let result = be.call("task.get", &json!({ "ref": r#ref }))?;
    let text = if card {
        tasqx_core::markdown::task_card(&result, &card_opts(ctx, ascii))
    } else {
        render::task_detail(ctx, &result, crate::clock::now())
    };
    Ok((result, text))
}

/// [`CardOpts`] for `--card`/`--ascii` (D146): borders never follow
/// `ctx.caps.unicode` — the card is a document, not a screen, and
/// `tasqx show 42 --card | pbcopy` is the main use, where a pipe makes caps
/// `PLAIN`. `--ascii` is the explicit fallback instead.
fn card_opts(ctx: &Ctx, ascii: bool) -> CardOpts {
    CardOpts {
        detail: DetailOpts {
            time: ctx.time_format,
            now: crate::clock::now(),
        },
        borders: if ascii {
            Borders::Ascii
        } else {
            Borders::Unicode
        },
    }
}

/// #624: an all-digit word is a check's 1-based `position` — a uuid never is —
/// so `tasqx check set 42 2 passed` works without copying an id.
fn check_named(r#ref: &str, check_id: &str) -> Value {
    match check_id.parse::<i64>() {
        Ok(n) if check_id.bytes().all(|b| b.is_ascii_digit()) => {
            json!({ "ref": r#ref, "position": n })
        }
        _ => json!({ "ref": r#ref, "check_id": check_id }),
    }
}

/// `tasqx check add|set|rm` (D138) — acceptance criteria on a task.
pub(crate) fn run_check(be: &mut Backend, ctx: &Ctx, action: &CheckAction) -> CmdOutcome {
    let (method, params, word) = match action {
        CheckAction::Add { r#ref, body } => {
            let body = body
                .iter()
                .map(|t| crate::argv::unescaped(t))
                .collect::<Vec<_>>()
                .join(" ");
            if body.trim().is_empty() {
                return Err(ApiError::bad_request(
                    "a check needs a criterion — what has to be true for this task to be done?",
                ));
            }
            (
                "check.add",
                json!({ "ref": r#ref, "body": body }),
                "check added",
            )
        }
        CheckAction::Set {
            r#ref,
            check_id,
            state,
            evidence,
        } => {
            let mut p = check_named(r#ref, check_id);
            p["state"] = json!(state);
            if let Some(e) = evidence {
                p["evidence"] = Value::String(e.clone());
            }
            let word = match state.as_str() {
                "passed" => "check passed",
                "failed" => "check failed",
                _ => "check reopened",
            };
            ("check.set", p, word)
        }
        CheckAction::Remove { r#ref, check_id } => (
            "check.remove",
            check_named(r#ref, check_id),
            "check removed",
        ),
    };
    let result = be.call(method, &params)?;
    let task = read_back(be, &result).unwrap_or_else(|| result.clone());
    let id = result
        .pointer("/check/id")
        .or_else(|| result.get("check_id"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let text = render::check_changed(ctx, word, &task, id, crate::clock::now());
    Ok((result, text))
}

/// `tasqx git event` (D239) — a PR event, reported by whatever watched it.
pub(crate) fn run_git(be: &mut Backend, ctx: &Ctx, action: &GitAction) -> CmdOutcome {
    let GitAction::Event {
        event,
        branch,
        pr,
        sha,
        task,
    } = action;
    let mut params = json!({ "event": event, "branch": branch });
    for (key, value) in [("pr", pr), ("sha", sha), ("task", task)] {
        if let Some(v) = value {
            params[key] = json!(v);
        }
    }
    let result = be.call("git.event", &params)?;
    let task = read_back(be, &result).unwrap_or_else(|| result.clone());
    let text = render::git_event(ctx, &result, &task, crate::clock::now());
    Ok((result, text))
}

/// `tasqx brief <ref>` (D136) — the task, what its prerequisites concluded,
/// and memory under a query derived from the task itself.
pub(crate) fn run_brief(
    be: &mut Backend,
    ctx: &Ctx,
    r#ref: String,
    memory_limit: Option<u64>,
    card: bool,
    ascii: bool,
) -> CmdOutcome {
    let mut params = json!({ "ref": r#ref });
    if let Some(n) = memory_limit {
        params["memory_limit"] = json!(n);
    }
    let result = be.call("task.brief", &params)?;
    let text = if card {
        tasqx_core::markdown::task_brief_card(&result, &card_opts(ctx, ascii))
    } else {
        render::task_brief(ctx, &result, crate::clock::now())
    };
    Ok((result, text))
}

/// A method taking only `{ref}` and returning `{short_id, status}`:
/// `task.cancel` and `task.reopen`, and the dependents each moved.
pub(crate) fn run_simple_ref(
    be: &mut Backend,
    ctx: &Ctx,
    method: &str,
    params: Value,
) -> CmdOutcome {
    let result = be.call(method, &params)?;
    let task = read_back(be, &result).unwrap_or_else(|| result.clone());
    let mut moved = ids_in(&result, "unblocked", None);
    moved.extend(ids_in(&result, "blocked", None));
    let titles = titles_of(be, &moved);
    let verb = match method {
        "task.cancel" => "cancelled",
        "task.reopen" => "reopened",
        other => other,
    };
    let text = render::status_changed(ctx, verb, &result, &task, &titles, crate::clock::now());
    Ok((result, text))
}

/// `tasqx accept|decline|duplicate` (D238): one `task.triage` call, echoed as
/// the card every other status change draws.
pub(crate) fn run_triage(
    be: &mut Backend,
    ctx: &Ctx,
    r#ref: String,
    mut params: Value,
) -> CmdOutcome {
    params["ref"] = json!(r#ref);
    let result = be.call("task.triage", &params)?;
    let task = read_back(be, &result).unwrap_or_else(|| result.clone());
    let moved = ids_in(&result, "unblocked", None);
    let titles = titles_of(be, &moved);
    let verb = match result["action"].as_str() {
        Some("accept") => "accepted".to_string(),
        Some("decline") => "declined".to_string(),
        _ => format!(
            "duplicate of #{}",
            result["of"]["short_id"].as_i64().unwrap_or(0)
        ),
    };
    let text = render::status_changed(ctx, &verb, &result, &task, &titles, crate::clock::now());
    Ok((result, text))
}

/// `tasqx triage` (D238): the proposals still in triage, oldest first, each
/// with the tool that filed it and the task it was found on — one
/// `task.triage_list` read, the first [`TRIAGE_PAGE`] of them, and a line
/// naming how many more there are.
pub(crate) fn run_triage_inbox(be: &mut Backend, ctx: &Ctx) -> CmdOutcome {
    let result = be.call("task.triage_list", &json!({ "limit": TRIAGE_PAGE }))?;
    let text = render::triage_inbox(ctx, &result, crate::clock::now());
    Ok((result, text))
}

/// How many proposals `tasqx triage` prints before it says how many more wait.
const TRIAGE_PAGE: u64 = 50;

/// `tasqx undo` — the safety net (DESIGN §5 example 12).
///
/// No params on the wire, and none to collect: `event.revert` reverses the
/// newest event in the log or refuses. The whole of this function is therefore
/// the call and the line it prints — and that line is the point, because
/// "undone" with nothing after it is exactly the answer a user cannot check
/// against what they actually did.
pub(crate) fn run_undo(be: &mut Backend, ctx: &Ctx) -> CmdOutcome {
    let result = be.call("event.revert", &json!({}))?;
    let task = read_back(be, &result).unwrap_or_else(|| result.clone());
    let blocker: Vec<i64> = result
        .get("restored")
        .and_then(|r| r.get("depends_on"))
        .and_then(Value::as_i64)
        .into_iter()
        .collect();
    let titles = titles_of(be, &blocker);
    let text = render::undone(ctx, &result, &task, &titles, crate::clock::now());
    Ok((result, text))
}

/// All of stdin, verbatim (as `import -` reads it); empty or blank is refused
/// so a closed pipe never stores a blank note.
fn stdin_body() -> Result<String, tasqx_core::ApiError> {
    let mut s = String::new();
    std::io::stdin()
        .read_to_string(&mut s)
        .map_err(|e| tasqx_core::ApiError::bad_request(format!("cannot read stdin: {e}")))?;
    if s.trim().is_empty() {
        return Err(tasqx_core::ApiError::bad_request(
            "stdin is empty: no note stored",
        ));
    }
    Ok(s)
}

/// `$VISUAL`, else `$EDITOR`, else `vi`.
fn editor_command() -> String {
    ["VISUAL", "EDITOR"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .find(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "vi".to_string())
}

/// The current text of annotation `id` on `task`, to pre-fill the editor.
fn annotation_body(be: &mut Backend, task: &str, id: &str) -> Result<String, tasqx_core::ApiError> {
    let t = be.call("task.get", &json!({ "ref": task }))?;
    t.get("annotations")
        .and_then(Value::as_array)
        .and_then(|a| {
            let pos = id.parse::<usize>().ok().filter(|_| id.len() < 8);
            let mut hit = a.iter().enumerate().filter(|(i, n)| {
                n["id"] == id
                    || pos == Some(i + 1)
                    || (id.len() >= 8 && n["id"].as_str().is_some_and(|x| x.starts_with(id)))
            });
            let first = hit.next();
            let exact = first.filter(|(_, n)| n["id"] == id);
            exact
                .or(first.filter(|_| hit.next().is_none()))
                .map(|(_, n)| n)
        })
        .and_then(|n| n["body"].as_str())
        .map(str::to_string)
        .ok_or_else(|| tasqx_core::ApiError::bad_request(format!("no annotation {id} on {task}")))
}

/// Open `editor` (a command line, split on spaces so `code -w` works) on a temp
/// file holding `initial`; the saved text is the body. An empty or unchanged
/// file aborts.
fn editor_body(editor: &str, initial: &str) -> Result<String, tasqx_core::ApiError> {
    use tasqx_core::ApiError;
    let path = create_note_file(initial)
        .map_err(|e| ApiError::bad_request(format!("cannot create the note file: {e}")))?;
    let mut parts = editor.split_whitespace();
    let status = std::process::Command::new(parts.next().unwrap_or("vi"))
        .args(parts)
        .arg(&path)
        .status();
    let edited = std::fs::read_to_string(&path);
    let _ = std::fs::remove_file(&path);
    let status = status.map_err(|e| ApiError::bad_request(format!("cannot run {editor}: {e}")))?;
    if !status.success() {
        return Err(ApiError::bad_request(format!(
            "{editor} failed ({status}): no note stored"
        )));
    }
    let body =
        edited.map_err(|e| ApiError::bad_request(format!("cannot read the note back: {e}")))?;
    let body = body.trim_end().to_string();
    if body.is_empty() || body == initial.trim_end() {
        return Err(ApiError::bad_request(
            "note empty or unchanged: nothing stored",
        ));
    }
    Ok(body)
}

/// Write `initial` to `path`, which must not exist (`create_new`, 0600 on
/// unix), so a planted file or symlink there is refused, never followed.
pub(crate) fn write_new(path: &std::path::Path, initial: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    opts.open(path)?.write_all(initial.as_bytes())
}

/// A fresh temp file holding `initial`; a taken name is retried with another
/// suffix.
fn create_note_file(initial: &str) -> std::io::Result<std::path::PathBuf> {
    for attempt in 0..100u32 {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let path = std::env::temp_dir().join(format!(
            "tasqx-note-{}-{nanos}-{attempt}.md",
            std::process::id()
        ));
        match write_new(&path, initial) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            r => return r.map(|()| path),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod annotation_body_tests {
    use super::annotation_body;
    use crate::backend::Backend;
    use serde_json::json;
    use tasqx_core::Engine;

    /// `task.get` pages its notes; `--edit` on the oldest of 25 must still find it.
    #[test]
    fn the_oldest_of_many_notes_is_found() {
        let mut be = Backend::Local(Engine::open_in_memory().unwrap());
        be.call("task.add", &json!({ "title": "T" })).unwrap();
        let mut first = String::new();
        for i in 0..25 {
            let r = be
                .call(
                    "annotation.add",
                    &json!({ "ref": 1, "body": format!("note {i}") }),
                )
                .unwrap();
            if i == 0 {
                first = r["annotation"]["id"].as_str().unwrap().to_string();
            }
        }
        assert_eq!(annotation_body(&mut be, "1", &first).unwrap(), "note 0");
    }
}

#[cfg(all(test, unix))]
mod editor_body_tests {
    use super::editor_body;

    /// A fake editor: `sh` running a script that writes `body` to the file it is given.
    fn fake(tag: &str, body: &str) -> String {
        script(tag, &format!("printf '%s' '{body}' > \"$1\"\n"))
    }

    /// `sh <script>`, never the script itself: exec'ing a file this test binary just
    /// wrote fails with ETXTBSY while a sibling test's forked child still holds the
    /// write fd it inherited, so the script is only ever read.
    fn script(tag: &str, text: &str) -> String {
        let p = std::env::temp_dir().join(format!("tasqx-fakeed-{tag}-{}.sh", std::process::id()));
        std::fs::write(&p, text).unwrap();
        format!("sh {}", p.display())
    }

    #[test]
    fn what_the_editor_saves_is_the_body() {
        assert_eq!(editor_body(&fake("a", "line one"), "").unwrap(), "line one");
    }

    /// Like `fake`, but `body` goes through printf's escapes (`\n`).
    fn fake_raw(tag: &str, body: &str) -> String {
        script(tag, &format!("printf '{body}' > \"$1\"\n"))
    }

    #[test]
    fn a_trailing_newline_from_the_editor_is_dropped() {
        assert_eq!(
            editor_body(&fake_raw("n", "text\\n\\n"), "").unwrap(),
            "text"
        );
        // Unchanged is judged on the trimmed text: a save that only adds the newline aborts.
        assert!(editor_body(&fake_raw("n2", "same\\n"), "same").is_err());
    }

    #[test]
    fn a_planted_symlink_is_refused_not_followed() {
        let dir = std::env::temp_dir().join(format!("tasqx-plant-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let victim = dir.join("victim");
        std::fs::write(&victim, "precious").unwrap();
        let link = dir.join("link");
        std::os::unix::fs::symlink(&victim, &link).unwrap();
        let err = super::write_new(&link, "overwritten").unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "precious");
        // A real note file is private and distinct per call.
        let (a, b) = (
            super::create_note_file("x").unwrap(),
            super::create_note_file("y").unwrap(),
        );
        assert_ne!(a, b);
        let mode =
            std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&a).unwrap().permissions());
        assert_eq!(mode & 0o777, 0o600);
        let _ = std::fs::remove_file(a);
        let _ = std::fs::remove_file(b);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_empty_or_unchanged_file_stores_nothing() {
        assert!(editor_body(&fake("b", ""), "").is_err());
        assert!(editor_body(&fake("c", "same"), "same").is_err());
        assert!(editor_body("/nonexistent-editor", "").is_err());
    }
}

/// `tasqx annotate` — add a note, with `--edit <id>` correct one in place
/// (`annotation.update`, D165), or with `--move <id> --to <task>` send it to
/// another task (`annotation.move`, D211).
pub(crate) fn run_annotate(
    be: &mut Backend,
    ctx: &Ctx,
    r#ref: String,
    edit: Option<String>,
    move_to: Option<(String, String)>,
    text: Vec<String>,
) -> CmdOutcome {
    let body = match text.as_slice() {
        _ if move_to.is_some() => String::new(),
        [dash] if dash == "-" => stdin_body()?,
        [] if !std::io::stdin().is_terminal() => stdin_body()?,
        [] => {
            let initial = match &edit {
                Some(id) => annotation_body(be, &r#ref, id)?,
                None => String::new(),
            };
            editor_body(&editor_command(), &initial)?
        }
        _ => text.join(" "),
    };
    let (result, word) = match (edit, move_to) {
        (_, Some((id, to))) => {
            let result = be.call(
                "annotation.move",
                &json!({ "ref": r#ref, "annotation_id": id, "to": to }),
            )?;
            let word = format!("note moved to #{}", result["to"]["short_id"]);
            (result, word)
        }
        (Some(id), None) => (
            be.call(
                "annotation.update",
                &json!({ "ref": r#ref, "annotation_id": id, "body": body }),
            )?,
            "note edited".to_string(),
        ),
        (None, None) => (
            be.call("annotation.add", &json!({ "ref": r#ref, "body": body }))?,
            "annotated".to_string(),
        ),
    };
    let task = read_back(be, &result).unwrap_or_else(|| result.clone());
    let out = render::annotated(ctx, &result, &task, crate::clock::now(), &word);
    Ok((result, out))
}

/// `tasqx unannotate` — scrub one annotation's text by id (D113).
///
/// A hard delete, not a hide: `annotation.remove` overwrites the body in the
/// store, and the answer carries only the id and the removal instant — never
/// the text, since echoing it back would recreate the leak this verb exists to
/// close.
pub(crate) fn run_unannotate(
    be: &mut Backend,
    ctx: &Ctx,
    r#ref: String,
    annotation_id: String,
) -> CmdOutcome {
    let result = be.call(
        "annotation.remove",
        &json!({ "ref": r#ref, "annotation_id": annotation_id }),
    )?;
    let task = read_back(be, &result).unwrap_or_else(|| result.clone());
    let out = render::annotation_removed(ctx, &task, crate::clock::now());
    Ok((result, out))
}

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
    let result = be.call(method, &json!({ "ref": r#ref, "tags": names }))?;
    let task = read_back(be, &result).unwrap_or_else(|| result.clone());
    let change = match method {
        "tag.add" => render::Change::Added,
        _ => render::Change::Removed,
    };
    let now = crate::clock::now();
    let text = render::tag_changed(ctx, &result, &task, change, &names, now);
    Ok((result, text))
}

pub(crate) fn run_dep(
    be: &mut Backend,
    ctx: &Ctx,
    method: &str,
    r#ref: String,
    depends_on: String,
) -> CmdOutcome {
    let result = be.call(method, &json!({ "ref": r#ref, "depends_on": depends_on }))?;
    let task = read_back(be, &result).unwrap_or_else(|| result.clone());
    let change = match method {
        "dependency.add" => render::Change::Added,
        _ => render::Change::Removed,
    };
    let text = render::dep_changed(
        ctx,
        &result,
        &task,
        change,
        &depends_on,
        crate::clock::now(),
    );
    Ok((result, text))
}

/// D21: the one explicit way to move the default project. Validation (exists,
/// not archived) lives in the core, not here — the CLI is one of three callers
/// of `project.use` and the rule has to hold for all of them.
pub(crate) fn run_use(be: &mut Backend, ctx: &Ctx, name: String) -> CmdOutcome {
    let result = be.call("project.use", &json!({ "name": name }))?;
    let text = render::default_switched(ctx, &result);
    Ok((result, text))
}

/// D22: take a project out of rotation. Same shape as [`run_use`] — the name is
/// a lookup the core resolves, so an unknown one is `not_found` (exit 4) from
/// the engine and not from a second copy of the rule here.
///
/// The interesting half is the response, not the request: `project.archive`
/// clears the default project when it archives the one the `default_project`
/// key names, and `default_cleared` is how it says so. Dropping that field on
/// the floor here would make the CLI the surface on which "where does a bare
/// `tasqx add` land" changed with nobody told — the invisible-state failure D21
/// and D22 exist to close, arriving through the one verb that was never wired
/// to a terminal.
pub(crate) fn run_archive(be: &mut Backend, ctx: &Ctx, name: String) -> CmdOutcome {
    let result = be.call("project.archive", &json!({ "name": name }))?;
    let text = render::project_archived(ctx, &result);
    Ok((result, text))
}

/// D215: put an archived project back into rotation. The mirror of
/// [`run_archive`]; the core decides unknown (exit 4) and not-archived (exit 5).
pub(crate) fn run_unarchive(be: &mut Backend, ctx: &Ctx, name: String) -> CmdOutcome {
    let result = be.call("project.unarchive", &json!({ "name": name }))?;
    let text = render::project_unarchived(ctx, &result);
    Ok((result, text))
}

pub(crate) fn run_projects(be: &mut Backend, ctx: &Ctx, all: bool) -> CmdOutcome {
    let result = be.call("project.list", &json!({ "include_archived": all }))?;
    let text = render::project_table(ctx, &result);
    Ok((result, text))
}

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
    let mut group_by = tasqx_core::engine::SUMMARY_GROUP_BY[0].to_string();
    let mut rest: &[String] = args;
    if let Some(first) = args.first() {
        if tasqx_core::engine::SUMMARY_GROUP_BY.contains(&first.as_str()) {
            group_by = first.clone();
            rest = &args[1..];
        } else if !first.chars().any(|c| ":+-@".contains(c)) {
            return Err(ApiError::bad_request(format!(
                "unknown group_by {first:?} (expected {})",
                tasqx_core::engine::SUMMARY_GROUP_BY.join(", ")
            )));
        }
    }
    if let Some(w) = rest
        .iter()
        .find(|w| tasqx_core::engine::SUMMARY_GROUP_BY.contains(&w.as_str()))
    {
        return Err(ApiError::bad_request(format!(
            "{w:?} is a group_by axis, and a report groups by one axis, as the first word; \
             to match titles containing {w:?} write title:{w}"
        )));
    }
    let mut params = json!({
        "group_by": group_by,
        "metrics": tasqx_core::engine::SUMMARY_METRICS,
    });
    if !rest.is_empty() {
        params["filter"] = Value::String(tasqx_core::filter::from_argv(rest));
    }
    if all {
        params["all"] = Value::Bool(true);
    }
    if let Some(s) = since {
        params["since"] = Value::String(datetime::parse_when(&s, now)?);
    }
    if let Some(u) = until {
        params["until"] = Value::String(datetime::parse_when(&u, now)?);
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

/// `tasqx memory add|search|rm|import` (DESIGN.md §12-D41).
pub(crate) fn run_memory(be: &mut Backend, ctx: &Ctx, action: &MemoryAction) -> CmdOutcome {
    match action {
        MemoryAction::Add {
            title,
            body,
            source,
            project,
            standing,
        } => {
            let mut params = json!({ "title": title, "body": body });
            if let Some(s) = source {
                params["source"] = json!(s);
            }
            if let Some(p) = project {
                params["project"] = json!(p);
            }
            if *standing {
                params["standing"] = json!(true);
            }
            let result = be.call("memory.add", &params)?;
            let mut text = format!(
                "Stored {}  ·  {}\n",
                render::san(result["id"].as_str().unwrap_or("?")),
                render::san(title)
            );
            if let Some(hint) = result["hint"].as_str() {
                text.push_str(&render::san(hint));
                text.push('\n');
            }
            push_warnings(&mut text, &result);
            render::similar_notes(&result)
                .into_iter()
                .for_each(crate::note_after_output);
            Ok((result, text))
        }
        MemoryAction::Search {
            query,
            limit,
            scope,
            raw,
            mode,
            min_similarity,
            source_prefix,
        } => {
            let mut params = json!({ "query": query.join(" ") });
            if let Some(s) = source_prefix {
                params["source_prefix"] = json!(s);
            }
            if let Some(n) = limit {
                params["limit"] = json!(n);
            }
            if let Some(s) = scope {
                params["scope"] = json!(s);
            }
            if *raw {
                params["raw"] = json!(true);
            }
            if let Some(m) = mode {
                params["mode"] = json!(m);
            }
            if let Some(f) = min_similarity {
                params["min_similarity"] = json!(f);
            }
            let result = call_with_workdir(&mut |m, p| be.call(m, p), "memory.search", params)?;
            let text = render::memory_hits(ctx, &result, &query.join(" "), *raw, scope.as_deref());
            Ok((result, text))
        }
        MemoryAction::Show { id } => {
            let result =
                call_with_workdir(&mut |m, p| be.call(m, p), "memory.get", json!({ "id": id }))?;
            let source = result["source"].as_str().unwrap_or("—");
            let body = tasqx_core::frontmatter::flatten(result["body"].as_str().unwrap_or(""));
            let stale = render::stale_refs_line(&render::stale_refs(&result))
                .map(|l| format!("{}\n", ctx.paint("muted", &l)))
                .unwrap_or_default();
            let text = format!(
                "{}  ({})\n{stale}{}\n",
                render::san(result["title"].as_str().unwrap_or("?")),
                render::san(source),
                render::san_multiline(&body),
            );
            Ok((result, text))
        }
        MemoryAction::Verify { id, project } => {
            run_memory_verify(be, id.as_deref(), project.as_deref())
        }
        MemoryAction::Rm { id } => {
            let result = be.call("memory.remove", &json!({ "id": id }))?;
            let text = format!("Removed {}\n", render::san(id));
            Ok((result, text))
        }
        MemoryAction::Import {
            path,
            refresh,
            project,
        } => match (refresh, path) {
            (true, _) => run_memory_refresh(be, ctx),
            (false, Some(path)) => run_memory_import(be, ctx, path, project.as_deref()),
            (false, None) => Err(tasqx_core::ApiError::bad_request(
                "memory import needs a path, or --refresh to re-read the files already imported",
            )),
        },
        MemoryAction::List {
            limit,
            offset,
            project,
            standing,
            include_unscoped,
            unscoped_only,
        } => {
            let mut params = json!({ "offset": offset });
            if let Some(n) = limit {
                params["limit"] = json!(n);
            }
            if let Some(p) = project {
                params["project"] = json!(p);
            }
            if *standing {
                params["standing"] = json!(true);
            }
            if *include_unscoped {
                params["include_unscoped"] = json!(true);
            }
            if *unscoped_only {
                params["unscoped_only"] = json!(true);
            }
            let result = be.call("memory.list", &params)?;
            let text = render::memory_table(ctx, &result, crate::clock::now());
            Ok((result, text))
        }
        MemoryAction::Update {
            id,
            title,
            body,
            source,
            project,
            no_project,
            standing,
            expected_rev,
        } => {
            let mut params = json!({ "id": id });
            if let Some(t) = title {
                params["title"] = json!(t);
            }
            if let Some(b) = body {
                params["body"] = json!(b);
            }
            if let Some(s) = source {
                params["source"] = json!(s);
            }
            if let Some(p) = project {
                params["project"] = json!(p);
            }
            if *no_project {
                params["project"] = Value::Null;
            }
            if let Some(st) = standing {
                params["standing"] = json!(st);
            }
            if let Some(rev) = expected_rev {
                params["expected_rev"] = json!(rev);
            }
            let result = be.call("memory.update", &params)?;
            let mut text = format!(
                "Updated {}  ·  {}  (rev {})\n",
                render::san(result["id"].as_str().unwrap_or("?")),
                render::san(result["title"].as_str().unwrap_or("?")),
                result["_rev"].as_i64().unwrap_or(0)
            );
            push_warnings(&mut text, &result);
            Ok((result, text))
        }
    }
}

/// D249: a person reads the engine's `warnings` here, a JSON caller reads the key.
fn push_warnings(text: &mut String, result: &Value) {
    for w in result["warnings"].as_array().into_iter().flatten() {
        if let Some(w) = w.as_str() {
            text.push_str(&render::san(w));
            text.push('\n');
        }
    }
}

/// `tasqx note …` (D241): capture a note, print one, or change one. A first
/// word naming a note followed by anything but a subverb is refused rather
/// than stored, because `tasqx note 42 "…"` annotated task 42 until the
/// `note` alias of `annotate` went.
pub(crate) fn run_note(
    be: &mut Backend,
    ctx: &Ctx,
    action: Option<NoteAction>,
    text: Vec<String>,
    project: Option<String>,
) -> CmdOutcome {
    let Some(action) = action else {
        let (mark, words) = crate::argv::note_words(&text);
        let first = words.first().map(String::as_str).unwrap_or_default();
        if mark == Some(crate::argv::NOTE_SUBVERB)
            && words.get(1).is_none_or(|w| crate::argv::names_a_note(w))
        {
            let n = words.get(1).map_or("<n>", String::as_str);
            return Err(tasqx_core::ApiError::bad_request(format!(
                "did you mean: tasqx note {n} {first}? To store this as text, put -- before it"
            )));
        }
        if mark.is_none() && crate::argv::names_a_note(first) {
            if words.len() == 1 {
                if project.is_some() {
                    return Err(tasqx_core::ApiError::bad_request(format!(
                        "`tasqx note {first}` prints a note and takes no --project"
                    )));
                }
                let result = be.call("note.get", &json!({ "id": first }))?;
                let text = render::note_shown(ctx, &result, crate::clock::now());
                return Ok((result, text));
            }
            return Err(tasqx_core::ApiError::bad_request(format!(
                "`tasqx note {first}` takes edit, archive, unarchive, rm or promote next; \
                 to annotate task {first}, use: tasqx annotate {first} \"…\""
            )));
        }
        let mut params = json!({ "body": words.join(" ") });
        if let Some(p) = project {
            params["project"] = json!(p);
        }
        let result = be.call("note.add", &params)?;
        let text = note_echo(ctx, "Noted", &result, NoteLine::WithBody);
        return Ok((result, text));
    };
    let (result, text) = match action {
        NoteAction::Edit { id, text } => {
            let held = be.call("note.get", &json!({ "id": id }))?;
            let result = be.call(
                "note.update",
                &json!({
                    "id": id,
                    "body": crate::argv::note_words(&text).1.join(" "),
                    "expected_rev": held["_rev"],
                }),
            )?;
            let text = note_echo(ctx, "Updated note", &result, NoteLine::WithBody);
            (result, text)
        }
        NoteAction::Archive { id } => {
            let result = be.call("note.update", &json!({ "id": id, "status": "archived" }))?;
            let text = note_echo(ctx, "Archived note", &result, NoteLine::HeadOnly);
            (result, text)
        }
        NoteAction::Unarchive { id } => {
            let result = be.call("note.update", &json!({ "id": id, "status": "open" }))?;
            let text = note_echo(ctx, "Unarchived note", &result, NoteLine::HeadOnly);
            (result, text)
        }
        NoteAction::Rm { id } => {
            let gone = be.call("note.get", &json!({ "id": id }))?;
            let result = be.call("note.remove", &json!({ "id": id }))?;
            let head = note_echo(ctx, "Removed note", &result, NoteLine::HeadOnly);
            let head = head.trim_end();
            let plain = format!("Removed note #{}", result["short_id"]);
            let room = ctx.cols.saturating_sub(render::width(&plain) + 5);
            let line = render::san(render::note_first_line(gone["body"].as_str().unwrap_or("")));
            let text = format!(
                "{head}  {}  {}\n",
                ctx.mid(),
                render::truncate(&line, room, ctx.caps.unicode)
            );
            (result, text)
        }
        NoteAction::Promote { id, to, title } => {
            let mut params = json!({ "id": id, "to": to });
            if let Some(t) = title {
                params["title"] = json!(t);
            }
            let result = be.call("note.promote", &params)?;
            let mut text = if let Some(task) = result.get("task") {
                let card = read_back(be, task).unwrap_or_else(|| task.clone());
                render::added(ctx, &card, crate::clock::now())
            } else {
                format!(
                    "Stored {}  ·  {}\n",
                    render::san(result["doc"]["id"].as_str().unwrap_or("?")),
                    render::san(result["doc"]["title"].as_str().unwrap_or("?"))
                )
            };
            text.push_str(&note_echo(
                ctx,
                "Archived note",
                &result["note"],
                NoteLine::HeadOnly,
            ));
            (result, text)
        }
    };
    Ok((result, text))
}

/// Whether a note write's echo carries the note's first line.
#[derive(Clone, Copy)]
enum NoteLine {
    WithBody,
    HeadOnly,
}

/// A note write's echo: the verb, the note's number and, for a write that
/// set the text, its first line, whole, so a URL in it stays copyable. The
/// outcome carries the weight, as every write echo's does (D126).
fn note_echo(ctx: &Ctx, verb: &str, note: &Value, line: NoteLine) -> String {
    let head = format!(
        "{} #{}",
        ctx.paint("card.strong", verb),
        note["short_id"].as_i64().unwrap_or(0)
    );
    match line {
        NoteLine::WithBody => format!(
            "{head}  {}  {}\n",
            ctx.mid(),
            render::san(render::note_first_line(note["body"].as_str().unwrap_or("")))
        ),
        NoteLine::HeadOnly => format!("{head}\n"),
    }
}

/// `tasqx notes` (D241): one `note.list` read, drawn as a table.
pub(crate) fn run_notes(be: &mut Backend, ctx: &Ctx, params: Value) -> CmdOutcome {
    let result = be.call("note.list", &params)?;
    let open_only = params["status"] == "open";
    let text = render::notes_table(ctx, &result, crate::clock::now(), open_only);
    Ok((result, text))
}

/// `tasqx tokens recompute [--apply]` (DESIGN.md §12-D50, Decision 3).
///
/// The polarity flip happens here and nowhere else: the CLI speaks opt-in
/// destruction (`--apply`) while the engine speaks opt-out safety
/// (`dry_run`, defaulting true). Sending `dry_run` explicitly rather than
/// omitting it keeps this command's behaviour pinned to its own flag instead
/// of to whatever default a future engine revision ships.
pub(crate) fn run_tokens(be: &mut Backend, ctx: &Ctx, action: &TokensAction) -> CmdOutcome {
    match action {
        TokensAction::Recompute { apply } => {
            let result = be.call("tokens.recompute", &json!({ "dry_run": !apply }))?;
            let text = render::tokens_recompute(ctx, &result);
            Ok((result, text))
        }
        TokensAction::Add {
            r#ref,
            total,
            input,
            output,
            cache_read,
            cache_creation,
            tool,
            model,
        } => {
            let mut params = json!({
                "ref": r#ref,
                "tool": tool,
                "source": tasqx_core::tokens::SOURCE_SELF_REPORT,
                "confidence": tasqx_core::tokens::CONFIDENCE_MEDIUM,
            });
            if let Some(m) = model {
                params["model"] = json!(m);
            }
            for (key, value) in [
                ("total_tokens", total),
                ("input_tokens", input),
                ("output_tokens", output),
                ("cache_read_tokens", cache_read),
                ("cache_creation_tokens", cache_creation),
            ] {
                if let Some(v) = value {
                    params[key] = json!(v);
                }
            }
            let result = be.call("token.add", &params)?;
            let text = render::token_added(&result);
            Ok((result, text))
        }
    }
}

/// One doc per file. A directory imports its direct `*.md` children; finding
/// none is an error, not `Imported 0` at exit 0 — the same never-say-nothing
/// rule `import` learned for truncated task files.
pub(crate) fn run_memory_import(
    be: &mut Backend,
    ctx: &Ctx,
    path: &str,
    project: Option<&str>,
) -> CmdOutcome {
    let (docs, alias_groups) = memory_docs_from_path(path)?;
    let batch_sources: Vec<(String, Option<String>)> = docs
        .iter()
        .filter_map(|d| {
            let origin = d["origin_path"].as_str().map(String::from);
            d["source"].as_str().map(|s| (s.to_string(), origin))
        })
        .collect();
    let mut params = json!({ "docs": docs });
    if let Some(p) = project {
        params["project"] = json!(p);
    }
    let mut result = be.call("memory.import", &params)?;
    let imported = result["imported"].as_u64().unwrap_or(0);
    let replaced = result["replaced"].as_u64().unwrap_or(0);
    let unchanged = result["unchanged"].as_u64().unwrap_or(0);
    let mut text = match (replaced, unchanged) {
        (0, 0) => format!("Imported {imported} doc(s) into memory\n"),
        (0, u) => format!("Imported {imported} doc(s) into memory ({u} unchanged)\n"),
        (r, 0) => format!(
            "Imported {imported} doc(s) into memory ({r} replaced; the previous text is not \
             recoverable)\n"
        ),
        (r, u) => format!(
            "Imported {imported} doc(s) into memory ({r} replaced, {u} unchanged; the previous \
             text is not recoverable)\n"
        ),
    };
    for doc in result["replaced_docs"].as_array().into_iter().flatten() {
        text.push_str(&render::note_line(
            ctx,
            &format!(
                "replaced {} ({}), previously titled {:?}",
                render::san(doc["source"].as_str().unwrap_or("?")),
                render::san(doc["id"].as_str().unwrap_or("?")),
                render::san(doc["previous_title"].as_str().unwrap_or("")),
            ),
        ));
    }
    for group in &alias_groups {
        text.push_str(&render::note_line(
            ctx,
            &format!(
                "{} symlink alias(es) skipped: {} also reached via {}",
                group.via.len(),
                group.source,
                group.via.join(", ")
            ),
        ));
    }
    result["aliases_skipped"] = json!(alias_groups
        .iter()
        .map(|g| json!({ "source": g.source, "via": g.via }))
        .collect::<Vec<_>>());

    let (superseded_text, superseded_json) = superseded_report(
        ctx,
        find_superseded_sources(&mut |m, p| be.call(m, p), &batch_sources),
    );
    text.push_str(&superseded_text);
    if let Some(v) = superseded_json {
        result["superseded"] = v;
    }
    Ok((result, text))
}

/// D235: `method` with this shell's directory as `workdir`, so `stale_refs`
/// is checked in the caller's checkout. A daemon started from an older build
/// is not restarted on a version change and refuses the key it does not
/// know; that exact refusal is retried once without it, and the answer then
/// simply carries no `stale_refs`.
pub(crate) fn call_with_workdir(
    call: &mut dyn FnMut(&str, &Value) -> Result<Value, tasqx_core::ApiError>,
    method: &str,
    mut params: Value,
) -> Result<Value, tasqx_core::ApiError> {
    if let Some(dir) = std::env::current_dir()
        .ok()
        .and_then(|d| d.to_str().map(String::from))
    {
        params["workdir"] = json!(dir);
    }
    match call(method, &params) {
        Err(e)
            if e.code == tasqx_core::ErrorCode::BadRequest
                && e.message
                    .starts_with(&format!("unknown params key `workdir` for {method} ")) =>
        {
            if let Some(obj) = params.as_object_mut() {
                obj.remove("workdir");
            }
            call(method, &params)
        }
        other => other,
    }
}

/// `tasqx memory verify [id] [--project P]` (D235): each doc's cited files and
/// symbols against the git toplevel of THIS process's working directory —
/// checked here, not by the engine, so a daemon's own directory never stands
/// in for the caller's. Docs are read through `memory.list` and `memory.get`;
/// no method of its own. Every doc is in `--json`; the text names the stale
/// ones (or the one asked for) and a count per status.
///
/// A sweep is a report: a doc whose read fails mid-sweep (removed by another
/// writer, say) is reported as `error` with the message and the sweep goes
/// on, exiting 0. A doc named by id that cannot be read is the command's own
/// failure, with that error's exit code.
pub(crate) fn run_memory_verify(
    be: &mut Backend,
    id: Option<&str>,
    project: Option<&str>,
) -> CmdOutcome {
    use tasqx_core::memory_doc::{verify_refs, RefRoot, RefStatus};
    let ids: Vec<String> = match id {
        Some(id) => vec![id.to_string()],
        None => {
            let mut params = json!({});
            if let Some(p) = project {
                params["project"] = json!(p);
            }
            let list = be.call("memory.list", &params)?;
            list["docs"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|d| d["id"].as_str().map(String::from))
                .collect()
        }
    };
    let root = std::env::current_dir().ok().and_then(|d| RefRoot::at(&d));
    let statuses = [
        RefStatus::Ok,
        RefStatus::MissingPath,
        RefStatus::MissingSymbol,
        RefStatus::Unverifiable,
    ];
    let (mut counts, mut errors) = ([0usize; 4], 0usize);
    let (mut docs, mut text) = (Vec::new(), String::new());
    let sweep = id.is_none();
    for id in &ids {
        let doc = match be.call("memory.get", &json!({ "id": id })) {
            Ok(doc) => doc,
            Err(e) if sweep => {
                errors += 1;
                text.push_str(&format!(
                    "error  {}  {}\n",
                    render::san(id),
                    render::san(&e.message)
                ));
                docs.push(json!({ "id": id, "status": "error", "error": e.message }));
                continue;
            }
            Err(e) => return Err(e),
        };
        if let Some(root) = &root {
            root.clear_cache();
        }
        let check = verify_refs(
            doc["source"].as_str(),
            doc["body"].as_str().unwrap_or_default(),
            doc["project"].as_str(),
            root.as_ref(),
        );
        counts[match check.status {
            RefStatus::Ok => 0,
            RefStatus::MissingPath => 1,
            RefStatus::MissingSymbol => 2,
            RefStatus::Unverifiable => 3,
        }] += 1;
        let stale = matches!(
            check.status,
            RefStatus::MissingPath | RefStatus::MissingSymbol
        );
        if stale || !sweep {
            text.push_str(&format!(
                "{}  {}  {}\n",
                check.status.as_str(),
                render::san(id),
                render::san(doc["title"].as_str().unwrap_or("?")),
            ));
            for r in &check.stale_refs {
                text.push_str(&format!("  gone: {}\n", render::san(r)));
            }
        }
        docs.push(json!({
            "id": id,
            "title": doc["title"],
            "source": doc["source"],
            "status": check.status.as_str(),
            "stale_refs": check.stale_refs,
        }));
    }
    let summary: Vec<String> = statuses
        .iter()
        .zip(counts)
        .map(|(s, n)| format!("{n} {}", s.as_str()))
        .collect();
    let top = root.as_ref().map(|r| r.toplevel().display().to_string());
    text.push_str(&format!(
        "{} checked against {}: {}\n",
        ids.len() - errors,
        render::san(top.as_deref().unwrap_or("no git checkout")),
        summary.join(", "),
    ));
    if errors > 0 {
        text.push_str(&format!("{errors} could not be read\n"));
    }
    Ok((json!({ "root": top, "docs": docs }), text))
}

/// `tasqx memory import --refresh` (#789): the sweep over what is already
/// imported, rather than a directory read again.
///
/// No path, because the store already records which file each doc came from
/// (D180). The engine does the comparing; this prints one line per doc it
/// re-read and one per file it could not, then the four counts. A missing
/// file is NOT an error — the sweep found it and said so, the doc is still
/// there, and exiting non-zero would make a routine `--refresh` in a script
/// fail over a file somebody moved.
pub(crate) fn run_memory_refresh(be: &mut Backend, ctx: &Ctx) -> CmdOutcome {
    let result = be.call("memory.refresh", &json!({}))?;
    let rows = |key: &str| -> Vec<Value> { result[key].as_array().cloned().unwrap_or_default() };
    let (refreshed, missing) = (rows("refreshed"), rows("missing"));
    let source_of = |doc: &Value| {
        render::san(
            doc["source"]
                .as_str()
                .or_else(|| doc["id"].as_str())
                .unwrap_or("?"),
        )
    };

    let mut text = String::new();
    for doc in &refreshed {
        text.push_str(&render::note_line(
            ctx,
            &format!("refreshed {}", source_of(doc)),
        ));
    }
    let field = |doc: &Value, k: &str| render::san(doc[k].as_str().unwrap_or("?"));
    for doc in &rows("rekeyed") {
        text.push_str(&render::note_line(
            ctx,
            &format!("re-keyed {} to {}", field(doc, "from"), field(doc, "to")),
        ));
    }
    for doc in &rows("rekey_blocked") {
        text.push_str(&render::note_line(
            ctx,
            &format!(
                "{} stays {}: {} is held by doc {}",
                field(doc, "id"),
                field(doc, "from"),
                field(doc, "to"),
                field(doc, "held_by"),
            ),
        ));
    }
    for doc in &missing {
        text.push_str(&render::note_line(
            ctx,
            &format!(
                "{} is gone from {} — the doc is kept; `tasqx memory rm {}` retires it",
                source_of(doc),
                render::san(doc["origin_path"].as_str().unwrap_or("?")),
                render::san(doc["id"].as_str().unwrap_or("?")),
            ),
        ));
    }
    let n = |key: &str| result[key].as_u64().unwrap_or(0);
    text.push_str(&format!(
        "{} checked, {} refreshed, {} unchanged, {} missing\n",
        n("checked"),
        refreshed.len(),
        n("unchanged"),
        missing.len(),
    ));
    Ok((result, text))
}

/// Turns `find_superseded_sources`'s outcome into what `run_memory_import`
/// prints and stores: on `Ok`, one `note:` line per candidate plus the
/// `superseded` JSON array; on `Err`, one `note:` line saying the check could
/// not run, and no `superseded` key. Split out from `run_memory_import` so the
/// best-effort behaviour is a unit test away from needing a `memory.list` call
/// that actually fails, which nothing in the CLI's own test harness can force.
fn superseded_report(
    ctx: &Ctx,
    found: Result<Vec<SupersededSource>, tasqx_core::ApiError>,
) -> (String, Option<Value>) {
    match found {
        Ok(superseded) => {
            let mut text = String::new();
            for s in &superseded {
                let line = if s.same_file {
                    format!(
                        "{} is an older key of the same file as {}; remove it with `tasqx \
                         memory rm {}`",
                        s.source,
                        s.matches.join(" or "),
                        s.id
                    )
                } else {
                    format!(
                        "{} has no recorded file; if it is an older key of {}, remove it with \
                         `tasqx memory rm {}`",
                        s.source,
                        s.matches.join(" or "),
                        s.id
                    )
                };
                text.push_str(&render::note_line(ctx, &line));
            }
            let json = (!superseded.is_empty()).then(|| {
                json!(superseded
                    .iter()
                    .map(|s| json!({
                        "id": s.id,
                        "source": s.source,
                        "matches": s.matches,
                        "same_file": s.same_file,
                    }))
                    .collect::<Vec<_>>())
            });
            (text, json)
        }
        Err(e) => (
            render::note_line(
                ctx,
                &format!(
                    "the older-spelling check could not run ({e}); the import itself succeeded"
                ),
            ),
            None,
        ),
    }
}

/// One old-spelling candidate `run_memory_import` found: a doc whose
/// `source` this batch did not write, but whose path is a `/`-suffix match
/// of a source the batch DID write (or vice versa) — the shape an old
/// `docs/`-relative or absolute spelling of the same file takes now that
/// D174/#784 moved `source` to the git-toplevel-relative form.
struct SupersededSource {
    id: String,
    source: String,
    matches: Vec<String>,
    /// #972: the stored doc's recorded file IS the file a match was read
    /// from. False means no file is recorded for it, so this is a hint.
    same_file: bool,
}

/// True when `a` and `b` (both `/`-normalised, a leading `./` dropped) look
/// like two spellings of the same file: one ends with `/` + the other, or
/// they are equal outright. A bare file-name compare would flag `guides/a.md`
/// as an older spelling of `docs/a.md`; a suffix compare on the WHOLE
/// remaining path does not.
///
/// Backslashes fold to `/` on Windows only, where `\` is the separator; on
/// unix it is legal inside one file name, and `docs/a\b.md` is its own key
/// (#804, as `slash_joined` keeps it, #798).
fn is_path_suffix_match(a: &str, b: &str) -> bool {
    #[cfg(windows)]
    let (a, b) = (a.replace('\\', "/"), b.replace('\\', "/"));
    let (a, b) = (a.trim_start_matches("./"), b.trim_start_matches("./"));
    a == b || a.ends_with(&format!("/{b}")) || b.ends_with(&format!("/{a}"))
}

/// Which of `batch` (each entry's `source` and origin file) a stored doc
/// keyed on `source` may be an older key of, and whether that is certain.
///
/// #972: since D203 led every key with the repo's directory name, a legacy
/// bare `README.md` suffix-matches EVERY repo's `<repo>/README.md` — so a
/// suffix alone no longer says "same file". A recorded origin settles it:
/// only batch entries read from that very file count (`same_file`), and a
/// recorded file that is none of them means another repo's doc, not
/// reported. With no recorded file, every suffix match is listed as a hint.
fn superseded_matches(
    source: &str,
    origin: Option<&str>,
    batch: &[(String, Option<String>)],
) -> Option<(Vec<String>, bool)> {
    let matches: Vec<String> = batch
        .iter()
        .filter(|(b, b_origin)| {
            is_path_suffix_match(source, b) && origin.is_none_or(|o| b_origin.as_deref() == Some(o))
        })
        .map(|(b, _)| b.clone())
        .collect();
    (!matches.is_empty()).then_some((matches, origin.is_some()))
}

/// Docs whose `source` looks like an older spelling of something this batch
/// just imported: not itself one of `batch`'s sources, but a path-suffix
/// match of one, narrowed by the stored origin file (`superseded_matches`).
/// One `memory.list` call — no `limit`, which is that method's own spelling
/// for "everything" — is the only cheap way to find a doc whose source might
/// be anywhere in the store, so this is a single full scan rather than a page
/// loop; `memory.list` carries no origin, so each suffix candidate (rare)
/// costs one `memory.get` for it.
///
/// A candidate whose `memory.get` fails (removed since the list, say) is
/// skipped, not fatal: a `?` there threw away every match the scan had
/// already confirmed. Only `memory.list` failing ends the scan.
///
/// `call` is `Backend::call` as a closure — a seam, because `Backend::Local`
/// cannot make one `memory.get` fail while the list still names its doc.
fn find_superseded_sources(
    call: &mut dyn FnMut(&str, &Value) -> Result<Value, tasqx_core::ApiError>,
    batch: &[(String, Option<String>)],
) -> Result<Vec<SupersededSource>, tasqx_core::ApiError> {
    if batch.is_empty() {
        return Ok(Vec::new());
    }
    let result = call("memory.list", &json!({}))?;
    let docs = result["docs"].as_array().cloned().unwrap_or_default();
    let mut out = Vec::new();
    for doc in docs {
        let Some(source) = doc["source"].as_str() else {
            continue;
        };
        if source.is_empty()
            || batch.iter().any(|(b, _)| b == source)
            || superseded_matches(source, None, batch).is_none()
        {
            continue;
        }
        let id = doc["id"].as_str().unwrap_or_default().to_string();
        let Ok(full) = call("memory.get", &json!({ "id": id })) else {
            continue;
        };
        if let Some((matches, same_file)) =
            superseded_matches(source, full["origin_path"].as_str(), batch)
        {
            out.push(SupersededSource {
                id,
                source: source.to_string(),
                matches,
                same_file,
            });
        }
    }
    Ok(out)
}

/// One alias group `memory_docs_from_path` collapsed onto a single doc: the
/// `source` the winning file computed, and every symlink path that reached
/// the same `source` without becoming its own doc.
pub(crate) struct AliasGroup {
    pub(crate) source: String,
    pub(crate) via: Vec<String>,
}

/// True when `symlink_metadata` says `path` IS a symlink — the file-type
/// check `memory_docs_from_path` uses to pick a group's winner (#798), rather
/// than `std::fs::metadata`, which follows the link and would answer for
/// whatever it points at instead.
fn is_symlink(path: &std::path::Path) -> bool {
    std::fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

/// Read `path` (a file, or a directory's direct `*.md` children) into
/// `memory.import` doc objects, plus one alias group per `source` this batch
/// reached more than once.
///
/// `import_source` canonicalises (D179), so a directory holding `a.md` and a
/// symlink `b.md -> a.md` computes the SAME `source` for both — and
/// `memory.import` refuses a batch with a duplicated source outright (D174).
/// Rather than surface that refusal, the alias is dropped here before the
/// batch is built: a NON-symlink entry wins its group regardless of where it
/// sorts (#798 — a sorted-first alias used to win and name the real file as
/// the one skipped), and every entry `symlink_metadata` actually marks as a
/// symlink is reported as an alias of the winner.
///
/// Pure I/O — no store access — so the whole failure surface of an import is
/// exhausted before anything is written.
pub(crate) fn memory_docs_from_path(
    path: &str,
) -> Result<(Vec<Value>, Vec<AliasGroup>), tasqx_core::ApiError> {
    let meta = std::fs::metadata(path)
        .map_err(|e| tasqx_core::ApiError::bad_request(format!("cannot read {path}: {e}")))?;
    let files: Vec<std::path::PathBuf> = if meta.is_dir() {
        let mut found: Vec<std::path::PathBuf> = std::fs::read_dir(path)
            .map_err(|e| tasqx_core::ApiError::bad_request(format!("cannot read {path}: {e}")))?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|p| {
                p.is_file()
                    && p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("md"))
            })
            .collect();
        found.sort();
        if found.is_empty() {
            return Err(tasqx_core::ApiError::bad_request(format!(
                "no .md files found in {path} — memory import takes a markdown file or a \
                 directory containing them"
            )));
        }
        found
    } else {
        vec![std::path::PathBuf::from(path)]
    };

    let sourced: Vec<(String, &std::path::Path)> = files
        .iter()
        .map(|f| (tasqx_core::memory_doc::import_source(f), f.as_path()))
        .collect();

    let mut winners: Vec<(&std::path::Path, String)> = Vec::new();
    let mut aliases: Vec<AliasGroup> = Vec::new();
    let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for (source, _) in &sourced {
        if !seen.insert(source) {
            continue;
        }
        let group: Vec<&std::path::Path> = sourced
            .iter()
            .filter(|(s, _)| s == source)
            .map(|(_, p)| *p)
            .collect();
        let winner_idx = group.iter().position(|p| !is_symlink(p)).unwrap_or(0);
        let via: Vec<String> = group
            .iter()
            .enumerate()
            .filter(|&(i, p)| i != winner_idx && is_symlink(p))
            .map(|(_, p)| p.display().to_string())
            .collect();
        winners.push((group[winner_idx], source.clone()));
        if !via.is_empty() {
            aliases.push(AliasGroup {
                source: source.clone(),
                via,
            });
        }
    }

    let mut docs = Vec::new();
    for (file, source) in &winners {
        let (title, body) = tasqx_core::memory_doc::read_doc(file)?;
        let mut doc = json!({
            "title": title,
            "body": body,
            "source": source,
            "origin_path": canonical(file).to_string_lossy(),
        });
        if let Ok(meta) = std::fs::metadata(file) {
            doc["origin_size"] = json!(meta.len());
            if let Some(secs) = tasqx_core::memory_doc::unix_seconds(&meta) {
                doc["origin_mtime"] = json!(secs);
            }
        }
        docs.push(doc);
    }
    Ok((docs, aliases))
}

/// `file`'s canonical absolute path, falling back to the path as given when
/// the filesystem cannot answer — a broken symlink, or a race with whoever is
/// editing the directory being imported. Shared by `source` (D179) and
/// `origin_path` (D180) so the two can never disagree about which file this
/// is.
fn canonical(file: &std::path::Path) -> std::path::PathBuf {
    std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf())
}

pub(crate) fn run_export(
    be: &mut Backend,
    filter: &[String],
    include_unscoped: bool,
    out: Option<String>,
) -> CmdOutcome {
    let mut params = json!({});
    if !filter.is_empty() {
        params["filter"] = Value::String(tasqx_core::filter::from_argv(filter));
    }
    if include_unscoped {
        params["include_unscoped"] = Value::Bool(true);
    }
    let scratch = match &out {
        Some(path) => {
            let target = std::path::absolute(path).map_err(|e| {
                tasqx_core::ApiError::bad_request(format!("cannot resolve {path}: {e}"))
            })?;
            let dir = target.parent().unwrap_or(std::path::Path::new("/"));
            std::fs::create_dir_all(dir).map_err(|e| {
                tasqx_core::ApiError::bad_request(format!("cannot create {}: {e}", dir.display()))
            })?;
            let name = target.file_name().unwrap_or_default().to_string_lossy();
            let tmp = dir.join(format!(".{name}.export-{}", std::process::id()));
            let _ = std::fs::remove_file(&tmp);
            params["out_path"] = Value::String(tmp.to_string_lossy().into_owned());
            Some((target, tmp))
        }
        None => None,
    };
    let answer = be.call("store.export", &params)?;
    let result = match &scratch {
        Some((_, tmp)) => {
            let read = std::fs::read(tmp);
            let _ = std::fs::remove_file(tmp);
            let bytes = read.map_err(|e| {
                tasqx_core::ApiError::internal(format!("cannot read {}: {e}", tmp.display()))
            })?;
            serde_json::from_slice(&bytes).map_err(|e| {
                tasqx_core::ApiError::internal(format!("the export is not JSON: {e}"))
            })?
        }
        None => answer.clone(),
    };
    let dropped = result
        .get("dropped_dependencies")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    if dropped > 0 {
        let unicode = crate::theme::Caps::detect_stderr().unicode;
        eprintln!(
            "{}",
            render::export_note(dropped, crate::theme::detect_stderr_cols(), unicode)
        );
    }
    let text = format!(
        "{}\n",
        serde_json::to_string_pretty(&result).unwrap_or_default()
    );
    let Some((target, _)) = scratch else {
        return Ok((result, text));
    };
    write_atomically(&target, &text)?;
    let mut summary = answer;
    if let Some(o) = summary.as_object_mut() {
        o.remove("out_path");
    }
    let path = target.to_string_lossy().into_owned();
    summary["path"] = json!(path);
    summary["bytes"] = json!(text.len());
    let tasks = summary["tasks"].as_i64().unwrap_or(0);
    let mut text = format!("Wrote {tasks} tasks → {path}\n");
    let left_out: Vec<String> = [
        ("removed_annotations", "removed notes"),
        (
            "dropped_events",
            "events of what this export does not carry",
        ),
        (
            "skipped_events",
            "events earlier imports logged about themselves",
        ),
    ]
    .into_iter()
    .filter_map(|(key, what)| {
        let n = summary[key].as_i64().unwrap_or(0);
        (n > 0).then(|| format!("{n} {what}"))
    })
    .collect();
    if !left_out.is_empty() {
        text.push_str(&format!("Left out: {}\n", left_out.join(", ")));
    }
    Ok((summary, text))
}

/// Replace `path`'s contents with `text` through
/// [`tasqx_core::atomic_file::write_atomic`], keeping an existing file's
/// permissions. `export --out` and `setup`'s skill files go through here.
pub(crate) fn write_atomically(
    path: &std::path::Path,
    text: &str,
) -> Result<(), tasqx_core::ApiError> {
    tasqx_core::atomic_file::write_atomic(path, text.as_bytes(), None).map_err(|e| {
        tasqx_core::ApiError::bad_request(format!("cannot write {}: {e}", path.display()))
    })
}

pub(crate) fn run_import(
    be: &mut Backend,
    ctx: &Ctx,
    file: String,
    dry_run: bool,
    merge: bool,
) -> CmdOutcome {
    let raw = if file == "-" {
        let mut s = String::new();
        std::io::stdin()
            .read_to_string(&mut s)
            .map_err(|e| tasqx_core::ApiError::bad_request(format!("cannot read stdin: {e}")))?;
        s
    } else {
        std::fs::read_to_string(&file)
            .map_err(|e| tasqx_core::ApiError::bad_request(format!("cannot read {file}: {e}")))?
    };
    let parsed: Value = serde_json::from_str(&raw)
        .map_err(|e| tasqx_core::ApiError::bad_request(format!("invalid JSON: {e}")))?;
    let shape = |found: &str| {
        let src = if file == "-" {
            "stdin".to_string()
        } else {
            file.clone()
        };
        tasqx_core::ApiError::bad_request(format!(
            "cannot import {src}: {found} — expected the `export` shape, \
             a bare array of tasks or an object with a `tasks` array"
        ))
    };
    let mut params = match parsed {
        Value::Array(_) => json!({ "tasks": parsed }),
        Value::Object(ref o) => {
            if !o.contains_key("tasks") {
                return Err(shape("the JSON object has no `tasks` key"));
            }
            parsed.clone()
        }
        Value::String(_) => return Err(shape("the top level is a JSON string")),
        Value::Number(_) => return Err(shape("the top level is a JSON number")),
        Value::Bool(_) => return Err(shape("the top level is a JSON boolean")),
        Value::Null => return Err(shape("the top level is JSON null")),
    };
    if dry_run {
        params["dry_run"] = json!(true);
    }
    if merge {
        params["merge"] = json!(true);
    }
    let result = be.call("store.import", &params)?;
    let text = render::imported(ctx, &result);
    Ok((result, text))
}

/// `tasqx next [filter…]` — the "what now" button, optionally scoped.
///
/// Unlike `list`/`pick`, the caller's filter does not REPLACE `@working`; it is
/// ANDed onto it. `next`'s whole value is skipping blocked and backlog work, and
/// a caller who narrows to one project still wants that: `tasqx next
/// project:fin-9695` must not resurrect a blocked task in that project the way
/// `tasqx list project:fin-9695` (which shows every status once a filter is
/// given) would if used as a substitute. Parenthesised so a caller's own `or`
/// binds correctly (`@working and (a or b)`, not `@working and a or b`).
pub(crate) fn run_next(
    be: &mut Backend,
    ctx: &Ctx,
    filter: &[String],
    card: bool,
    ascii: bool,
    holder: Option<String>,
) -> CmdOutcome {
    let mut params = json!({});
    if !filter.is_empty() {
        params["filter"] = json!(tasqx_core::filter::from_argv(filter));
    }
    if let Some(h) = holder {
        params["actor"] = json!(h);
    }
    let next = be.call("task.next", &params)?;
    let tasks: Vec<Value> = next["task"]
        .as_object()
        .map_or_else(Vec::new, |_| vec![next["task"].clone()]);
    let total = next["total"].as_u64().unwrap_or(0);
    let result = json!({
        "count": tasks.len(),
        "total": total,
        "next_offset": if total > 1 { json!(1) } else { Value::Null },
        "store_empty": next["store_empty"],
        "tasks": tasks,
    });
    if card {
        let picked = result
            .get("tasks")
            .and_then(Value::as_array)
            .and_then(|tasks| tasks.first());
        if let Some(full) = picked.and_then(|t| read_back(be, t)) {
            let text = tasqx_core::markdown::task_card(&full, &card_opts(ctx, ascii));
            return Ok((full, text));
        }
    }
    let text = render::next_task(ctx, &result, crate::clock::now());
    Ok((result, text))
}

pub(crate) fn run_why(
    be: &mut Backend,
    ctx: &Ctx,
    r#ref: String,
    card: bool,
    ascii: bool,
) -> CmdOutcome {
    let result = be.call("task.get", &json!({ "ref": r#ref, "explain": true }))?;
    let text = if card {
        format!(
            "{}\n{}",
            tasqx_core::markdown::task_card(&result, &card_opts(ctx, ascii)),
            render::why_terms(ctx, &result, crate::clock::now())
        )
    } else {
        render::why(ctx, &result, crate::clock::now())
    };
    Ok((result, text))
}

/// `tasqx chart <kind>`: read the event log and render a native terminal chart.
/// `tasqx chart throughput|heatmap|burndown`.
///
/// Each arm computes its SERIES once and hands the same values to both the
/// renderer and the JSON. The series is the answer; the sparkline is one way of
/// looking at it, and a script that wants the numbers should not have to parse
/// block glyphs back into integers to get them.
pub(crate) fn run_chart(engine: &Engine, ctx: &Ctx, kind: Option<ChartKind>) -> CmdOutcome {
    let anchor = chart::today();
    let kind = kind.unwrap_or(ChartKind::Throughput {
        filter: Vec::new(),
        weeks: None,
    });
    Ok(match kind {
        ChartKind::Throughput { filter, weeks } => {
            let weeks = chart::default_weeks(false, weeks);
            let events = events_since(engine, anchor, weeks.max(5) * 7 + 7)?;
            let (members, _) = burndown_members(engine, &filter)?;
            let series = chart::throughput(&events, &members, weeks, anchor);
            let velocity = chart::velocity_4wk(&events, &members, anchor);
            let data = series
                .iter()
                .map(|b| {
                    json!({ "iso_year": b.iso_year, "iso_week": b.iso_week, "label": b.label(),
                            "added": b.added, "done": b.done, "net": b.net() })
                })
                .collect::<Vec<_>>();
            (
                json!({ "chart": "throughput", "weeks": weeks, "series": data,
                        "velocity_4wk": velocity }),
                chart::render_throughput(ctx, &series, velocity, members.is_empty()),
            )
        }
        ChartKind::Heatmap {
            filter,
            year,
            weeks,
        } => {
            let weeks = chart::default_weeks(year, weeks);
            let events = events_since(engine, anchor, weeks * 7 + 7)?;
            let (members, _) = burndown_members(engine, &filter)?;
            let days = chart::heatmap(&events, &members, weeks, anchor);
            let data = days
                .iter()
                .map(|d| json!({ "date": d.date.to_string(), "count": d.count }))
                .collect::<Vec<_>>();
            (
                json!({ "chart": "heatmap", "weeks": weeks, "series": data,
                        "current_streak": chart::current_streak(&days, anchor),
                        "best_streak": chart::best_streak(&days) }),
                chart::render_heatmap(ctx, &days, anchor, members.is_empty()),
            )
        }
        ChartKind::Burndown {
            mut filter,
            project,
            days,
        } => {
            let days_n = days.unwrap_or(30);
            if let Some(p) = project {
                filter.push(format!("project:{}", tasqx_core::filter::quote(&p)));
            }
            let (members, label) = burndown_members(engine, &filter)?;
            let events = events_since(engine, anchor, days_n + 1)?;
            let series = chart::burndown(&events, &members, days_n, anchor);
            let data = series
                .iter()
                .map(|p| json!({ "date": p.date.to_string(), "remaining": p.remaining }))
                .collect::<Vec<_>>();
            (
                json!({ "chart": "burndown", "days": days_n, "scope": label, "series": data }),
                chart::render_burndown(ctx, &series, &label, !members.is_empty()),
            )
        }
    })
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
            "the HTML report is grouped by project, which is what scopes the page \
             (D212); drop {:?}, or use the terminal `tasqx report` for that axis",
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

#[cfg(test)]
mod import_source_tests {
    use tasqx_core::memory_doc::import_source;

    /// A private directory per test, same formula `config.rs`'s own test
    /// module uses: named per test so cargo's parallel threads cannot share
    /// one tree and race on its contents.
    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("tasqx-verbs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn import_source_is_relative_to_a_git_toplevel_directory() {
        let repo = temp_dir("git-dir");
        let docs = repo.join("docs");
        std::fs::create_dir_all(&docs).unwrap();
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        let file = docs.join("a.md");
        std::fs::write(&file, "# A").unwrap();

        // #972/D203: the toplevel's own directory name leads the key, so
        // the same relative path in two repos is two docs, not one.
        let name = repo.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(import_source(&file), format!("{name}/docs/a.md"));

        let _ = std::fs::remove_dir_all(&repo);
    }

    /// #972/D203: two repos holding the same relative path compute two
    /// different keys — the cross-repo clobber this key format exists for.
    #[test]
    fn import_source_tells_two_repos_with_the_same_relative_path_apart() {
        let base = temp_dir("two-repos");
        for name in ["alpha", "beta"] {
            std::fs::create_dir_all(base.join(name).join(".git")).unwrap();
            std::fs::write(base.join(name).join("README.md"), "# R").unwrap();
        }

        assert_eq!(
            import_source(&base.join("alpha").join("README.md")),
            "alpha/README.md"
        );
        assert_eq!(
            import_source(&base.join("beta").join("README.md")),
            "beta/README.md"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    /// A worktree's `.git` is a FILE (`gitdir: <path>`), not a directory —
    /// the toplevel search has to accept either. #972/D203: a worktree is
    /// keyed under its MAIN checkout's directory name, read off the
    /// `commondir` its gitdir names, so importing from a worktree replaces
    /// the doc the main checkout imported instead of making a second one.
    #[test]
    fn import_source_keys_a_worktree_under_its_main_checkouts_name() {
        let base = temp_dir("git-file");
        let main = base.join("mainrepo");
        let gitdir = main.join(".git").join("worktrees").join("wt");
        std::fs::create_dir_all(&gitdir).unwrap();
        std::fs::write(gitdir.join("commondir"), "../..\n").unwrap();
        let repo = base.join("wt-checkout");
        let docs = repo.join("sub").join("docs");
        std::fs::create_dir_all(&docs).unwrap();
        std::fs::write(repo.join(".git"), format!("gitdir: {}\n", gitdir.display())).unwrap();
        let file = docs.join("b.md");
        std::fs::write(&file, "# B").unwrap();

        assert_eq!(import_source(&file), "mainrepo/sub/docs/b.md");

        let _ = std::fs::remove_dir_all(&base);
    }

    /// A `.git` file whose gitdir cannot be read (a submodule's, or a main
    /// checkout that moved) falls back to the worktree's own directory name.
    #[test]
    fn import_source_keys_an_unreadable_worktree_under_its_own_name() {
        let repo = temp_dir("git-file-dangling");
        let docs = repo.join("docs");
        std::fs::create_dir_all(&docs).unwrap();
        std::fs::write(repo.join(".git"), "gitdir: /elsewhere/.git/worktrees/x").unwrap();
        let file = docs.join("b.md");
        std::fs::write(&file, "# B").unwrap();

        let name = repo.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(import_source(&file), format!("{name}/docs/b.md"));

        let _ = std::fs::remove_dir_all(&repo);
    }

    // The no-`.git`/relative-to-cwd case is not a unit test here: `import_source`'s
    // fallback reads the process-global current directory, and mutating it
    // inside this test binary could break any other test reading a relative
    // path while it holds. `memory_import_source_outside_a_git_tree_is_relative_to_cwd`
    // in `tests/regressions.rs` proves the same case through a subprocess,
    // which owns its cwd exclusively.

    /// The THIRD branch — neither a git work tree nor under the cwd — is
    /// exercised without touching the process cwd: `temp_dir` already lives
    /// outside this crate's checkout. #797's review shrink routed this
    /// fallback through the same `slash_joined` the other two branches use;
    /// this is the meaningful half of that on a platform where `\` and `/`
    /// actually differ (Windows CI), asserting the exact string rather than
    /// only `!contains('\\')`, which unix would pass trivially either way.
    #[test]
    fn import_source_fallback_is_slash_normalised() {
        let outside = temp_dir("fallback");
        std::fs::create_dir_all(&outside).unwrap();
        let file = outside.join("c.md");
        std::fs::write(&file, "# C").unwrap();

        let canon = std::fs::canonicalize(&file).unwrap();
        let expected = canon.to_string_lossy().replace('\\', "/");
        assert_eq!(import_source(&file), expected);
        assert!(!import_source(&file).contains('\\'));

        let _ = std::fs::remove_dir_all(&outside);
    }

    /// #798 (Qodo, PR #116): `slash_joined` used to replace every `\` with
    /// `/` on every platform, but a unix filename may legally CONTAIN a
    /// literal backslash — so `docs/a\b.md` and the real subdirectory file
    /// `docs/a/b.md` computed the same `source`, and the second import
    /// silently replaced the first's text under D174. Unix-only: `\` is a
    /// path separator on Windows, so the two names are not even distinct
    /// paths there.
    #[test]
    #[cfg(unix)]
    fn import_source_keeps_a_literal_backslash_in_a_unix_filename() {
        let repo = temp_dir("literal-backslash");
        let docs = repo.join("docs");
        std::fs::create_dir_all(docs.join("a")).unwrap();
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        let flat = docs.join("a\\b.md");
        std::fs::write(&flat, "# flat").unwrap();
        let nested = docs.join("a").join("b.md");
        std::fs::write(&nested, "# nested").unwrap();

        assert_ne!(
            import_source(&flat),
            import_source(&nested),
            "a literal backslash in a unix filename must not collide with a real subdirectory"
        );

        let _ = std::fs::remove_dir_all(&repo);
    }
}

#[cfg(test)]
mod superseded_report_tests {
    use super::{find_superseded_sources, superseded_matches, superseded_report, SupersededSource};
    use crate::theme::{default_theme, Caps, Ctx};

    fn ctx() -> Ctx {
        Ctx::new(default_theme(), Caps::PLAIN)
    }

    /// The shape `run_memory_import` builds from a successful scan: a
    /// `note:` line per candidate, and the `superseded` JSON key set.
    #[test]
    fn ok_with_candidates_notes_and_reports_them() {
        let found = Ok(vec![SupersededSource {
            id: "3f2".to_string(),
            source: "./docs/a.md".to_string(),
            matches: vec!["repo/docs/a.md".to_string()],
            same_file: true,
        }]);

        let (text, json) = superseded_report(&ctx(), found);

        assert!(text.contains("./docs/a.md"));
        assert!(text.contains("repo/docs/a.md"));
        assert!(text.contains("same file"));
        assert!(text.contains("tasqx memory rm 3f2"));
        let json = json.unwrap();
        assert_eq!(json[0]["id"], "3f2");
        assert_eq!(json[0]["same_file"], true);
    }

    /// #972: a legacy doc with no recorded file is only a HINT — the wording
    /// must not claim it is the same file, because a bare `README.md` may be
    /// any repo's.
    #[test]
    fn an_unknown_origin_candidate_is_worded_as_a_hint() {
        let found = Ok(vec![SupersededSource {
            id: "3f2".to_string(),
            source: "README.md".to_string(),
            matches: vec!["clouter/README.md".to_string()],
            same_file: false,
        }]);

        let (text, json) = superseded_report(&ctx(), found);

        assert!(!text.contains("same file"), "{text}");
        assert!(text.contains("no recorded file"), "{text}");
        assert!(text.contains("tasqx memory rm 3f2"));
        assert_eq!(json.unwrap()[0]["same_file"], false);
    }

    /// #972: which batch entries a stored doc is reported against, and how.
    #[test]
    fn superseded_matches_only_claims_the_same_file_when_the_origins_agree() {
        let batch = vec![(
            "clouter/README.md".to_string(),
            Some("/src/clouter/README.md".to_string()),
        )];

        // Another repo's doc under a legacy bare key: its file is known and
        // is not this one, so it is not reported at all.
        assert_eq!(
            superseded_matches("README.md", Some("/src/other/README.md"), &batch),
            None
        );
        // The same file under the legacy key: reported, as the same file.
        assert_eq!(
            superseded_matches("README.md", Some("/src/clouter/README.md"), &batch),
            Some((vec!["clouter/README.md".to_string()], true))
        );
        // No recorded file: reported as a hint only.
        assert_eq!(
            superseded_matches("README.md", None, &batch),
            Some((vec!["clouter/README.md".to_string()], false))
        );
        // A `./`-led spelling still counts as a suffix of the new key.
        assert_eq!(
            superseded_matches("./README.md", None, &batch),
            Some((vec!["clouter/README.md".to_string()], false))
        );
        // Not a suffix at all: nothing.
        assert_eq!(superseded_matches("docs/README.md", None, &batch), None);
    }

    /// #804: on unix `\` is legal inside one file name, so `docs/a\b.md` is
    /// its own key and not a spelling of `docs/a/b.md`, either way round.
    #[cfg(unix)]
    #[test]
    fn a_unix_backslash_file_name_is_not_a_spelling_of_the_slashed_path() {
        let slashed = vec![("repo/docs/a/b.md".to_string(), None)];
        assert_eq!(superseded_matches(r"docs/a\b.md", None, &slashed), None);
        let backslashed = vec![(r"repo/docs/a\b.md".to_string(), None)];
        assert_eq!(superseded_matches("docs/a/b.md", None, &backslashed), None);
        // The same literal name still matches itself as a suffix.
        assert_eq!(
            superseded_matches(r"docs/a\b.md", None, &backslashed),
            Some((vec![r"repo/docs/a\b.md".to_string()], false))
        );
    }

    /// One candidate whose `memory.get` fails (a doc removed between the
    /// list and the get) is skipped; the other candidate's confirmed match
    /// still comes back, rather than the whole scan ending in `Err`.
    #[test]
    fn a_failing_get_skips_that_candidate_and_keeps_the_rest() {
        let batch = vec![(
            "clouter/README.md".to_string(),
            Some("/src/clouter/README.md".to_string()),
        )];
        let mut call = |method: &str, params: &serde_json::Value| match method {
            "memory.list" => Ok(serde_json::json!({ "docs": [
                { "id": "gone", "source": "README.md" },
                { "id": "kept", "source": "./README.md" },
            ]})),
            "memory.get" if params["id"] == "kept" => {
                Ok(serde_json::json!({ "origin_path": "/src/clouter/README.md" }))
            }
            "memory.get" => Err(tasqx_core::ApiError::internal("no such doc")),
            other => panic!("unexpected call {other}"),
        };

        let found = find_superseded_sources(&mut call, &batch).expect("the scan survives");

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "kept");
        assert!(found[0].same_file);
    }

    /// No candidates: no note, no key — `run_memory_import` must not print an
    /// empty line or set `superseded` to `[]`.
    #[test]
    fn ok_with_no_candidates_is_silent() {
        let (text, json) = superseded_report(&ctx(), Ok(Vec::new()));

        assert!(text.is_empty());
        assert!(json.is_none());
    }

    /// A failing scan (an unreachable backend after `memory.import` already
    /// committed) must not fail the command: one `note:` line, no
    /// `superseded` key, and the import's own result stands.
    #[test]
    fn err_becomes_one_note_and_no_superseded_key() {
        let found = Err(tasqx_core::ApiError::internal("store closed"));

        let (text, json) = superseded_report(&ctx(), found);

        assert!(text.contains("could not run"));
        assert!(text.contains("store closed"));
        assert!(json.is_none());
    }
}

#[cfg(test)]
mod call_with_workdir_tests {
    use super::call_with_workdir;
    use serde_json::{json, Value};
    use tasqx_core::ApiError;

    /// D235: an older daemon refuses `workdir` as an unknown key; the call
    /// is retried once without it. Any other refusal is passed through.
    #[test]
    fn an_old_daemons_workdir_refusal_is_retried_once_without_it() {
        let mut seen: Vec<Value> = Vec::new();
        let mut old_daemon = |m: &str, p: &Value| -> Result<Value, ApiError> {
            seen.push(p.clone());
            if p.get("workdir").is_some() {
                return Err(ApiError::bad_request(format!(
                    "unknown params key `workdir` for {m} (accepted: id) — check the spelling"
                )));
            }
            Ok(json!({ "id": p["id"] }))
        };
        let got = call_with_workdir(&mut old_daemon, "memory.get", json!({ "id": "x" }));
        assert_eq!(got.unwrap(), json!({ "id": "x" }));
        assert_eq!(seen.len(), 2);
        assert!(seen[0].get("workdir").is_some() && seen[1].get("workdir").is_none());

        let mut calls = 0;
        let mut refuses = |_: &str, _: &Value| -> Result<Value, ApiError> {
            calls += 1;
            Err(ApiError::bad_request("memory id is not a UUID: x"))
        };
        assert!(call_with_workdir(&mut refuses, "memory.get", json!({ "id": "x" })).is_err());
        assert_eq!(calls, 1, "only the workdir refusal is retried");
    }
}
