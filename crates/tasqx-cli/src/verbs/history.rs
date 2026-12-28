//! `tasqx undo`, `tasqx redo` and `tasqx history`.

use serde_json::{json, Value};

use crate::backend::Backend;
use crate::theme::Ctx;
use crate::verbs::echo::{read_back_or_self, titles_of};
use crate::{render, CmdOutcome};

/// `tasqx undo` — the safety net (DESIGN §5 example 12).
///
/// A line for each change of the step, the one written last first, because
/// "undone" with nothing after it is exactly the answer a user cannot check
/// against what they actually did.
pub(crate) fn run_undo(be: &mut Backend, ctx: &Ctx, step: Option<i64>) -> CmdOutcome {
    let params = step.map_or_else(|| json!({}), |step| json!({ "step": step }));
    let result = be.call("event.revert", &params)?;
    let mut text = String::new();
    // A daemon from before the steps answers with its one change and no list.
    let changes = result["changes"].as_array();
    let each = changes.map_or(std::slice::from_ref(&result), Vec::as_slice);
    for change in &each[..shown(each)] {
        let blocker: Vec<i64> = change["restored"]["depends_on"]
            .as_i64()
            .into_iter()
            .collect();
        let task = read_back_or_self(be, change);
        let titles = titles_of(be, &blocker);
        text += &render::undone(ctx, change, &task, &titles, crate::clock::now());
    }
    text += &and_more(each);
    if changes.is_some() {
        // `event.steps` tries the redo, and somebody can have written since the undo.
        // An older daemon answers without `redo`.
        let steps = be.call("event.steps", &json!({ "limit": 1 }));
        let redoable =
            steps.is_ok_and(|steps| result["step"].is_i64() && steps["redo"] == result["step"]);
        text += &render::undone_step(ctx, &result, redoable);
    }
    Ok((result, text))
}

/// `tasqx redo` (D394): a line for each change, as `undo` gives it.
pub(crate) fn run_redo(be: &mut Backend, ctx: &Ctx) -> CmdOutcome {
    let result = be.call("event.redo", &json!({}))?;
    let events = result["events"].as_array().map_or(&[][..], Vec::as_slice);
    let first = &events[..shown(events)];
    let ids = named_tasks(be, first.iter());
    let tasks = result["tasks"].as_array().map_or(&[][..], Vec::as_slice);
    let mut text = String::new();
    for event in first {
        let id = &event["entity_id"];
        // By its number: an id can read as the number of another task. The redo is
        // done, so a task that cannot be read costs only its line.
        let number = tasks.iter().find(|task| task["id"] == *id);
        let read = number.map(|task| be.call("task.get", &json!({ "ref": task["short_id"] })));
        let Some(task) = read.and_then(Result::ok).filter(|task| task["id"] == *id) else {
            continue;
        };
        text += &render::redone(ctx, event, &task, &ids, crate::clock::now());
    }
    text += &and_more(events);
    text += &render::redone_step(&result);
    Ok((result, text))
}

/// A bulk change can touch hundreds of tasks, and each line reads its task.
const MOST_SHOWN: usize = 20;

fn shown(changes: &[Value]) -> usize {
    changes.len().min(MOST_SHOWN)
}

fn and_more(changes: &[Value]) -> String {
    match changes.len() - shown(changes) {
        0 => String::new(),
        1 => "And 1 more change.\n".to_string(),
        more => format!("And {more} more changes.\n"),
    }
}

/// `tasqx undo --list` (D390).
pub(crate) fn run_undo_list(be: &mut Backend, ctx: &Ctx, limit: Option<u64>) -> CmdOutcome {
    let limit = limit.unwrap_or(20);
    let result = be.call("event.steps", &json!({ "limit": limit }))?;
    let steps = result["steps"].as_array().into_iter().flatten();
    let ids = named_tasks(be, steps.filter_map(|s| s["events"].as_array()).flatten());
    let text = render::steps(ctx, &result, &ids, limit, crate::clock::now());
    Ok((result, text))
}

/// The short id of each task a dependency event names, read once.
fn named_tasks<'a>(be: &mut Backend, events: impl Iterator<Item = &'a Value>) -> render::ShortIds {
    let mut ids = render::ShortIds::new();
    for u in events.filter_map(|e| e["payload"]["depends_on"].as_str()) {
        if ids.contains_key(u) {
            continue;
        }
        let task = be.call("task.get", &json!({ "ref": u })).ok();
        if let Some(n) = task.and_then(|t| t["short_id"].as_i64()) {
            ids.insert(u.to_string(), n);
        }
    }
    ids
}

/// `tasqx history <ref>` (D262): `event.list` scoped to the task, which
/// `--json` prints as it came. The task is read first for the header, and so
/// the ref resolves once; each task a dependency event names is read for its
/// short id.
pub(crate) fn run_history(
    be: &mut Backend,
    ctx: &Ctx,
    r#ref: String,
    limit: Option<u64>,
) -> CmdOutcome {
    let task = be.call("task.get", &json!({ "ref": r#ref }))?;
    let limit = limit.unwrap_or(50);
    let result = be.call("event.list", &json!({ "ref": task["id"], "limit": limit }))?;
    let ids = named_tasks(be, result["events"].as_array().into_iter().flatten());
    let text = render::history(ctx, &task, &result, &ids, limit, crate::clock::now());
    Ok((result, text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{self, Caps};

    /// A daemon from before the steps still runs after an update, and answers
    /// with the one change it took back.
    #[test]
    fn undo_reads_the_answer_of_an_older_daemon() {
        let mut be = Backend::Played(Box::new(|method, _| match method {
            "event.revert" => Ok(json!({
                "reverted": { "event": "e", "op": "accept", "ts": "2026-01-01T00:00:00Z" },
                "short_id": 5, "title": "paint", "restored": { "status": "triage" }, "_rev": 3,
            })),
            _ => Ok(json!({ "short_id": 5, "title": "paint", "status": "triage" })),
        }));
        let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
        let (_, text) = run_undo(&mut be, &ctx, None).expect("undone");
        assert!(text.contains("undid accept"), "{text}");
        assert!(!text.contains("Step"), "{text}");
    }

    /// The redo is kept by then, so this is no failure. An imported task can have
    /// the number of another one as its id.
    #[test]
    fn a_redo_shows_the_task_it_changed_or_none() {
        for (read, shown) in [(Some("2"), true), (Some("other"), false), (None, false)] {
            let mut be = Backend::Played(Box::new(move |method, params| match (method, read) {
                ("event.redo", _) => Ok(json!({
                    "step": 9, "redone": 7, "undo": 8,
                    "tasks": [{ "id": "2", "short_id": 1, "title": "paint" }],
                    "events": [{ "op": "done", "entity_id": "2", "payload": {} }],
                })),
                (_, Some(id)) => {
                    assert_eq!(params["ref"], 1);
                    Ok(json!({ "id": id, "short_id": 1, "title": "paint", "status": "done" }))
                }
                _ => Err(tasqx_core::ApiError::internal("the connection is gone")),
            }));
            let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
            let (result, text) = run_redo(&mut be, &ctx).expect("redone");
            assert_eq!(result["step"], 9);
            assert!(text.contains("Step 7 is done again"), "{text}");
            assert_eq!(text.contains("redid done"), shown, "{text}");
        }
    }

    /// An older daemon does not know `redo`, some steps cannot be redone, and
    /// another shell can have undone one more since.
    #[test]
    fn undo_promises_a_redo_only_when_there_is_one() {
        for (steps, promised) in [
            (json!({ "redo": 7 }), true),
            (json!({ "redo": 6 }), false),
            (json!({ "redo": null }), false),
            (json!({}), false),
        ] {
            let mut be = Backend::Played(Box::new(move |method, _| {
                Ok(match method {
                    "event.revert" => json!({ "step": 7, "passed_over": 0, "changes": [] }),
                    _ => steps.clone(),
                })
            }));
            let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
            let (_, text) = run_undo(&mut be, &ctx, None).expect("undone");
            assert_eq!(text.contains("`tasqx redo`"), promised, "{text}");
        }
    }

    /// The line of each task, up to twenty; the rest is counted.
    #[test]
    fn a_step_with_many_tasks_names_the_first_twenty_and_counts_the_rest() {
        let text = |run: fn(&mut Backend, &Ctx) -> CmdOutcome, count: i64| {
            let mut be = Backend::Played(Box::new(move |method, params| {
                let each = |of: fn(i64) -> Value| (1..=count).map(of).collect::<Vec<_>>();
                Ok(match method {
                    "event.revert" => {
                        json!({ "step": 8, "passed_over": 0, "changes": each(|n| json!({
                        "reverted": { "op": "done" }, "short_id": n, "restored": { "status": "pending" },
                    })) })
                    }
                    "event.redo" => {
                        let tasks = each(|n| json!({ "id": n, "short_id": n }));
                        json!({ "step": 9, "redone": 7, "undo": 8, "tasks": tasks, "events": each(|n| json!({
                        "op": "done", "entity_id": n, "payload": { "from": "pending" },
                    })) })
                    }
                    _ => json!({ "id": params["ref"], "short_id": params["ref"], "title": "paint",
                                 "status": "done" }),
                })
            }));
            let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
            run(&mut be, &ctx).expect("ran").1
        };
        let undo: fn(&mut Backend, &Ctx) -> CmdOutcome = |be, ctx| run_undo(be, ctx, None);
        for (run, said) in [(undo, "undid done"), (run_redo, "redid done")] {
            let both = text(run, 2);
            assert!(
                both.contains("#1  paint") && both.contains("#2  paint"),
                "{both}"
            );
            assert!(!both.contains("more change"), "{both}");
            assert!(text(run, 21).contains("\nAnd 1 more change.\n"));
            let many = text(run, 60);
            assert_eq!(many.matches(said).count(), 20, "{many}");
            assert!(
                many.contains("#20  paint") && !many.contains("#21"),
                "{many}"
            );
            assert!(many.contains("\nAnd 40 more changes.\nStep "), "{many}");
        }
    }
}
