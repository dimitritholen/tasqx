//! `tasqx memory import`: send the files under a path to the store.

use serde_json::{json, Value};

use crate::backend::Backend;
use crate::theme::Ctx;
use crate::verbs::memory_files::memory_docs_from_path;
use crate::verbs::memory_superseded::{find_superseded_sources, superseded_report};
use crate::{render, CmdOutcome};

/// One doc per file. A directory imports its direct `*.md` children; finding
/// none is an error, not `Imported 0` at exit 0 — the same never-say-nothing
/// rule `import` learned for truncated task files.
pub(crate) fn run_memory_import(
    be: &mut Backend,
    ctx: &Ctx,
    path: &str,
    project: Option<&str>,
) -> CmdOutcome {
    // Two-phase (review finding): ALL file I/O and title derivation happen
    // before a single write, then one `memory.import` lands the batch in one
    // transaction with replace-by-source semantics — a failure imports
    // nothing, and a re-run replaces instead of duplicating.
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
    // #178: a re-run that replaces a doc sharing its `source` used to print
    // this identical line whether it created 3 docs or silently overwrote 3
    // — the only announcement was `undo`'s refusal, reached only by someone
    // who thought to try. `replaced` is counted by the engine either way, so
    // rendering it here is the one thing on the write side that was missing.
    let replaced = result["replaced"].as_u64().unwrap_or(0);
    // #86/D221: a doc whose title and body were already stored is left alone
    // and counted apart, so a re-run over unedited files says so.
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
    // #972: the count never said WHICH doc's text was just lost — the
    // engine's `replaced_docs` does, one line each, with the title it had.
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
    // #797: a symlink alias `memory_docs_from_path` collapsed onto the file it
    // points at (D179) — named so a caller understands why the directory held
    // more `.md` names than docs landed. #798: `--json` gets the same fact
    // structured, under `aliases_skipped`, always present (empty when
    // nothing was collapsed) — the rule every other additive result field
    // here already follows — so automation sees the skip too, not just the
    // text a script never reads.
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

    // #784: `import_source` moved what this batch stores in `source` to the
    // git-toplevel-relative spelling (D174 extends D179). A doc already
    // holding an older spelling of the SAME file (`./docs/a.md`,
    // `/abs/.../docs/a.md`) is now a separate, stale-looking doc rather than
    // the one this batch just replaced — named here so a caller can retire it
    // by hand. D174's own migration already refuses to delete a doc on a
    // caller's behalf, so this does the same: it lists, nothing more.
    //
    // #797: the scan is best-effort. It runs AFTER `memory.import` already
    // committed, so a failing `memory.list` must not turn a successful import
    // into a failed command — `superseded_report` turns the `Err` into one
    // `note:` line instead of a `?`.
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
    // A directory that is not UTF-8 cannot be named in JSON without loss;
    // it sends none, and `stale_refs` stays null.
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

#[cfg(test)]
mod tests;
