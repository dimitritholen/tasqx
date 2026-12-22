//! `tasqx hook claude|codex`: what the agent runs on a hook event.

use serde_json::Value;

use super::env::WorkEnv;

/// `tasqx hook claude|codex` (D248, D256): what the agent runs on a hook
/// event. It acts only inside the `tasqx work` session it was registered
/// for, and never breaks the agent: every fault is a stderr line and the exit
/// is 0.
pub(crate) fn run_hook(agent: &str) {
    // Outside a work session (a hook copied into someone's own settings),
    // the input is not even read. A codex session is one that named a file
    // for codex's id.
    let env = WorkEnv::from_env();
    if !env.task || (agent == "codex" && env.sessions.is_none()) {
        return;
    }
    let command = format!("tasqx hook {agent}");
    let mut input = String::new();
    use std::io::Read;
    let parsed = std::io::stdin()
        .read_to_string(&mut input)
        .map_err(|e| e.to_string())
        .and_then(|_| serde_json::from_str::<Value>(&input).map_err(|e| e.to_string()));
    let hook = match parsed {
        Ok(v) => v,
        Err(e) => return eprintln!("{command}: unreadable hook input: {e}"),
    };
    // Claude runs under the id `work` chose, so another id is another
    // session's hook, a nested `claude` say. Codex picks its own id.
    let session = env.session.as_deref();
    if agent == "claude" && (session.is_none() || hook["session_id"].as_str() != session) {
        return;
    }
    if let Err(e) = on_event(
        &env,
        agent,
        hook["hook_event_name"].as_str().unwrap_or(""),
        &hook,
    ) {
        eprintln!("{command}: {e}");
    }
}

/// One arm per hook event `work` registers; adding an event is an arm here
/// and a key in `claude_settings` or `codex_hooks`.
fn on_event(env: &WorkEnv, agent: &str, event: &str, hook: &Value) -> Result<(), String> {
    match event {
        "SessionStart" if agent == "codex" => append_session(env, hook),
        // Entry points: the handoff (#4177) and the per-turn push (#4185)
        // hang off these. Tokens are measured when the task completes.
        "SessionStart" | "SessionEnd" => Ok(()),
        other => Err(format!("no handler for hook event {other:?}")),
    }
}

/// Codex's SessionStart: its own session id, appended to the file `work`
/// created for it, which `launch` records on the task after codex exits
/// (D256). Never creates the file: it is `work`'s, made as private as
/// the temp folder (D347).
fn append_session(env: &WorkEnv, hook: &Value) -> Result<(), String> {
    use std::io::Write;
    let id = hook["session_id"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("SessionStart without a session_id")?;
    let file = env.sessions.clone().unwrap_or_default();
    std::fs::OpenOptions::new()
        .append(true)
        .open(&file)
        .and_then(|mut f| writeln!(f, "{id}"))
        .map_err(|e| format!("cannot record session {id}: {e}"))
}
