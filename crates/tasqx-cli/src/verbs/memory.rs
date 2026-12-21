//! `tasqx memory`: one arm per subcommand.

use serde_json::{json, Value};

use crate::backend::Backend;
use crate::command::MemoryAction;
use crate::theme::Ctx;
use crate::verbs::memory_import::{call_with_workdir, run_memory_import};
use crate::verbs::memory_verify::{run_memory_refresh, run_memory_verify};
use crate::{render, CmdOutcome};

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
            // D156: the soft-cap hint is the engine's only word that a scope
            // is overfull, and it is present only past the cap — a JSON
            // caller reads the key, a person reads this line (PR #46 review).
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
            // D135: `body` in the JSON result is exactly what was stored —
            // `--json` on this same command must show the fence, if any, so
            // a caller can round-trip it. The TEXT rendering, like the D121
            // memory browser's own, reads a leading frontmatter block as
            // `key  value` prose instead: one reader should not have to
            // parse `---`/`key:` lines the browser already stopped printing.
            let body = tasqx_core::frontmatter::flatten(result["body"].as_str().unwrap_or(""));
            // D235: the cited code gone from this checkout, under the head.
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
            // clap's `required_unless_present = "refresh"` refuses this before
            // the verb runs; the arm is here because a silent `Imported 0` is
            // the one answer an import must never give.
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
            let text = render::memory_list(ctx, &result, &params, crate::clock::now());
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
