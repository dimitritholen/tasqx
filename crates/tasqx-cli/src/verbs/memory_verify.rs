//! `tasqx memory verify` and `memory refresh`: whether the stored documents still
//! say what their files say.

use serde_json::{json, Value};

use crate::backend::Backend;
use crate::theme::Ctx;
use crate::{render, CmdOutcome};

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
        // A fresh file cache per doc: the sweep never holds every cited
        // file of the store at once.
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

/// A line per file `memory.refresh` read and did not take the text of (D357).
fn not_taken(ctx: &Ctx, failed: &[Value]) -> String {
    let field = |doc: &Value, k: &str| render::san(doc[k].as_str().unwrap_or("?"));
    failed
        .iter()
        .map(|doc| {
            let (file, why) = (field(doc, "origin_path"), field(doc, "reason"));
            render::note_line(
                ctx,
                &format!("{file} was not taken: {why} — the doc is kept"),
            )
        })
        .collect()
}

/// The last line of a refresh: how many docs went which way. Files that were
/// not taken are counted only when there are any (D357).
fn counts_line(result: &Value) -> String {
    let n = |key: &str| result[key].as_u64().unwrap_or(0);
    let rows = |key: &str| result[key].as_array().map_or(0, Vec::len);
    let failed = match rows("failed") {
        0 => String::new(),
        n => format!(", {n} not taken"),
    };
    format!(
        "{} checked, {} refreshed, {} unchanged, {} missing{failed}\n",
        n("checked"),
        rows("refreshed"),
        n("unchanged"),
        rows("missing"),
    )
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
    // The doc's `source` is what a person recognises; its id is the fallback
    // for a doc imported over the JSON API with an origin file and no source.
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
    // D257: a legacy bare source re-keyed to the D203 key, or held by another doc.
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
    text.push_str(&not_taken(ctx, &rows("failed")));
    text.push_str(&counts_line(&result));
    Ok((result, text))
}
