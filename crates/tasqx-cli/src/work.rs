//! `tasqx work` (D245): launch the user's own agent CLI bound to a task.
//!
//! tasqx holds no AI and no credentials here. It runs the official `claude`
//! or `codex` binary found on PATH as a child on this terminal, with the
//! task's start context passed the way each CLI documents, and waits. Every
//! question comes first and writes nothing; the claim and the timer are taken
//! right before the spawn and given back after it, whatever the child did.

use std::io::Write;
use std::path::PathBuf;

use serde_json::{json, Value};
use tasqx_core::markdown::DetailOpts;
use tasqx_core::{ApiError, ErrorCode};

use crate::backend::{db_path, Backend};
use crate::theme::Ctx;
use crate::tui::pick_screen::{
    gone_or, no_candidates, pick_candidates, pick_loop, pick_rows, Chosen,
};
use crate::{config, exit_after_output, note_after_output, tui, verbs, CmdOutcome};

/// The agent CLIs `tasqx work` can launch, in the order a prompt offers them;
/// the first one found on PATH is the default under Enter.
pub const AGENTS: &[&str] = &["claude", "codex"];

/// D236's longest lease: one session of agent work holds the task this long
/// at most, and a crashed `tasqx work` frees it after.
const LEASE: &str = "24h";

/// How the agent is decided before anything is asked.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    Use(&'static str),
    /// More than one is installed and none is remembered: ask among these.
    Ask(Vec<&'static str>),
}

/// `--agent`, else the remembered `work.agent` when it is still installed,
/// else the one agent on PATH, else a question among the installed ones.
pub(crate) fn choose_agent(
    flag: Option<&str>,
    remembered: Option<&str>,
    installed: &[&'static str],
) -> Result<Choice, ApiError> {
    if let Some(f) = flag {
        return installed
            .iter()
            .find(|a| **a == f)
            .map(|a| Choice::Use(a))
            .ok_or_else(|| ApiError::not_found(format!("`{f}` is not on PATH"), None));
    }
    if let Some(a) = remembered.and_then(|r| installed.iter().find(|a| **a == r)) {
        return Ok(Choice::Use(a));
    }
    match installed {
        [] => Err(ApiError::not_found(
            "neither `claude` nor `codex` is on PATH — install one of them to use `tasqx work`",
            None,
        )),
        [one] => Ok(Choice::Use(one)),
        many => Ok(Choice::Ask(many.to_vec())),
    }
}

/// The agents found on PATH, in [`AGENTS`] order.
fn installed() -> Vec<&'static str> {
    AGENTS
        .iter()
        .copied()
        .filter(|a| on_path(a).is_some())
        .collect()
}

/// Where `name` is on PATH.
///
/// shortcut: on Windows only `name.exe` and `name.cmd` are tried, not the
/// whole PATHEXT list; widen it if an agent ships another wrapper.
fn on_path(name: &str) -> Option<PathBuf> {
    let names: Vec<String> = if cfg!(windows) {
        vec![format!("{name}.exe"), format!("{name}.cmd")]
    } else {
        vec![name.to_string()]
    };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
        .find(|p| p.is_file())
}

fn setting() -> &'static config::Setting {
    config::find("work.agent").expect("work.agent is a setting")
}

/// A ref is a short id or a UUID. Anything else is words, which `work` does
/// not search yet.
fn is_ref(r: &str) -> bool {
    let r = r.trim();
    (!r.is_empty() && r.chars().all(|c| c.is_ascii_digit()))
        || (r.len() == 36 && r.chars().all(|c| c.is_ascii_hexdigit() || c == '-'))
}

fn ask_refusal(options: &[&str]) -> ApiError {
    ApiError::bad_request(format!(
        "`tasqx work` would ask which agent to launch, and this is not a terminal: \
         pass `--agent {}` (or one of {}), or set `work.agent` once",
        options[0],
        options.join(", ")
    ))
}

/// Everything `work` refuses without a store and without asking, so it runs
/// above the store-open (a refusal creates no database, as `pick`'s does
/// not). Off a terminal, every question is a refusal naming what to pass.
pub(crate) fn refusal(r: Option<&str>, flag: Option<&str>, interactive: bool) -> Option<ApiError> {
    if let Some(r) = r.filter(|r| !is_ref(r)) {
        return Some(ApiError::bad_request(format!(
            "`tasqx work` takes a task id, and {r:?} is not one — add the work with \
             `tasqx add` first, then `tasqx work <id>`"
        )));
    }
    let remembered = config::toml_value(None, setting());
    match choose_agent(flag, remembered.as_deref(), &installed()) {
        Err(e) => return Some(e),
        Ok(Choice::Ask(options)) if !interactive => return Some(ask_refusal(&options)),
        Ok(_) => {}
    }
    if r.is_none() && !interactive {
        return Some(ApiError::bad_request(
            "`tasqx work` would open the task browser, and this is not a terminal: \
             name the task with `tasqx work <ref>`",
        ));
    }
    None
}

/// The answer to the one agent question: Enter is the first option, a name
/// or its number picks it, anything else (`q`, EOF) cancels.
pub(crate) fn parse_answer(line: &str, options: &[&'static str]) -> Option<&'static str> {
    let a = line.trim();
    if a.is_empty() {
        return options.first().copied();
    }
    if let Ok(n) = a.parse::<usize>() {
        return n.checked_sub(1).and_then(|i| options.get(i).copied());
    }
    options.iter().copied().find(|o| *o == a)
}

/// One line on stderr, one line read: the single pre-launch question.
fn ask_agent(options: &[&'static str]) -> Option<&'static str> {
    let listed: Vec<String> = options
        .iter()
        .enumerate()
        .map(|(i, o)| format!("{}) {o}", i + 1))
        .collect();
    eprint!(
        "Launch which agent? {}  [Enter: {}, q: cancel] ",
        listed.join("  "),
        options[0]
    );
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    match std::io::stdin().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => parse_answer(&line, options),
    }
}

/// The pick browser over `@working`, as a chooser. `None` when the reader left.
fn choose_task(be: &mut Backend, ctx: &Ctx) -> Result<Option<Chosen>, ApiError> {
    let mut app = chooser(be, ctx)?;
    tui::with_terminal(|term| pick_loop(term, &mut tui::Crossterm, be, &mut app))
        .map_err(|e| ApiError::internal(format!("terminal error: {e}")))
}

/// The chooser's state, the cursor on `task.next`'s answer, or the refusal an
/// empty set gives, read before any terminal is touched.
fn chooser(be: &mut Backend, ctx: &Ctx) -> Result<tui::pick::App, ApiError> {
    let filter = "@working";
    let rows = pick_rows(&work_candidates(be)?);
    if rows.is_empty() {
        return Err(no_candidates(filter));
    }
    let next = be.call("task.next", &json!({}))?["task"]["short_id"].as_i64();
    Ok(tui::pick::App::new(rows, ctx, filter, crate::clock::now()).choosing(next))
}

/// The tasks the chooser offers: `@working` less what the launch could not
/// claim and start as its own fresh `work:` holder, which no task is held by
/// yet: a task with a live claim, or with a clock already running.
fn work_candidates(be: &mut Backend) -> Result<Value, ApiError> {
    let mut listed = pick_candidates(be, "@working", None)?;
    if let Some(rows) = listed.get_mut("tasks").and_then(Value::as_array_mut) {
        rows.retain(|t| t["claimed_by"].is_null() && t["status"] != "active");
        let n = rows.len();
        listed["count"] = json!(n);
    }
    Ok(listed)
}

/// Leaving a question: exit 0, nothing written, nothing printed.
fn cancelled() -> CmdOutcome {
    Ok((json!({ "launched": false }), String::new()))
}

/// `tasqx work [REF] [--agent claude|codex]`.
pub(crate) fn run_work(
    be: &mut Backend,
    ctx: &Ctx,
    r: Option<String>,
    flag: Option<String>,
) -> CmdOutcome {
    let remembered = config::toml_value(None, setting());
    let decided = decide(
        be,
        r,
        AgentQuestion {
            flag: flag.as_deref(),
            remembered: remembered.as_deref(),
            installed: &installed(),
            interactive: tui::is_interactive(&ctx.caps),
        },
        |be| choose_task(be, ctx),
        ask_agent,
    )?;
    launch_decided(be, decided, |be, target, agent| {
        launch(be, ctx, target, agent)
    })
}

/// The task a launch is for.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Target {
    /// The ref on the command line, as it was typed.
    Ref(String),
    /// The task on the marked row of the chooser.
    Shown(Chosen),
}

/// Hand what [`decide`] settled to `launch`, once, or to nothing at all when
/// the reader left a question.
fn launch_decided(
    be: &mut Backend,
    decided: Option<(Target, &'static str, bool)>,
    launch: impl FnOnce(&mut Backend, &Target, &'static str) -> CmdOutcome,
) -> CmdOutcome {
    let Some((target, agent, remember)) = decided else {
        return cancelled();
    };
    if remember {
        if let Err(e) = config::write_value(None, setting(), agent) {
            note_after_output(format!("note: could not remember the agent: {}", e.message));
        }
    }
    launch(be, &target, agent)
}

/// What settles the agent [`decide`] launches: the `--agent` flag, the
/// remembered choice, the agents on PATH, and whether the reader can be asked.
pub(crate) struct AgentQuestion<'a> {
    pub(crate) flag: Option<&'a str>,
    pub(crate) remembered: Option<&'a str>,
    pub(crate) installed: &'a [&'static str],
    pub(crate) interactive: bool,
}

/// Every question `work` asks, before anything is written: the task (the
/// browser, when no ref was given) and the agent. `None` when the reader
/// left one; otherwise the task, the agent, and whether the agent was the
/// answer to the question (and so is to be remembered).
pub(crate) fn decide(
    be: &mut Backend,
    r: Option<String>,
    agent: AgentQuestion<'_>,
    pick: impl FnOnce(&mut Backend) -> Result<Option<Chosen>, ApiError>,
    ask: impl FnOnce(&[&'static str]) -> Option<&'static str>,
) -> Result<Option<(Target, &'static str, bool)>, ApiError> {
    let target = match r {
        Some(r) => Target::Ref(r.trim().to_string()),
        None => match pick(be)? {
            Some(chosen) => Target::Shown(chosen),
            None => return Ok(None),
        },
    };
    Ok(
        match choose_agent(agent.flag, agent.remembered, agent.installed)? {
            Choice::Use(a) => Some((target, a, false)),
            Choice::Ask(options) if !agent.interactive => return Err(ask_refusal(&options)),
            Choice::Ask(options) => ask(&options).map(|a| (target, a, true)),
        },
    )
}

/// The start context: who launched the agent and on what, the task's brief
/// (the markdown of `tasqx_get_task` with `brief: true`), what "done" means or that it must be
/// asked, and the standing rulings `task.brief` ranked for the task (D246).
pub(crate) fn start_context(brief: &Value, actor: &str, opts: &DetailOpts) -> String {
    let task = &brief["task"];
    let sid = task["short_id"].as_i64().unwrap_or(0);
    let mut out = format!(
        "# tasqx work: task #{sid}\n\n\
         You were launched by `tasqx work` to work on task #{sid}. It is claimed for this \
         session as `{actor}`: pass `actor: \"{actor}\"` on every tasqx tool call about it, \
         or the claim refuses the call. Its timer is running; tasqx stops it and releases \
         the claim when you exit.\n\n"
    );
    out.push_str(&tasqx_core::markdown::task_brief(brief, opts));
    if task["checks"].as_array().is_none_or(Vec::is_empty) {
        out.push_str(
            "\n## Defining done\n\nThis task has no acceptance checks. Before working on it, \
             ask the user what \"done\" means, and record each criterion with \
             tasqx_modify_task with action: \"add_check\".\n",
        );
    }
    if let Some(rulings) = brief["rulings_section"].as_str() {
        out.push_str("\n## Project memory\n\n");
        out.push_str(rulings.trim_end());
        out.push('\n');
    }
    out
}

/// The one hook command, for every event and every session (D248): Codex
/// trusts a hook by the hash of its definition, so it never varies, and the
/// event comes from the hook's stdin.
pub const HOOK_COMMAND: &str = "tasqx hook claude";

/// Codex's one hook command (D256), constant for the same reason: it is
/// trusted once through `/hooks` and then on every run.
pub const CODEX_HOOK_COMMAND: &str = "tasqx hook codex";

/// The `-c` overrides that register [`CODEX_HOOK_COMMAND`] on the Codex
/// hook events `tasqx hook codex` handles, for this run only.
fn codex_hooks() -> Vec<std::ffi::OsString> {
    ["SessionStart", "SessionEnd"]
        .iter()
        .flat_map(|event| {
            [
                "-c".into(),
                format!(
                    "hooks.{event}=[{{hooks=[{{type=\"command\",command=\"{CODEX_HOOK_COMMAND}\"}}]}}]"
                )
                .into(),
            ]
        })
        .collect()
}

/// The `--settings` JSON that registers [`HOOK_COMMAND`] on the Claude hook
/// events `tasqx hook claude` handles. Layered on the user's own settings by
/// Claude for this session only.
fn claude_settings() -> String {
    let group = json!([{ "hooks": [{ "type": "command", "command": HOOK_COMMAND }] }]);
    json!({ "hooks": { "SessionStart": group, "SessionEnd": group } }).to_string()
}

/// How each agent CLI takes the context (D245, verified against claude 2.x
/// and codex-cli 0.164): Claude reads a file, Codex a TOML string.
pub(crate) fn agent_args(
    agent: &str,
    session: &str,
    path: &std::path::Path,
    context: &str,
) -> Vec<std::ffi::OsString> {
    match agent {
        "claude" => vec![
            "--session-id".into(),
            session.into(),
            "--append-system-prompt-file".into(),
            path.into(),
            "--settings".into(),
            claude_settings().into(),
        ],
        _ => [
            "-c".into(),
            format!(
                "developer_instructions={}",
                toml_edit::Value::from(context).to_string().trim()
            )
            .into(),
        ]
        .into_iter()
        .chain(codex_hooks())
        .collect(),
    }
}

/// `task.brief`'s params for the launch: the rulings are those for this
/// directory's project, the one the agent's own MCP session infers too. A
/// directory that is not UTF-8 cannot be named in JSON without loss, so it
/// sends none, as the MCP server does.
fn brief_params(task_ref: &str, workdir: Option<&std::path::Path>) -> Value {
    let workdir = workdir.and_then(std::path::Path::to_str);
    json!({ "ref": task_ref, "rulings": true, "workdir": workdir })
}

/// Claim, start, spawn, wait; then stop, release and clean up whatever the
/// child did, and hand its exit code on.
fn launch(be: &mut Backend, ctx: &Ctx, target: &Target, agent: &'static str) -> CmdOutcome {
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
    let program = on_path(agent)
        .ok_or_else(|| ApiError::not_found(format!("`{agent}` is not on PATH"), None))?;

    let session = tasqx_core::clock::uuid_v7().to_string();
    let actor = format!("work:{agent}:{}", std::process::id());
    let opts = DetailOpts {
        time: ctx.time_format,
        now: crate::clock::now(),
    };
    let context = start_context(&brief, &actor, &opts);
    let path = std::env::temp_dir().join(format!("tasqx-work-{session}.md"));
    // Owner-only and never over an existing file: the brief and the rulings
    // are nobody else's to read in a shared temp dir.
    verbs::write_new(&path, &context)
        .map_err(|e| ApiError::internal(format!("cannot write {}: {e}", path.display())))?;
    // Codex picks its own session id, and its SessionStart hook appends it
    // here (D256); created the same way, so the hook only ever appends.
    let sessions = (agent == "codex").then(|| path.with_extension("sessions"));
    if let Some(file) = &sessions {
        verbs::write_new(file, "")
            .map_err(|e| ApiError::internal(format!("cannot write {}: {e}", file.display())))?;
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
            .args(agent_args(agent, &session, &path, &context))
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

/// Codex's own ids for the session(s) this launch ran (D256): those its
/// SessionStart hook wrote to `file`, else the rollout codex started in `cwd`
/// since `since`. That fallback means the hook did not run, which is said
/// once; two such rollouts (another codex beside this one) leave the launch's
/// unknown, and none is taken.
fn codex_sessions(
    file: &std::path::Path,
    cwd: &std::path::Path,
    since: jiff::Timestamp,
) -> Vec<String> {
    let hooked: Vec<String> = std::fs::read_to_string(file)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect();
    if !hooked.is_empty() {
        return hooked;
    }
    let found = tasqx_core::tokens::codex::sessions_started(
        &tasqx_core::tokens::codex::default_roots(),
        cwd,
        since,
    );
    if found.is_empty() {
        // No session at all: codex never got that far, and has no hook to
        // be told about.
        return found;
    }
    hint_once();
    if found.len() > 1 {
        eprintln!(
            "tasqx: warning: {} codex sessions started in this directory while it ran, and \
             which was this one is unknown: none is recorded, so its tokens are not measured",
            found.len()
        );
        return Vec::new();
    }
    found
}

/// Each id on a start of the task, where D247's fallback finds the session's
/// rollout by it; what was not recorded is said on stderr.
fn record_sessions(be: &mut Backend, params: &Value, ids: &[String]) {
    for id in ids {
        if let Some(why) = record_session(be, params, id) {
            eprintln!(
                "tasqx: warning: codex session {id} was not recorded ({why}); its tokens will \
                 not be measured"
            );
        }
    }
}

/// One id, recorded as a start and a stop at the same moment: the clock is
/// already stopped, so no time is added; `keep`, so no other clock is
/// stopped. `None` when recorded, or refused because the agent closed the
/// task; otherwise why it was not recorded.
fn record_session(be: &mut Backend, params: &Value, id: &str) -> Option<String> {
    let mut start = params.clone();
    start["session_id"] = json!(id);
    start["client"] = json!("codex");
    start["keep"] = json!(true);
    match be.call("task.start", &start) {
        // A clock still running (another actor's, or a cleanup stop lost on
        // the connection) makes the start a no-op, and it is not ours to stop.
        Ok(v) if v["already_running"] == true => Some("the task's clock is still running".into()),
        Ok(_) => {
            let fix = format!(
                "tasqx stop {} --holder {}",
                params["ref"].as_str().unwrap_or(""),
                params["actor"].as_str().unwrap_or("")
            );
            // The two calls read separate clocks and a stop may be delayed,
            // so the interval is taken back: the net is exactly zero.
            let secs = cleanup(be, "task.stop", params, &fix)
                .and_then(|v| tasqx_core::datetime::duration_secs(v["interval"].as_str()?))
                .unwrap_or(0);
            if secs > 0 {
                let adj = json!({
                    "ref": params["ref"],
                    "delta": format!("-{secs}s"),
                    "reason": "tasqx work: recording the codex session id adds no time",
                });
                let _ = be.call("task.adjust_tracked", &adj);
            }
            None
        }
        Err(e) if not_done(&e) => Some(e.message),
        Err(_) => None,
    }
}

/// The `TASQX_WORK_*` variables `launch` hands the agent it starts, read once
/// by whichever entry point runs inside that agent's session.
struct WorkEnv {
    task: bool,
    task_uuid: Option<String>,
    session: Option<String>,
    sessions: Option<std::ffi::OsString>,
    cwd: Option<std::ffi::OsString>,
    since: Option<String>,
}

impl WorkEnv {
    fn from_env() -> Self {
        WorkEnv {
            task: std::env::var_os("TASQX_WORK_TASK").is_some(),
            task_uuid: std::env::var("TASQX_WORK_TASK_UUID").ok(),
            session: std::env::var("TASQX_WORK_SESSION").ok(),
            sessions: std::env::var_os("TASQX_WORK_SESSIONS"),
            cwd: std::env::var_os("TASQX_WORK_CWD"),
            since: std::env::var("TASQX_WORK_SINCE").ok(),
        }
    }
}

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

/// The file beside `config.toml` that serialises [`hint_once`] across
/// processes (#94). Empty; only its lock matters.
const HINT_LOCK: &str = ".codex-hook-hint.lock";

/// The one-time hint that codex skipped the hook (D256), remembered in the
/// `work.codex_hook_hint` setting.
fn hint_once() {
    hint_once_in(config::config_dir().as_deref(), || {
        eprintln!(
            "tasqx: codex did not run its `{CODEX_HOOK_COMMAND}` hook, so tasqx found the \
             session from its rollout instead. Codex skips a hook until you trust it: run \
             /hooks in codex once and trust `{CODEX_HOOK_COMMAND}`. (Said once.)"
        );
    });
}

/// [`hint_once`] over the `config.toml` in `dir`, saying the hint with `say`.
///
/// The setting is read fresh, not through the process's one parse (D274,
/// #94): that parse is from before codex started, and another `tasqx work`
/// or a `tasqx config set` may have written it while codex ran.
///
/// The read, the saying and the write hold an exclusive lock on
/// [`HINT_LOCK`] beside the file, so two sessions ending together say it
/// once. The lock is only ever tried, never waited for: a session that finds
/// it held skips the hint, which the holder is saying, rather than hold up
/// the task release that follows. The OS drops the lock with the process. A
/// lock file that cannot be opened (a read-only directory, say) leaves the
/// hint unserialised, as it was.
fn hint_once_in(dir: Option<&std::path::Path>, say: impl FnOnce()) {
    let setting = config::find("work.codex_hook_hint").expect("work.codex_hook_hint is a setting");
    let lock = dir.and_then(|dir| {
        std::fs::create_dir_all(dir).ok()?;
        std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(HINT_LOCK))
            .ok()
    });
    if let Some(file) = &lock {
        if let Err(std::fs::TryLockError::WouldBlock) = file.try_lock() {
            return;
        }
    }
    if dir
        .and_then(|dir| config::toml_value(Some(dir), setting))
        .as_deref()
        == Some("false")
    {
        return;
    }
    say();
    if let Err(e) = config::write_value(dir, setting, "false") {
        eprintln!("tasqx: note: could not remember the hint: {}", e.message);
    }
}

/// A new connection to the daemon `be` routes through; `false` when there is
/// none to make (in-process, or the daemon is gone).
fn reconnect(be: &mut Backend) -> bool {
    let Some(socket) = be.remote_socket().map(str::to_string) else {
        return false;
    };
    match tasqx_core::daemon::try_connect(&socket) {
        Some(conn) => {
            *be = Backend::Remote { conn, socket };
            true
        }
        None => false,
    }
}

/// Whether a failed call says nothing about the task — the connection or
/// the store failed, or the store stayed busy past its timeout (#12) —
/// rather than refusing because of what the task is.
fn not_done(e: &ApiError) -> bool {
    e.code == ErrorCode::Internal || e.is_retryable()
}

/// One after-session call. A refusal means the agent already stopped or
/// closed the task, and is fine. A call that fails on the connection is
/// retried once on a fresh one; a failure after that is said, naming `fix`.
fn cleanup(be: &mut Backend, method: &str, params: &Value, fix: &str) -> Option<Value> {
    let lost = |r: &Result<Value, ApiError>| matches!(r, Err(e) if not_done(e));
    let mut result = be.call(method, params);
    if lost(&result) && reconnect(be) {
        result = be.call(method, params);
    }
    if let (true, Err(e)) = (lost(&result), &result) {
        eprintln!(
            "tasqx: warning: {method} did not happen ({}); run `{fix}`",
            e.message
        );
    }
    result.ok()
}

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
/// and a key in [`claude_settings`] or [`codex_hooks`].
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
/// (D256). Never creates the file: it is `work`'s, made owner-only.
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

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tasqx_core::markdown::{DetailOpts, TimeFormat};
    use tasqx_core::Engine;

    use super::*;
    use crate::backend::Backend;

    /// A scratch directory of this test's own, empty.
    fn hint_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tasqx-hookhint-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// #94: the hint's setting is read after codex exits, which can be an hour
    /// after `build_ctx` parsed `config.toml` (D274). Another `tasqx work` may
    /// have said the hint and written `false` meanwhile, or the user may have
    /// run `tasqx config set`; the hint must not be said again. The file is
    /// written behind the process's parse, as another process writes it.
    #[test]
    fn the_codex_hook_hint_reads_the_setting_after_codex_exits() {
        let dir = hint_dir("fresh");
        let hint = config::find("work.codex_hook_hint").unwrap();
        // The process's parse of this file, taken before the file exists.
        let launch = config::ConfigFile::at(&dir);
        assert_eq!(launch.value(hint), None, "no file at launch");

        std::fs::write(dir.join("config.toml"), "[work]\ncodex_hook_hint = false\n").unwrap();
        let mut said = false;
        hint_once_in(Some(&dir), || said = true);
        assert!(
            !said,
            "a hint another process already said must not be said again"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #94 review: a session that finds the hint's lock held must not wait for
    /// it. The holder is another session writing the hint to its stderr, and
    /// this one has a task to release; it skips the hint, which the holder is
    /// saying anyway.
    #[test]
    fn a_held_hint_lock_does_not_delay_the_session_that_finds_it() {
        let dir = hint_dir("held");
        let held = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(HINT_LOCK))
            .unwrap();
        held.lock().unwrap();
        let (done, finished) = std::sync::mpsc::channel();
        let other = dir.clone();
        let session = std::thread::spawn(move || {
            let mut said = false;
            hint_once_in(Some(&other), || said = true);
            done.send(said).unwrap();
        });
        let said = finished.recv_timeout(std::time::Duration::from_secs(2));
        drop(held);
        session.join().unwrap();
        assert_eq!(
            said,
            Ok(false),
            "the session waited on the lock, or said the hint its holder is saying"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #94 review: two `tasqx work` sessions ending together both read the
    /// hint as due before either wrote `false`, and both said it. Each saying
    /// here takes long enough for every other caller to read the setting in
    /// the meantime; the hint must still be said once.
    #[test]
    fn two_sessions_ending_together_say_the_hint_once() {
        let dir = hint_dir("race");
        let said = std::sync::atomic::AtomicUsize::new(0);
        let start = std::sync::Barrier::new(4);
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    start.wait();
                    hint_once_in(Some(&dir), || {
                        said.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        std::thread::sleep(std::time::Duration::from_millis(200));
                    });
                });
            }
        });
        assert_eq!(
            said.into_inner(),
            1,
            "the hint is said once, however many sessions end"
        );
        let hint = config::find("work.codex_hook_hint").unwrap();
        assert_eq!(
            config::toml_value(Some(&dir), hint).as_deref(),
            Some("false")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #12: a store busy past its timeout is `conflict` now, not `internal`,
    /// and still a call that did not happen rather than a refusal.
    #[test]
    fn a_busy_store_is_a_call_that_did_not_happen_not_a_refusal() {
        let busy = ApiError::new(
            ErrorCode::Conflict,
            "the store is busy",
            Some(json!({ "retryable": true })),
        );
        assert!(not_done(&busy));
        assert!(not_done(&ApiError::internal("connection lost")));
        assert!(!not_done(&ApiError::conflict("task is closed")));
    }

    #[test]
    fn the_agent_comes_from_the_flag_then_memory_then_path_then_one_question() {
        let both = &["claude", "codex"][..];
        assert_eq!(
            choose_agent(Some("codex"), Some("claude"), both).unwrap(),
            Choice::Use("codex")
        );
        assert!(
            choose_agent(Some("codex"), None, &["claude"]).is_err(),
            "a flag naming a missing agent"
        );
        assert_eq!(
            choose_agent(None, Some("codex"), both).unwrap(),
            Choice::Use("codex")
        );
        // A remembered agent that is gone no longer counts.
        assert_eq!(
            choose_agent(None, Some("codex"), &["claude"]).unwrap(),
            Choice::Use("claude")
        );
        assert_eq!(
            choose_agent(None, None, &["codex"]).unwrap(),
            Choice::Use("codex")
        );
        assert_eq!(
            choose_agent(None, None, both).unwrap(),
            Choice::Ask(both.to_vec())
        );
        let none = choose_agent(None, None, &[]).unwrap_err().message;
        assert!(none.contains("claude") && none.contains("codex"), "{none}");
    }

    #[test]
    fn enter_takes_the_default_and_anything_unknown_cancels() {
        let o = &["claude", "codex"][..];
        assert_eq!(parse_answer("\n", o), Some("claude"));
        assert_eq!(parse_answer(" codex \n", o), Some("codex"));
        assert_eq!(parse_answer("2", o), Some("codex"));
        assert_eq!(parse_answer("0", o), None);
        assert_eq!(parse_answer("3", o), None);
        assert_eq!(parse_answer("q", o), None);
    }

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

    /// The task still running after the cleanup stop (another actor's
    /// clock, or a stop lost on the connection): `task.start` answers
    /// `already_running` and writes nothing, so the codex id is not recorded,
    /// and the clock is not this launch's to stop.
    #[test]
    fn a_still_running_clock_is_left_alone_and_the_id_is_said_unrecorded() {
        let mut be = Backend::Local(Engine::open_in_memory().unwrap());
        be.call("task.add", &json!({ "title": "t" })).unwrap();
        be.call(
            "task.start",
            &json!({ "ref": 1, "actor": "other", "keep": true }),
        )
        .unwrap();
        let params = json!({ "ref": 1, "actor": "work:codex:1" });
        let why = record_session(&mut be, &params, "x-real");
        assert_eq!(why.as_deref(), Some("the task's clock is still running"));
        let t = be.call("task.get", &json!({ "ref": "1" })).unwrap();
        assert_eq!(
            t["status"], "active",
            "another actor's interval was stopped: {t}"
        );
    }

    #[test]
    fn a_ref_is_digits_or_a_uuid_and_nothing_else() {
        assert!(is_ref("12"));
        assert!(is_ref("01a17cf7-4b13-7377-9a63-a24cd4582286"));
        assert!(!is_ref("login bug"));
        assert!(!is_ref(""));
        assert!(!is_ref("12a"));
    }

    #[test]
    fn codex_gets_the_context_as_one_toml_string_that_survives_quotes_and_newlines() {
        let ctx = "line \"one\"\nback\\slash 'q' \u{7}";
        let args = agent_args("codex", "s", std::path::Path::new("/x"), ctx);
        assert_eq!(args[0], "-c");
        let arg = args[1].to_str().unwrap();
        let value = arg.strip_prefix("developer_instructions=").unwrap();
        let doc: toml_edit::DocumentMut = format!("v = {value}").parse().unwrap();
        assert_eq!(doc["v"].as_str(), Some(ctx));
    }

    /// Cancel at any question writes nothing: leaving the browser, or the
    /// agent question, ends `decide` with the store exactly as it was.
    #[test]
    fn leaving_a_question_writes_nothing() {
        let mut be = Backend::Local(Engine::open_in_memory().unwrap());
        be.call("task.add", &json!({ "title": "t" })).unwrap();
        let count = |be: &mut Backend| {
            be.call("event.list", &json!({ "limit": 500 })).unwrap()["events"]
                .as_array()
                .map_or(0, Vec::len)
        };
        let before = count(&mut be);
        let both = &["claude", "codex"][..];

        // The browser, left.
        let left = decide(
            &mut be,
            None,
            AgentQuestion {
                flag: None,
                remembered: None,
                installed: both,
                interactive: true,
            },
            |_| Ok(None),
            |_| panic!("asked about the agent after the browser was left"),
        );
        assert_eq!(left.unwrap(), None);
        // The agent question, left.
        let left = decide(
            &mut be,
            Some("1".into()),
            AgentQuestion {
                flag: None,
                remembered: None,
                installed: both,
                interactive: true,
            },
            |_| unreachable!(),
            |_| None,
        );
        assert_eq!(left.unwrap(), None);
        let shown = Chosen {
            short_id: 1,
            id: "0197f000-0000-7000-8000-000000000001".into(),
        };
        // Answered: the answer is to be remembered, a flag is not.
        let answered = decide(
            &mut be,
            None,
            AgentQuestion {
                flag: None,
                remembered: None,
                installed: both,
                interactive: true,
            },
            |_| Ok(Some(shown.clone())),
            |o| Some(o[1]),
        );
        assert_eq!(
            answered.unwrap(),
            Some((Target::Shown(shown), "codex", true))
        );
        let flagged = decide(
            &mut be,
            Some("1".into()),
            AgentQuestion {
                flag: Some("claude"),
                remembered: None,
                installed: both,
                interactive: true,
            },
            |_| unreachable!(),
            |_| unreachable!(),
        );
        assert_eq!(
            flagged.unwrap(),
            Some((Target::Ref("1".into()), "claude", false))
        );
        // Off a terminal the question is a refusal, never asked.
        let refused = decide(
            &mut be,
            Some("1".into()),
            AgentQuestion {
                flag: None,
                remembered: None,
                installed: both,
                interactive: false,
            },
            |_| unreachable!(),
            |_| unreachable!(),
        );
        assert!(refused.unwrap_err().message.contains("--agent claude"));

        assert_eq!(count(&mut be), before, "a question wrote to the store");
        let t = be.call("task.get", &json!({ "ref": "1" })).unwrap();
        assert!(
            t["claimed_by"].is_null() && t["active_since"].is_null(),
            "{t}"
        );
    }

    /// Task #72: from the key presses to the launch, with a stub where the
    /// agent would start. The ID on the marked row is the one handed over,
    /// once; Enter in the search, a query that matches nothing and leaving
    /// hand over nothing.
    #[test]
    fn the_chooser_launches_the_id_it_shows_exactly_once_or_nothing() {
        use crate::tui::testing::{Recording, Script};
        use ratatui::crossterm::event::KeyCode::{Down, Enter, Esc};
        let ms = std::time::Duration::from_millis;
        let mut be = Backend::Local(Engine::open_in_memory().unwrap());
        for t in ["ferry fares", "tide tables", "ferry deck", "boarding ramp"] {
            be.call("task.add", &json!({ "title": t })).unwrap();
        }
        let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
        // The keys, and whether a launch is due at the end of them.
        // Each Enter is let go, and the first comes after the one that ran the
        // command has been.
        let scripts = [
            (vec![Enter], true),
            (vec![Down, Down, Enter], true),
            (vec![Down, Enter, Enter], true),
            (vec![Enter, Enter], true),
            (vec![Enter, Esc, Esc], false),
            (vec![Esc], false),
        ];
        for (search, scripts) in [
            ("", [&scripts[0], &scripts[1], &scripts[5]]),
            ("/ferry", [&scripts[2], &scripts[3], &scripts[4]]),
        ] {
            for (keys, due) in scripts {
                let mut app = chooser(&mut be, &ctx).unwrap();
                let mut script = search.chars().fold(Script::new(), Script::ch);
                script = script.up(ms(40), Enter);
                for k in keys {
                    script = script.tap(ms(90), *k);
                }
                let (got, shown) = drive(&mut be, &mut app, script);
                assert_eq!(got.len(), usize::from(*due), "{search} {keys:?}: {got:?}");
                if *due {
                    assert_eq!(got[0], shown, "{search} {keys:?}");
                }
            }
        }
        // Nothing matches: Enter, however often, reaches no launch.
        let mut app = chooser(&mut be, &ctx).unwrap();
        let mut script = "/zzqx".chars().fold(Script::new(), Script::ch);
        for k in [Enter, Enter, Enter] {
            script = script.tap(ms(90), k);
        }
        let (got, _) = drive(&mut be, &mut app, script.ch('q'));
        assert_eq!(got, Vec::<String>::new());

        /// The refs the stub was launched with, and the ID on the marked row
        /// of the screen as it was left.
        fn drive(
            be: &mut Backend,
            app: &mut tui::pick::App,
            mut keys: Script,
        ) -> (Vec<String>, String) {
            let mut term = ratatui::Terminal::new(Recording::new(56, 16)).unwrap();
            let question = AgentQuestion {
                flag: Some("claude"),
                remembered: None,
                installed: &["claude"],
                interactive: true,
            };
            let decided = decide(
                be,
                None,
                question,
                |be| Ok(pick_loop(&mut term, &mut keys, be, app).unwrap()),
                |_| panic!("the flag settles the agent"),
            )
            .unwrap();
            // A launch or a way out acts on the press, before its release.
            assert!(keys.remaining() <= 1, "the chooser closed early");
            let mut launched = Vec::new();
            launch_decided(be, decided, |_, r, _| {
                let Target::Shown(c) = r else {
                    panic!("not the chooser's: {r:?}");
                };
                launched.push(c.short_id.to_string());
                Ok((Value::Null, String::new()))
            })
            .unwrap();
            let mut term =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(56, 16)).unwrap();
            term.draw(|f| tui::pick::render(app, f)).unwrap();
            let buf = term.backend().buffer().clone();
            let shown = (0..16)
                .map(|y| (0..56).map(|x| buf[(x, y)].symbol()).collect::<String>())
                .find_map(|l| l.trim_start().strip_prefix("> #").map(str::to_string))
                .and_then(|l| l.split_whitespace().next().map(str::to_string))
                .unwrap_or_default();
            (launched, shown)
        }
    }

    /// Review of D320: the launch went by short id, so a number that passed to
    /// another task while the chooser was open, or between the choice and the
    /// launch, started an agent on a task the reader never saw.
    #[test]
    fn a_number_that_passed_to_another_task_launches_nothing() {
        use crate::tui::pick_screen::tests::{
            hand_two_to_another_task, text_of, untouched, with_a_successor,
        };
        use crate::tui::testing::{Recording, Script};
        use ratatui::crossterm::event::KeyCode::Enter;
        let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
        let press = || Script::new().key(std::time::Duration::from_secs(2), Enter);
        let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();

        let mut be = with_a_successor();
        let mut app = chooser(&mut be, &ctx).unwrap();
        hand_two_to_another_task(&mut be);
        let end = pick_loop(&mut term, &mut press(), &mut be, &mut app);
        assert!(end.is_err(), "the chooser closed: {end:?}");
        let text = text_of(&app, 80, 24);
        assert!(
            text.contains("#2 no longer exists; nothing launched"),
            "{text}"
        );
        untouched(&mut be);

        let mut be = with_a_successor();
        let mut app = chooser(&mut be, &ctx).unwrap();
        let chosen = pick_loop(&mut term, &mut press(), &mut be, &mut app)
            .unwrap()
            .expect("a choice");
        hand_two_to_another_task(&mut be);
        let e = launch(&mut be, &ctx, &Target::Shown(chosen), "claude").unwrap_err();
        assert_eq!(e.message, "#2 no longer exists; nothing launched");
        untouched(&mut be);
    }

    /// Review of D320: `/ferry` and a held Enter launched an agent on the best
    /// match. However long it is held, and from whichever Enter on, nothing is
    /// launched until it is let go and pressed.
    #[test]
    fn a_held_enter_launches_nothing() {
        use crate::tui::pick_screen::tests::text_of;
        use crate::tui::testing::{Recording, Script};
        use ratatui::crossterm::event::KeyCode::Enter;
        let ms = std::time::Duration::from_millis;
        let mut be = Backend::Local(Engine::open_in_memory().unwrap());
        be.call("task.add", &json!({ "title": "ferry fares" }))
            .unwrap();
        let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
        for query in ["", "/ferry"] {
            // Whether a release follows every repeat, as some terminals make up.
            for made_up in [false, true] {
                for (w, said) in [
                    (80, "Wait a moment, then press enter again to launch #1"),
                    (40, "Wait a moment, then press enter again "),
                ] {
                    let mut keys = query.chars().fold(Script::new(), Script::ch);
                    for n in 0..40 {
                        keys = keys.key(ms(if n == 1 { 500 } else { 33 }), Enter);
                        if made_up {
                            keys = keys.up(ms(0), Enter);
                        }
                    }
                    let mut app = chooser(&mut be, &ctx).unwrap();
                    let mut term = ratatui::Terminal::new(Recording::new(w, 12)).unwrap();
                    let end = pick_loop(&mut term, &mut keys, &mut be, &mut app);
                    assert!(end.is_err(), "{query} {made_up}: launched {end:?}");
                    let text = text_of(&app, w, 12);
                    assert!(text.contains(said), "{text}");
                    let mut again = Script::new().key(ms(1300), Enter);
                    let end = pick_loop(&mut term, &mut again, &mut be, &mut app).unwrap();
                    assert_eq!(end.map(|c| c.short_id), Some(1), "{query} {made_up}");
                }
            }
        }
    }

    /// Round 2 of the review: with Enter still down, `j` and the next Enter
    /// launched. On a terminal that reports releases only letting go counts,
    /// and there the message says so. A release that never came (the window
    /// lost the focus) costs a refusal, not the chooser.
    #[test]
    fn another_key_does_not_free_an_enter_that_is_still_down() {
        use crate::tui::pick_screen::tests::text_of;
        use crate::tui::testing::{Recording, Script};
        use ratatui::crossterm::event::KeyCode::{Char, Enter};
        let ms = std::time::Duration::from_millis;
        let mut be = Backend::Local(Engine::open_in_memory().unwrap());
        for t in ["ferry fares", "ferry deck"] {
            be.call("task.add", &json!({ "title": t })).unwrap();
        }
        let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
        let mut app = chooser(&mut be, &ctx).unwrap();
        let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
        let mut keys = "/ferry"
            .chars()
            .fold(Script::new(), |s, c| s.tap(ms(90), Char(c)))
            .key(ms(90), Enter)
            .tap(ms(90), Char('j'))
            .key(ms(90), Enter);
        let end = pick_loop(&mut term, &mut keys, &mut be, &mut app);
        assert!(end.is_err(), "launched {end:?}");
        let text = text_of(&app, 80, 24);
        let said = "Let go of enter, then press it again to launch #";
        assert!(text.contains(said), "{text}");
        // That release is lost too: the next press after a pause launches.
        let mut again = Script::new().key(ms(1300), Enter);
        let end = pick_loop(&mut term, &mut again, &mut be, &mut app).unwrap();
        assert!(end.is_some());
    }

    /// The chooser offers only what the launch can claim and start: no task
    /// another holder has claimed, and no task whose clock is already running.
    #[test]
    fn the_chooser_offers_only_tasks_the_launch_can_claim() {
        let mut be = Backend::Local(Engine::open_in_memory().unwrap());
        for t in ["claimed", "running", "shell's claim", "free"] {
            be.call("task.add", &json!({ "title": t })).unwrap();
        }
        be.call("task.claim", &json!({ "ref": "1", "actor": "builder-2" }))
            .unwrap();
        be.call("task.start", &json!({ "ref": "2" })).unwrap();
        be.call("task.claim", &json!({ "ref": "3" })).unwrap();
        let listed = work_candidates(&mut be).unwrap();
        let ids: Vec<i64> = listed["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["short_id"].as_i64())
            .collect();
        assert_eq!(ids, [4]);
    }

    #[test]
    fn a_context_without_checks_asks_for_done_and_carries_the_briefs_rulings_section() {
        let opts = DetailOpts {
            time: TimeFormat::Iso,
            now: crate::clock::now(),
        };
        let brief = json!({
            "task": { "short_id": 7, "title": "T", "project": "a", "checks": [] },
            "rulings_section": "Standing rulings for project a.\n- mine: its gist\n",
        });
        let ctx = start_context(&brief, "work:claude:1", &opts);
        assert!(
            ctx.contains("tasqx_modify_task with action: \"add_check\""),
            "{ctx}"
        );
        assert!(ctx.contains("actor: \"work:claude:1\""), "{ctx}");
        assert!(ctx.contains("## Project memory"), "{ctx}");
        assert!(ctx.contains("- mine: its gist"), "{ctx}");

        // No rulings (`null`): no heading.
        let checked = json!({
            "task": { "short_id": 7, "title": "T", "checks": [{ "body": "it works", "state": "open" }] },
            "rulings_section": null,
        });
        let ctx = start_context(&checked, "a", &opts);
        assert!(!ctx.contains("add_check"), "{ctx}");
        assert!(ctx.contains("it works"), "{ctx}");
        assert!(!ctx.contains("Standing rulings"), "{ctx}");
    }
}
