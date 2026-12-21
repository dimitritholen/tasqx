//! A `tasqx done` run inside a codex work session names that session (D256).

use serde_json::{json, Value};

use crate::backend::Backend;

use super::env::WorkEnv;

/// D256: a `tasqx done` of the very task a codex work session is on, run
/// inside it (the agent's shell), names codex, and codex's own id when the
/// trusted hook wrote one. The post-exit record cannot reach a task already
/// done, and the launcher id on its start matches no rollout. Correlation the
/// caller passed is left as it is.
pub(crate) fn codex_done_correlation(be: &mut Backend, params: &mut Value) {
    let env = WorkEnv::from_env();
    let (Some(task), Some(file)) = (env.task_uuid.clone(), env.sessions.as_deref()) else {
        return;
    };
    if ["client", "session_id", "transcript_path"]
        .iter()
        .any(|k| !params[k].is_null())
    {
        return;
    }
    let resolved = be.call("task.get", &json!({ "ref": params["ref"] }));
    if resolved
        .ok()
        .and_then(|t| t["id"].as_str().map(str::to_string))
        != Some(task)
    {
        return;
    }
    // Correlation turns off D247's measure of every session the task's
    // starts named since its previous done: add it only when this launch's
    // own is the only one, so an earlier session is never the one lost.
    let own = env.session.as_deref();
    // In append order, as attribution walks done cycles: a done synced in
    // from a machine whose clock runs ahead sorts out of place by id.
    let Ok(log) = be.call(
        "event.list",
        &json!({ "ref": params["ref"], "limit": i64::MAX, "order": "append" }),
    ) else {
        return;
    };
    let events = log["events"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let earlier = events
        .iter()
        .take_while(|e| e["op"] != "done")
        .filter_map(|e| e["payload"]["session_id"].as_str())
        .any(|sid| Some(sid) != own);
    if earlier {
        return;
    }
    // Never by client alone: that reads every codex rollout in the window,
    // other projects' too. Unknown, the cycle is under-counted instead.
    // A session any earlier done already named: a correlated done
    // measures from the task's earliest start (#4203), so naming it again
    // would count that cycle twice. Under-counted instead, until #4203.
    let named = |id: &str| {
        events
            .iter()
            .any(|e| e["op"] == "done" && e["payload"]["session_id"] == id)
    };
    if let Some(id) = launch_session(&env, file).filter(|id| !named(id)) {
        params["client"] = json!("codex");
        params["session_id"] = json!(id);
    }
}

/// The launch's codex session while codex still runs: the one id its hook
/// wrote, else the one rollout codex started in the launch directory since
/// the launch (`TASQX_WORK_CWD`, `TASQX_WORK_SINCE`; the agent may have
/// changed directory). Several hooked ids (a `/new`) or matches: `None`.
fn launch_session(env: &WorkEnv, file: &std::ffi::OsStr) -> Option<String> {
    let hooked = std::fs::read_to_string(file).unwrap_or_default();
    let mut ids: Vec<&str> = hooked.lines().collect();
    ids.sort_unstable();
    ids.dedup();
    let found = match ids[..] {
        [id] => return Some(id.to_string()),
        [] => tasqx_core::tokens::codex::sessions_started(
            &tasqx_core::tokens::codex::default_roots(),
            std::path::Path::new(env.cwd.as_deref()?),
            env.since.as_deref()?.parse().ok()?,
        ),
        _ => return None,
    };
    match <[String; 1]>::try_from(found) {
        Ok([id]) => Some(id),
        Err(_) => None,
    }
}
