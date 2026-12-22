//! `tasqx work` ended hard (task #253): what the next one removes from the temp
//! folder, what it leaves, and how a person gets the task back. On every
//! platform, with a compiled stand-in for the agent, because how a dead run is
//! told from a live one differs per system.

use crate::common;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(30);

/// A stand-in agent. It says it runs in `$TASQX_RECORD/<task>.started`, goes on
/// until `<task>.stop` is there, a minute at most, and then says whether it can
/// still read its context in `<task>.ended`.
const AGENT_RS: &str = r#"
use std::path::PathBuf;
fn main() {
    let task = std::env::var("TASQX_WORK_TASK").unwrap();
    let dir = PathBuf::from(std::env::var_os("TASQX_RECORD").unwrap());
    let context = std::env::var_os("TASQX_WORK_CONTEXT").unwrap();
    let at = |ext: &str| dir.join(format!("{task}.{ext}"));
    std::fs::write(at("started"), std::fs::read(&context).unwrap()).unwrap();
    for _ in 0..600 {
        if at("stop").exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let read = std::fs::read_to_string(&context).is_ok_and(|t| !t.is_empty());
    std::fs::write(at("ended"), read.to_string()).unwrap();
}
"#;

/// A store with two tasks, a `codex` on `PATH` and a temp folder, all its own.
struct World {
    dir: PathBuf,
    temp: PathBuf,
}

impl World {
    fn new(tag: &str) -> World {
        let dir = common::scratch(&format!("work-{tag}"));
        let world = World {
            temp: dir.join("temp"),
            dir,
        };
        std::fs::create_dir_all(&world.temp).unwrap();
        let bin = world.dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let exe = bin.join(format!("codex{}", std::env::consts::EXE_SUFFIX));
        install(&common::compiled_exe(tag, AGENT_RS), &exe);
        for title in ["first", "second", "third"] {
            world.ok(&["add", title]);
        }
        world
    }

    fn tasqx(&self, args: &[&str]) -> Command {
        let mut c = common::bin(&self.dir, &self.dir.join("tasks.db"));
        c.current_dir(&self.dir)
            .env("PATH", self.dir.join("bin"))
            .env("HOME", self.dir.join("home"))
            .env("USERPROFILE", self.dir.join("home"))
            .env("CODEX_HOME", self.dir.join("codex-home"))
            .env("TASQX_RECORD", &self.dir)
            .env_remove("TASQX_NOW")
            .args(args);
        for temp in ["TMPDIR", "TEMP", "TMP"] {
            c.env(temp, &self.temp);
        }
        c
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.tasqx(args).output().expect("run tasqx");
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    /// `tasqx work <task>`, once its agent runs.
    fn work(&self, task: &str) -> Child {
        let child = self
            .tasqx(&["work", task, "--agent", "codex"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn tasqx work");
        self.wait_for(&format!("{task}.started"));
        child
    }

    /// End the agent on `task`, and answer what it said on its way out.
    fn stop(&self, task: &str) -> String {
        std::fs::write(self.dir.join(format!("{task}.stop")), "").unwrap();
        self.wait_for(&format!("{task}.ended"))
    }

    fn wait_for(&self, name: &str) -> String {
        let at = self.dir.join(name);
        let since = Instant::now();
        loop {
            match std::fs::read_to_string(&at) {
                Ok(text) if !text.is_empty() => return text,
                _ => assert!(since.elapsed() < WAIT, "{name} never came"),
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// A whole `tasqx work` on task 3, from start to end.
    fn work_and_finish(&self) {
        for ext in ["started", "stop", "ended"] {
            let _ = std::fs::remove_file(self.dir.join(format!("3.{ext}")));
        }
        let mut run = self.work("3");
        self.stop("3");
        assert!(run.wait().unwrap().success());
    }

    /// The files in the temp folder, sorted.
    fn left(&self) -> Vec<PathBuf> {
        let mut all: Vec<PathBuf> = std::fs::read_dir(&self.temp)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        all.sort();
        all
    }
}

impl Drop for World {
    /// No agent outlives its test, whatever failed: each is told to stop, and
    /// one that started is waited for.
    fn drop(&mut self) {
        for task in ["1", "2", "3"] {
            let at = |ext: &str| self.dir.join(format!("{task}.{ext}"));
            let _ = std::fs::write(at("stop"), "");
            let since = Instant::now();
            while at("started").exists() && !at("ended").exists() && since.elapsed() < WAIT {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[cfg(windows)]
fn install(program: &[u8], at: &Path) {
    std::fs::write(at, program).unwrap();
}

/// Written by another process: a write handle of this one can be inherited by
/// a child a sibling test starts, and running the file then fails, ETXTBSY.
#[cfg(unix)]
fn install(program: &[u8], at: &Path) {
    let from = at.with_extension("built");
    std::fs::write(&from, program).unwrap();
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&from, mode).unwrap();
    let copied = Command::new("cp").arg(&from).arg(at).status().unwrap();
    assert!(copied.success());
}

/// End only the tasqx process, as Task Manager or `kill -9` does.
fn kill(mut run: Child) {
    run.kill().expect("kill tasqx");
    run.wait().expect("reap tasqx");
}

fn is_session_of(file: &Path, context: &Path) -> bool {
    file == context.with_extension("sessions")
}

#[test]
fn the_next_work_removes_what_a_killed_run_left_and_nothing_of_a_live_one() {
    let w = World::new("killed");
    let mut live = w.work("1");
    let of_live = w.left();
    assert_eq!(
        of_live.len(),
        2,
        "a context and a sessions file: {of_live:?}"
    );
    assert!(is_session_of(&of_live[1], &of_live[0]), "{of_live:?}");
    let mine = w.temp.join("tasqx-run-notes.md");
    std::fs::write(&mine, "not a run's").unwrap();

    kill(w.work("2"));
    // tasqx is gone and its agent works on: the run is not over.
    w.work_and_finish();
    assert_eq!(w.left().len(), 5, "{:?}", w.left());
    assert_eq!(w.stop("2"), "true", "the agent lost its context");

    // The agent is on its way out, so its handle can take a moment to go.
    let since = Instant::now();
    while w.left().len() > 3 && since.elapsed() < WAIT {
        w.work_and_finish();
    }
    let mut expected = of_live.clone();
    expected.push(mine.clone());
    expected.sort();
    assert_eq!(w.left(), expected);

    // The live run ends as if nothing happened.
    assert_eq!(w.stop("1"), "true");
    assert!(live.wait().unwrap().success());
    assert_eq!(w.left(), [mine]);
}

/// The claim of a killed run is not taken back by tasqx, and the documented
/// way out works (docs/wiki/Several-Agents.md).
#[test]
fn a_killed_run_keeps_its_claim_until_a_person_stops_and_releases_it() {
    let w = World::new("killed-claim");
    kill(w.work("1"));
    w.stop("1");
    let task =
        || -> serde_json::Value { serde_json::from_str(&w.ok(&["--json", "show", "1"])).unwrap() };
    assert_eq!(task()["status"], "active");
    assert!(task()["claimed_by"].is_string());
    w.ok(&["stop", "1", "--force-claim"]);
    w.ok(&["release", "1", "--force-claim"]);
    assert_eq!(task()["status"], "pending");
    assert!(task()["claimed_by"].is_null());
}
