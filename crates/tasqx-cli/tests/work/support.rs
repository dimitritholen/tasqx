//! A scratch store with fake agents on its `PATH`, and the shell lines those
//! agents run.

use crate::common;
use serde_json::Value;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

pub(super) struct Store {
    pub(super) dir: PathBuf,
    pub(super) db: PathBuf,
    pub(super) bin: PathBuf,
}

impl Store {
    pub(super) fn new(tag: &str) -> Store {
        let (dir, db) = common::scratch_store(&format!("work-{tag}"));
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).expect("create fake PATH dir");
        Store { dir, db, bin }
    }

    /// The binary on this store, `--no-daemon`, with only the fake agents and
    /// the system's `sh` tools on `PATH`.
    pub(super) fn tasqx(&self) -> Command {
        let mut c = common::bin(&self.dir, &self.db);
        c.env("PATH", format!("{}:/usr/bin:/bin", self.bin.display()))
            .env("HOME", dir_home(&self.dir))
            .env_remove("TASQX_NOW")
            .env_remove("CODEX_HOME");
        c
    }

    pub(super) fn run(&self, args: &[&str]) -> Output {
        self.tasqx().args(args).output().expect("run tasqx")
    }

    pub(super) fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    pub(super) fn task(&self, r: &str) -> Value {
        serde_json::from_str(&self.ok(&["--json", "show", r])).unwrap()
    }

    /// `event.list` through `tasqx api`, the one JSON API.
    pub(super) fn event_list(&self, params: &str) -> String {
        use std::io::Write;
        let mut child = self
            .tasqx()
            .arg("api")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("spawn tasqx api");
        let env = format!(r#"{{"tasqx":"1","id":"t","method":"event.list","params":{params}}}"#);
        child
            .stdin
            .take()
            .unwrap()
            .write_all(env.as_bytes())
            .unwrap();
        String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
    }

    pub(super) fn events(&self) -> usize {
        let v: Value = serde_json::from_str(&self.event_list(r#"{"limit":500}"#)).unwrap();
        v["result"]["events"].as_array().map_or(0, Vec::len)
    }

    /// A fake agent named `name` that records into `<dir>/<name>.*` and exits
    /// with `code`.
    pub(super) fn fake_agent(&self, name: &str, code: i32) {
        self.fake_agent_then(name, code, "");
    }

    /// [`Store::fake_agent`], running `then` (shell) just before it exits.
    pub(super) fn fake_agent_then(&self, name: &str, code: i32, then: &str) {
        let rec = self.dir.join(name);
        let rec = rec.display();
        let tasqx = common::tasqx_exe();
        let script = format!(
            "#!/bin/sh\n\
             for a in \"$@\"; do printf '%s\\n' \"$a\"; done > {rec}.argv\n\
             env | grep '^TASQX_' | sort > {rec}.env\n\
             [ -n \"$TASQX_WORK_CONTEXT\" ] && cat \"$TASQX_WORK_CONTEXT\" > {rec}.context\n\
             [ -n \"$TASQX_WORK_CONTEXT\" ] && ls -l \"$TASQX_WORK_CONTEXT\" | cut -c1-10 > {rec}.mode\n\
             {tasqx} --no-daemon --json show \"$TASQX_WORK_TASK\" > {rec}.during\n\
             {then}\n\
             exit {code}\n"
        );
        let path = self.bin.join(name);
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    pub(super) fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.join(name)).unwrap_or_default()
    }

    pub(super) fn env_of(&self, agent: &str, key: &str) -> String {
        self.read(&format!("{agent}.env"))
            .lines()
            .find_map(|l| l.strip_prefix(&format!("{key}=")).map(str::to_string))
            .unwrap_or_default()
    }

    /// The task seeded every test works on: one check, one standing ruling in
    /// its project.
    pub(super) fn seed(&self) {
        self.ok(&["init", "proj"]);
        self.ok(&["add", "Fix the login redirect", "project:proj"]);
        self.ok(&["check", "add", "1", "the redirect lands on /home"]);
        self.ok(&[
            "memory",
            "add",
            "Never log tokens",
            "Tokens stay out of every log line.",
            "--project",
            "proj",
            "--standing",
        ]);
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A HOME of the test's own, so nothing reaches the real `~/.claude`.
pub(super) fn dir_home(dir: &Path) -> PathBuf {
    dir.join("home")
}

pub(super) fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

pub(super) fn hook_as(s: &Store, agent: &str, env: &[(&str, &str)], stdin: &str) -> Output {
    use std::io::Write;
    let mut c = s.tasqx();
    c.env_remove("TASQX_WORK_TASK")
        .env_remove("TASQX_WORK_SESSION")
        .env_remove("TASQX_WORK_SESSIONS")
        .envs(env.iter().copied())
        .args(["hook", agent])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = c.spawn().expect("spawn tasqx hook");
    // Outside a work session the hook exits without reading its input, so the
    // pipe may be closed before this is written. Any other failure is the
    // test's; how the hook ended is for the caller to judge.
    let written = child.stdin.take().unwrap().write_all(stdin.as_bytes());
    if let Err(e) = written {
        assert_eq!(e.kind(), std::io::ErrorKind::BrokenPipe, "{e}");
    }
    child.wait_with_output().unwrap()
}

pub(super) const SESSION: &str = "0199f0e2-0000-7000-8000-000000000001";

pub(super) fn hook_json(session: &str, event: &str) -> String {
    format!(
        r#"{{"session_id":"{session}","transcript_path":"/tmp/x/{session}.jsonl","hook_event_name":"{event}","cwd":"/tmp"}}"#
    )
}

/// Silent, exit 0, nothing written: what every hook outcome but a fault is.
pub(super) fn assert_silent(s: &Store, out: &Output, before: usize) {
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(out.stdout.is_empty(), "{out:?}");
    assert_eq!(stderr(out), "", "{out:?}");
    assert_eq!(s.events(), before, "a hook wrote to the store");
}

/// A shell line that writes a rollout as codex would: `session_meta` with
/// the id, this directory and the time now, under `$HOME/.codex/sessions`.
pub(super) fn rollout_sh(id: &str) -> String {
    format!(
        "d=\"$HOME/.codex/sessions/2026/10/27\"; mkdir -p \"$d\"; \
         ts=$(perl -MPOSIX -MTime::HiRes=time -e '$t=time; printf \"%s.%03dZ\", strftime(\"%Y-%m-%dT%H:%M:%S\", gmtime $t), ($t-int $t)*1000'); \
         printf '{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"{id}\",\"cwd\":\"%s\",\"timestamp\":\"%s\"}}}}\\n' \"$(pwd -P)\" \"$ts\" > \"$d/rollout-{id}.jsonl\""
    )
}

/// The session ids on the task's start events, in order, with their client.
pub(super) fn start_sessions(s: &Store) -> Vec<(String, String)> {
    let log: Value = serde_json::from_str(&s.event_list(r#"{"ref":"1","limit":500}"#)).unwrap();
    let mut events: Vec<&Value> = log["result"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["op"] == "start")
        .collect();
    events.sort_by_key(|e| e["id"].as_str().map(str::to_string));
    events
        .iter()
        .map(|e| {
            let p = &e["payload"];
            let field = |k: &str| p[k].as_str().unwrap_or("").to_string();
            (field("session_id"), field("client"))
        })
        .collect()
}

pub(super) const CODEX_ID: &str = "01a17f55-9a67-7162-b594-48bd262d962b";

/// A shell line that completes the work task as the agent would, as the
/// claim's holder, output into `<dir>/done.out`.
pub(super) fn done_sh(s: &Store) -> String {
    let tasqx = common::tasqx_exe();
    format!(
        "actor=$({tasqx} --no-daemon --json show 1 | sed -n 's/.*\"claimed_by\": *\"\\([^\"]*\\)\".*/\\1/p'); \
         {tasqx} --no-daemon done \"$TASQX_WORK_TASK\" --holder \"$actor\" > {}/done.out 2>&1",
        s.dir.display()
    )
}
