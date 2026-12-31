//! The single dispatch table + the JSON envelope handler (DESIGN.md §2, §4).
//!
//! There is exactly one dispatch function. "Call a function" (CLI, in-process)
//! and "send a JSON command" (stdio `api`) run identical code: the CLI calls
//! `dispatch` directly, while `handle_envelope` wraps the same call with
//! version checking and the request/response envelope.

use serde_json::{json, Map, Value};

use crate::engine::Engine;
use crate::error::ApiError;
use crate::storage;

mod envelope;
mod params;
#[cfg(test)]
mod tests;

pub(crate) use envelope::handle_envelope_taking;
pub use envelope::{error_envelope, handle_envelope, peek_envelope_id};
pub use params::PARAMS;

use params::check_params;

/// The API major version this build speaks.
pub const API_VERSION: &str = "1";

/// The methods that only a daemon answers (D379, D380): it knows which sync
/// runs. Everywhere else they are refused, with who does.
pub const DAEMON_METHODS: [&str; 3] = ["sync.status", "sync.start", "sync.automatic"];

/// The single dispatch table. Routes a method name + params to a handler.
/// This is the load-bearing seam every surface shares.
pub fn dispatch(engine: &Engine, method: &str, params: &Value) -> Result<Value, ApiError> {
    dispatch_numbered(engine, method, params).map(|(result, _)| result)
}

/// [`dispatch`] with the step the call wrote (D396): `None` when it wrote none.
fn dispatch_numbered(
    engine: &Engine,
    method: &str,
    params: &Value,
) -> Result<(Value, Option<i64>), ApiError> {
    check_params(method, params)?;
    let call = storage::one_step(method);
    let result = route(engine, method, params)?;
    Ok((result, call.wrote()))
}

fn route(engine: &Engine, method: &str, params: &Value) -> Result<Value, ApiError> {
    match method {
        "project.create" => engine.project_create(params),
        "task.add" => engine.task_add(params),
        "task.list" => engine.task_list(params),
        "task.start" => engine.task_start(params),
        "task.stop" => engine.task_stop(params),
        "task.adjust_tracked" => engine.task_adjust_tracked(params),
        "task.done" => engine.task_done(params),
        "task.modify" => engine.task_modify(params),
        "task.get" => engine.task_get(params),
        "task.brief" => engine.task_brief(params),
        "task.next" => engine.task_next(params),
        "task.cancel" => engine.task_cancel(params),
        "task.claim" => engine.task_claim(params),
        "task.release" => engine.task_release(params),
        "task.reopen" => engine.task_reopen(params),
        "task.triage" => engine.task_triage(params),
        "task.triage_list" => engine.task_triage_list(params),
        "tag.add" => engine.tag_add(params),
        "tag.remove" => engine.tag_remove(params),
        "project.list" => engine.project_list(params),
        "project.use" => engine.project_use(params),
        "project.archive" => engine.project_archive(params),
        "project.unarchive" => engine.project_unarchive(params),
        "check.add" => engine.check_add(params),
        "check.set" => engine.check_set(params),
        "check.remove" => engine.check_remove(params),
        "annotation.add" => engine.annotation_add(params),
        "annotation.remove" => engine.annotation_remove(params),
        "annotation.update" => engine.annotation_update(params),
        "annotation.move" => engine.annotation_move(params),
        "token.add" => engine.token_add(params),
        "token.remove" => engine.token_remove(params),
        "tokens.recompute" => engine.token_recompute(params),
        "dependency.add" => engine.dependency_add(params),
        "dependency.remove" => engine.dependency_remove(params),
        other => dispatch_knowledge(engine, other, params),
    }
}

/// The methods over the memory, the links to it and the notes.
fn dispatch_knowledge(engine: &Engine, method: &str, params: &Value) -> Result<Value, ApiError> {
    match method {
        "link.add" => engine.link_add(params),
        "link.remove" => engine.link_remove(params),
        "link.list" => engine.link_list(params),
        "memory.add" => engine.memory_add(params),
        "memory.search" => engine.memory_search(params),
        "memory.get" => engine.memory_get(params),
        "memory.remove" => engine.memory_remove(params),
        "memory.import" => engine.memory_import(params),
        "memory.refresh" => engine.memory_refresh(params),
        "memory.rulings" => engine.memory_rulings(params),
        "memory.list" => engine.memory_list(params),
        "memory.update" => engine.memory_update(params),
        "note.add" => engine.note_add(params),
        "note.list" => engine.note_list(params),
        "note.get" => engine.note_get(params),
        "note.update" => engine.note_update(params),
        "note.remove" => engine.note_remove(params),
        "note.promote" => engine.note_promote(params),
        other => dispatch_whole_store(engine, other, params),
    }
}

/// The methods over several tasks, the store as a whole and the daemon.
fn dispatch_whole_store(engine: &Engine, method: &str, params: &Value) -> Result<Value, ApiError> {
    match method {
        "task.bulk" => engine.task_bulk(params),
        "report.summary" => engine.report_summary(params),
        "report.outcomes" => engine.report_outcomes(params),
        "store.export" => engine.store_export(params),
        "store.import" => engine.store_import(params),
        "graph.query" => engine.graph_query(params),
        "event.revert" => engine.event_revert_with(params),
        "event.redo" => engine.event_redo(),
        "event.steps" => engine.event_steps(params),
        "git.event" => engine.git_event(params),
        "event.list" => engine.event_list(params),
        "reminder.fire" => engine.reminder_fire(params),
        "core.capabilities" => engine.capabilities(),
        "otlp.status" => engine.otlp_status(),
        "sync.status" => engine.sync_needs_the_daemon(),
        "sync.start" => engine.sync_needs_the_daemon(),
        "sync.automatic" => engine.sync_automatic(params),
        other => Err(ApiError::bad_request(format!(
            "unknown method: {other} — call core.capabilities for the method list"
        ))),
    }
}

/// The MVP method surface, for `core.capabilities` feature-detection.
///
/// Both halves render from [`PARAMS`]: the method list is the table's keys, and
/// `params` publishes the accepted set the gate enforces, so a client can check
/// a call before making it and the published answer cannot disagree with the
/// enforced one. The method list used to be a second hand-kept copy of the
/// dispatch match — the same drift shape one level up.
pub fn capabilities() -> Value {
    json!({
        "api": API_VERSION,
        "methods": PARAMS.iter().map(|(m, _, _)| *m).collect::<Vec<_>>(),
        "params": PARAMS.iter().map(|(m, keys, _)| (m.to_string(), json!(keys))).collect::<Map<_, _>>(),
        "features": ["dependencies", "filter.boolean", "reminders"],
        "urgency_full": crate::urgency::DUE_WEIGHT,
    })
}
