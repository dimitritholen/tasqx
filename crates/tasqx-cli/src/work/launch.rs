//! One launch: claim, start, spawn, wait, and give back.

use std::path::PathBuf;

use serde_json::{json, Value};
use tasqx_core::markdown::DetailOpts;
use tasqx_core::ApiError;

use crate::backend::{db_path, Backend};
use crate::theme::Ctx;
use crate::tui::pick_screen::gone_or;
use crate::{exit_after_output, verbs, CmdOutcome};

use super::agent_args::start_context;
use super::agent_choice::program;
use super::codex_sessions::{codex_sessions, record_sessions};
use super::command_line::launch_args;
use super::questions::Target;
use super::store_calls::{cleanup, reconnect};

/// D236's longest lease: one session of agent work holds the task this long
/// at most, and a crashed `tasqx work` frees it after.
const LEASE: &str = "24h";

/// `task.brief`'s params for the launch: the rulings are those for this
/// directory's project, the one the agent's own MCP session infers too. A
/// directory that is not UTF-8 cannot be named in JSON without loss, so it
/// sends none, as the MCP server does.
pub(super) fn brief_params(task_ref: &str, workdir: Option<&std::path::Path>) -> Value {
    let workdir = workdir.and_then(std::path::Path::to_str);
    json!({ "ref": task_ref, "rulings": true, "workdir": workdir })
}

/// Claim, start, spawn, wait; then stop, release and clean up whatever the
/// child did, and hand its exit code on.
pub(super) fn launch(
    be: &mut Backend,
    ctx: &Ctx,
    target: &Target,
    agent: &'static str,
) -> CmdOutcome {
    // Reads first: a ref that does not resolve fails here, having written
    // nothing.
    let workdir = std::env::current_dir().ok();
    let brief = match target {
        Target::Ref(r) => be.call("task.brief", &brief_params(r, workdir.as_deref()))?,
        Target::Shown(c) => be
            .call("task.brief", &brief_params(&c.id, workdir.as_deref()))
            .map_err(|e| gone_or(e, c.short_id, "launched"))?,
    };
    // Every write below goes by the UUID, so a number that passes to another
    // task before or during the session cannot redirect one (D320), and so do
    // the commands a failed cleanup prints, which are typed later still. The
    // short id is what the agent is told.
    let sid = brief["task"]["short_id"].as_i64().unwrap_or(0);
    let id = brief["task"]["id"].as_str().unwrap_or_default().to_string();
    let program = program(agent)?;

    let session = tasqx_core::clock::uuid_v7().to_string();
    let actor = format!("work:{agent}:{}", std::process::id());
    let opts = DetailOpts {
        time: ctx.time_format,
        now: crate::clock::now(),
    };
    let context = start_context(&brief, &actor, &opts);
    let path = context_path(&session)?;
    let args = launch_args(agent, &program, &session, &path, &context)?;
    // Never over an existing file, so a planted file or link is refused. 0600
    // on Unix; on Windows it takes the temp folder's rights, which for the
    // user's own %TEMP% admit by default only the administrators and the
    // system besides the user (D347).
    write_private(&path, &context.text)?;
    // Codex picks its own session id, and its SessionStart hook appends it
    // here (D256); created the same way, so the hook only ever appends.
    let sessions = (agent == "codex").then(|| path.with_extension("sessions"));
    if let Some(file) = &sessions {
        write_private(file, "")?;
    }
    // The agent's own tasqx (its MCP server, a `tasqx` it runs) must reach
    // the store this claim is in: the daemon this process routed through, or
    // the file it holds in-process.
    // Through a daemon that is its socket AND its store file, because `tasqx
    // mcp serve` opens TASQX_DB and never asks the socket. In-process it is
    // the file, and no inherited socket that may serve another store.
    let mut route: Vec<(&str, std::ffi::OsString)> = Vec::new();
    let in_process = be.remote_socket().is_none();
    if let Some(sock) = be.remote_socket() {
        route.push(("TASQX_SOCK", sock.into()));
    }
    let db = match in_process {
        // Absolute, so an agent that changes directory still opens this file.
        true => db_path()
            .ok()
            .map(|db| {
                std::fs::canonicalize(&db).unwrap_or_else(|_| {
                    std::env::current_dir().map_or(db.clone(), |cwd| cwd.join(&db))
                })
            })
            .map(PathBuf::into_os_string),
        false => be.call("core.capabilities", &json!({}))?["store"]
            .as_str()
            .map(Into::into),
    };
    if let Some(db) = db {
        route.push(("TASQX_DB", db));
    }

    // The store writes, right before the spawn.
    let claim = be.call(
        "task.claim",
        &json!({ "ref": id, "lease": LEASE, "actor": actor }),
    );
    let started = claim.and_then(|_| {
        be.call(
            "task.start",
            &json!({ "ref": id, "actor": actor, "session_id": session, "client": agent }),
        )
    });
    let was_started = started.is_ok();
    // When this launch began, read right before the spawn rather than taken
    // from the timer: a rollout codex started before it is not this
    // launch's (D256).
    let since = started.as_ref().ok().map(|_| crate::clock::now());
    // Codex's id file, and where and when codex was launched, for a done
    // run inside it (`launch_session`).
    let mut codex_env: Vec<(&str, std::ffi::OsString)> = Vec::new();
    if let Some(file) = &sessions {
        codex_env.push(("TASQX_WORK_SESSIONS", file.into()));
        // The uuid, not the short id: a short id is only unique in one store.
        codex_env.push(("TASQX_WORK_TASK_UUID", id.clone().into()));
        if let Some(cwd) = &workdir {
            codex_env.push(("TASQX_WORK_CWD", cwd.into()));
        }
        if let Some(since) = since {
            codex_env.push(("TASQX_WORK_SINCE", since.to_string().into()));
        }
    }
    let ran = started.and_then(|_| {
        // Ctrl-C belongs to the agent: tasqx must outlive it to clean up.
        let _ = ctrlc::set_handler(|| {});
        let mut child = std::process::Command::new(&program);
        if in_process {
            child.env_remove("TASQX_SOCK");
        }
        // A launch inside a codex session must not hand that session's file
        // on: the child's `tasqx done` would read as codex (D256).
        child
            .env_remove("TASQX_WORK_SESSIONS")
            .env_remove("TASQX_WORK_TASK_UUID")
            .env_remove("TASQX_WORK_CWD")
            .env_remove("TASQX_WORK_SINCE");
        child
            .args(&args)
            .env("TASQX_WORK_TASK", sid.to_string())
            .env("TASQX_WORK_SESSION", &session)
            .env("TASQX_WORK_CONTEXT", &path)
            .envs(codex_env)
            .envs(route)
            .status()
            .map_err(|e| ApiError::internal(format!("could not run {}: {e}", program.display())))
    });

    // After the child, whatever happened. The connection sat idle for the
    // whole session, and the daemon drops a client idle for 15 minutes, so
    // cleanup starts on a fresh one.
    reconnect(be);
    let params = json!({ "ref": id, "actor": actor });
    if was_started {
        let fix = format!("tasqx stop {id} --holder {actor}");
        cleanup(be, "task.stop", &params, &fix);
        if let (Some(file), Some(since), Some(cwd)) = (&sessions, since, &workdir) {
            let ids = codex_sessions(file, cwd, since);
            record_sessions(be, &params, &ids);
        }
    }
    let fix = format!("tasqx release {id} --holder {actor}");
    cleanup(be, "task.release", &params, &fix);
    let _ = std::fs::remove_file(&path);
    if let Some(file) = &sessions {
        let _ = std::fs::remove_file(file);
    }

    // shortcut: a child killed by a signal reports 1, not 128+signal.
    let code = ran?.code().unwrap_or(1);
    exit_after_output(code);
    Ok((
        json!({ "launched": true, "short_id": sid, "agent": agent, "session_id": session, "exit_code": code }),
        String::new(),
    ))
}

/// Where the start context of `session` is written: in the temp folder,
/// made absolute, so an agent that changes directory still reaches it and
/// Codex is told a path it can open from anywhere (D347).
fn context_path(session: &str) -> Result<PathBuf, ApiError> {
    std::path::absolute(std::env::temp_dir().join(format!("tasqx-work-{session}.md")))
        .map_err(|e| ApiError::internal(format!("cannot find the temp folder: {e}")))
}

/// `text` in a new file at `path`, 0600 on Unix, never over an existing one.
fn write_private(path: &std::path::Path, text: &str) -> Result<(), ApiError> {
    verbs::write_new(path, text)
        .map_err(|e| ApiError::internal(format!("cannot write {}: {e}", path.display())))
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use super::*;

    /// A directory that is not UTF-8 cannot be named in JSON: the brief is
    /// asked without one (no project inferred), never a panic.
    #[cfg(unix)]
    #[test]
    fn a_non_utf8_directory_sends_no_workdir_rather_than_panicking() {
        use std::os::unix::ffi::OsStrExt;
        let dir = std::path::Path::new(std::ffi::OsStr::from_bytes(b"/tmp/caf\xe9"));
        let p = brief_params("7", Some(dir));
        assert!(p["workdir"].is_null(), "{p}");
        assert_eq!(p["rulings"], true);
        let p = brief_params("7", Some(std::path::Path::new("/tmp/x")));
        assert_eq!(p["workdir"], "/tmp/x");
    }
}
