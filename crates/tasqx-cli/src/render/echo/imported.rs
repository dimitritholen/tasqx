//! What an import wrote, merged and folded.

use serde_json::Value;
use tasqx_core::markdown::dur_compact;

use crate::render::echo::card::outcome;
use crate::render::echo::fact::{attach, Fact};
use crate::render::echo::project::{note_line, record};
use crate::render::{plural_tasks, s, san};
use crate::theme::Ctx;

/// `tasqx import`: what came in, counted in words. `no memory docs` prints
/// even when zero, because a restore that silently brought back no memory
/// read exactly like a document that never had any (#179). The notes about a
/// section the document did not carry follow, as D37 requires.
pub fn imported(ctx: &Ctx, result: &Value) -> String {
    let n = result.get("imported").and_then(Value::as_i64).unwrap_or(0);
    let p = result
        .get("projects_imported")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let d = result
        .get("docs_imported")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let tasks = if n == 0 {
        "no tasks".to_string()
    } else {
        plural_tasks(n)
    };
    // D184: `dry_run` echoes the param — true only when the whole import ran
    // and was then rolled back, so the word leading the line names that
    // before anything else is read.
    let dry_run = result
        .get("dry_run")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let word = if dry_run {
        "dry run: imported"
    } else {
        "imported"
    };
    let mut fixed = vec![outcome(ctx, word), Fact::new(tasks.clone(), tasks)];
    let mut count = |text: String| {
        let mut f = Fact::new(text.clone(), text);
        f.sep = attach(ctx);
        fixed.push(f);
    };
    match p {
        0 => {}
        1 => count("1 project".into()),
        p => count(format!("{p} projects")),
    }
    count(match d {
        0 => "no memory docs".into(),
        1 => "1 memory doc".into(),
        d => format!("{d} memory docs"),
    });
    let mut out = record(ctx, None, fixed, Vec::new());
    if !result
        .get("docs_declared")
        .and_then(Value::as_bool)
        .unwrap_or(true)
    {
        out.push_str(&note_line(
            ctx,
            "the document carried no `docs` section, so no memory docs were restored",
        ));
    }
    // D177: one line per task whose number this store was already using. A
    // renumbering is a write the caller did not ask for, so it is named, with
    // both numbers and the id the task kept — the id is what every branch name,
    // annotation and dependency still points at.
    for moved in result
        .get("renumbered")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        out.push_str(&note_line(
            ctx,
            &format!(
                "renumbered: #{} is taken here, so task {} is now #{}",
                moved.get("from").and_then(Value::as_i64).unwrap_or(0),
                s(moved, "id"),
                moved.get("to").and_then(Value::as_i64).unwrap_or(0),
            ),
        ));
    }
    // D183: one line per memory doc that landed on a row this store already
    // held under the same `source`. Named for the renumbering's reason — the
    // payload's id is gone afterwards, and which copy's text survived is the
    // thing the caller cannot see from the doc count.
    for merged in result
        .get("docs_merged")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        // #801(b): `dropped_id` is null for a payload doc that named no id of
        // its own (a minted one would disagree between a dry run and the
        // real run it previews) — said in words rather than as a blank
        // where an id belongs.
        let dropped = match merged.get("dropped_id").and_then(Value::as_str) {
            Some(id) => format!("payload id {id} dropped"),
            None => "the payload doc named no id of its own".to_string(),
        };
        out.push_str(&note_line(
            ctx,
            &format!(
                "merged: {} already here as {}; took the {} copy ({dropped})",
                s(merged, "source"),
                s(merged, "kept_id"),
                s(merged, "took"),
            ),
        ));
    }
    // D185: one line per task this store already held and `--merge` unioned.
    // Named for the doc merge's reason — the counts above cannot say which
    // side's title, status and dates the task now carries. D189: a merge
    // decides each field on its own, so the line names the fields that
    // differed and the side each came from, and how far tracked time moved.
    for task in result
        .get("merged")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        out.push_str(&note_line(ctx, &merged_task_line(task)));
    }
    // D190: one line per project this store already held whose own
    // description won over the payload's — a payload description this store
    // never gets to write silently is a write the caller did not ask for,
    // named for the same reason `renumbered` and `merged` are. `s()` already
    // runs both fields through `san` (a stray `\n`/`\t` becomes a space, a
    // control byte is dropped), so a multi-line or control-byte-carrying
    // description cannot tear this note across stray lines.
    for conflict in result
        .get("project_description_conflicts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        out.push_str(&note_line(
            ctx,
            &format!(
                "project \"{}\" kept its description here; the import's was \"{}\"",
                s(conflict, "name"),
                s(conflict, "dropped"),
            ),
        ));
    }
    // D191: one line per recurrence occurrence folded into an older copy of
    // itself. The dropped number is gone afterwards, so it is named here, and
    // so are the two things the fold decided that no count shows: a copy the
    // other store had already moved on, and an edge dropped to avoid a cycle.
    for fold in result
        .get("deduplicated")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let num = |key: &str| fold.get(key).and_then(Value::as_i64).unwrap_or(0);
        let (dropped, kept) = (num("dropped"), num("kept"));
        let from = match fold.get("spawned_from").and_then(Value::as_i64) {
            Some(n) => format!("#{n}"),
            None => "the same task".to_string(),
        };
        let mut text = format!(
            "occurrence #{dropped} duplicated #{kept} (both spawned from {from}); kept #{kept}"
        );
        let was = s(fold, "dropped_status");
        if matches!(was.as_str(), "active" | "done" | "cancelled") {
            text.push_str(&format!(
                "; #{dropped} was {was}, #{kept} is now {}",
                s(fold, "status")
            ));
        }
        let edges: Vec<String> = fold
            .get("dropped_dependencies")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_i64)
                    .map(|n| format!("#{n}"))
                    .collect()
            })
            .unwrap_or_default();
        if !edges.is_empty() {
            text.push_str(&format!(
                "; dropped its dependency on {} (it would close a cycle)",
                edges.join(", ")
            ));
        }
        out.push_str(&note_line(ctx, &text));
    }
    let minted: Vec<String> = result
        .get("projects_created")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(san).collect())
        .unwrap_or_default();
    if !minted.is_empty() {
        out.push_str(&note_line(
            ctx,
            &format!(
                "the document carried no `projects` section, so {} created from the tasks: {}",
                if minted.len() == 1 {
                    "1 project was"
                } else {
                    "projects were"
                },
                minted.join(", ")
            ),
        ));
    }
    if dry_run {
        out.push_str(&note_line(ctx, "nothing was written"));
    }
    out
}

/// One `store.import` `merged` entry in words (D189): `merged: task <id> took
/// status from the store and title from the payload; tracked +20m from the
/// payload`. Only the fields that differed are named; with none differing and
/// no tracked time moved, the line names the copy D185's `took` answered.
fn merged_task_line(task: &Value) -> String {
    let fields = |key: &str| -> Vec<String> {
        task.get(key)
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(san).collect())
            .unwrap_or_default()
    };
    let mut clauses = Vec::new();
    for (key, side) in [("from_store", "store"), ("from_payload", "payload")] {
        let named = fields(key);
        if !named.is_empty() {
            clauses.push(format!("{} from the {side}", named.join(", ")));
        }
    }
    let delta = task
        .get("tracked_delta_seconds")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let mut line = format!("merged: task {}", s(task, "id"));
    if clauses.is_empty() && delta == 0 {
        line.push_str(&format!(" took the {} copy", s(task, "took")));
        return line;
    }
    if !clauses.is_empty() {
        line.push_str(&format!(" took {}", clauses.join(" and ")));
    }
    if delta != 0 {
        let sign = if delta < 0 { '-' } else { '+' };
        let sep = if clauses.is_empty() { ":" } else { ";" };
        line.push_str(&format!(
            "{sep} tracked {sign}{} from the payload",
            dur_compact(delta.abs())
        ));
    }
    line
}

#[cfg(test)]
mod tests;
