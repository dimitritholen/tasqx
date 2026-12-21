//! `tasqx add`, and what its refusal says about a project name the shell cut.

use serde_json::{json, Value};
use tasqx_core::{datetime, ApiError, ErrorCode};

use crate::backend::Backend;
use crate::theme::Ctx;
use crate::verbs::echo::read_back;
use crate::{now_ts, render, sugar, CmdOutcome};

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
    // argv goes in unjoined: the shell's argument boundaries are information the
    // parser needs (see `sugar::parse_add`), and joining destroys them.
    let parsed = sugar::parse_add(&title, flags, sugar::ParseContext::Add)?;
    // Taken before the fields are moved into `params`; see `name_the_cut`.
    let cut = cut_project_name(&parsed);

    // Resolve every natural-language date through the ONE core parser, using the
    // real `now` (deterministic in tests, which call the parser directly).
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
    // Passed through raw: unlike due/scheduled/wait, a reminder may be a
    // due-anchored offset that must STAY symbolic (so it re-anchors when due
    // moves), so the core — not the CLI — decides offset vs. absolute (§9).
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
    // The echo is `add`'s card (D122, D126) on both paths, and the card
    // wants fields `task.add`'s frozen five-field result does not carry —
    // tags, due, priority, estimate — so the task is read back, the same
    // composite shape `modify` uses for its follow-up `tag.add`. A failed
    // read-back falls back to the result plus the title that was typed: the
    // add succeeded, and the echo failing must not turn that into a red exit.
    let mut fallback = result.clone();
    fallback["title"] = Value::String(parsed.title.clone());
    let task = read_back(be, &result).unwrap_or(fallback);
    let text = render::added(ctx, &task, crate::clock::now());
    render::similar_notes(&result)
        .into_iter()
        .for_each(crate::note_after_output);
    Ok((result, text))
}
