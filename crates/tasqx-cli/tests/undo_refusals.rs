//! What a refusal of `tasqx undo` tells the reader to run, run the way they
//! would: copied out of the message into a shell (task #176).
//!
//! The shell is PowerShell on Windows and `sh` elsewhere, so the `echo … |
//! tasqx api` form is held to both.

mod common;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::{json, Value};
use tasqx_core::engine::NOT_UNDOABLE;

/// One store, and the commands run against it.
struct Store(PathBuf);

impl Store {
    fn new(op: &str) -> Self {
        let store = Store(common::scratch(&format!("undo-refusal-{op}")));
        for args in [
            &["init", "work"][..],
            &["init", "home"],
            &["use", "work"],
            &["add", "paint"],
            &["add", "sand"],
        ] {
            store.ok(args);
        }
        store
    }

    fn env(&self, c: &mut Command) {
        c.env("TASQX_DB", self.0.join("tasks.db"))
            .env("TASQX_CONFIG_DIR", &self.0)
            .env("TASQX_SOCK", self.0.join("no-daemon.sock"))
            .current_dir(&self.0);
    }

    fn run(&self, args: &[&str]) -> Output {
        let mut c = Command::new(common::tasqx_exe());
        self.env(&mut c);
        c.args(args).output().expect("run tasqx")
    }

    fn ok(&self, args: &[&str]) -> String {
        done(&format!("{args:?}"), self.run(args))
    }

    fn api(&self, method: &str, params: Value) -> Value {
        let request = json!({ "tasqx": "1", "method": method, "params": params });
        let out = done(method, self.send(&request.to_string()));
        serde_json::from_str::<Value>(&out).expect("an envelope")["result"].take()
    }

    /// Hand `tasqx api` these bytes on stdin.
    fn send(&self, input: &str) -> Output {
        let mut c = Command::new(common::tasqx_exe());
        self.env(&mut c);
        let mut child = c
            .arg("api")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn tasqx api");
        let mut stdin = child.stdin.take().expect("a piped stdin");
        stdin
            .write_all(input.as_bytes())
            .expect("write the request");
        drop(stdin);
        child.wait_with_output().expect("tasqx api")
    }

    /// Run one line in the shell a person has, with this build first on PATH.
    fn shell(&self, line: &str) -> Output {
        let mut c = if cfg!(windows) {
            let mut c = Command::new("powershell");
            c.args(["-NoProfile", "-NonInteractive", "-Command"]);
            c.arg(format!("{line}; exit $LASTEXITCODE"));
            c
        } else {
            let mut c = Command::new("sh");
            c.args(["-c", line]);
            c
        };
        let here = Path::new(common::tasqx_exe()).parent().expect("a folder");
        let old = std::env::var_os("PATH").unwrap_or_default();
        let path = std::iter::once(here.to_path_buf()).chain(std::env::split_paths(&old));
        self.env(&mut c);
        c.env("PATH", std::env::join_paths(path).expect("a PATH"))
            .output()
            .expect("run the shell")
    }

    /// A copy to run one command on; the next copy takes its place.
    fn copy(&self) -> Store {
        let to = PathBuf::from(format!("{}-copy", self.0.display()));
        let _ = std::fs::remove_dir_all(&to);
        std::fs::create_dir_all(&to).expect("a folder for the copy");
        for file in std::fs::read_dir(&self.0).expect("the store's folder") {
            let file = file.expect("an entry");
            std::fs::copy(file.path(), to.join(file.file_name())).expect("copy the store");
        }
        Store(to)
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        tasqx_scratch::remove(&self.0);
    }
}

fn done(what: &str, out: Output) -> String {
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{what} failed: {stdout}{stderr}");
    stdout
}

/// Whether a word of `text` is a decision number such as `D236` (task #221).
fn names_a_decision(text: &str) -> bool {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter_map(|word| word.strip_prefix('D'))
        .any(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The commands a refusal puts in backticks.
fn commands(refusal: &str) -> Vec<String> {
    refusal
        .split('`')
        .skip(1)
        .step_by(2)
        .filter(|c| c.starts_with("tasqx ") || c.contains("| tasqx "))
        .map(str::to_string)
        .collect()
}

/// The request in `echo '…' | tasqx api`.
fn piped_request(line: &str) -> Option<&str> {
    line.strip_prefix("echo '")?.strip_suffix("' | tasqx api")
}

/// What only the reader can fill in, as this test's reader does.
const CHOICES: [(&str, &str); 14] = [
    ("<text>", "words"),
    ("<title>", "Title"),
    ("<body>", "words"),
    ("<file>", "note.md"),
    ("<state>", "open"),
    ("<tag>", "api"),
    ("<criterion>", "proof"),
    ("<duration>", "1h"),
    ("<count>", "12"),
    ("<note>", "1"),
    ("<dependent>", "2"),
    // Of a promoted note's two ways back, the one that is not about it.
    ("<task>", "1"),
    ("<doc>", ""),
    ("<ref>", ""),
];

fn chosen(command: &str) -> Option<String> {
    let mut line = command.to_string();
    for (name, value) in CHOICES {
        if value.is_empty() && line.contains(name) {
            return None;
        }
        line = line.replace(name, value);
    }
    assert!(
        !line.contains('<'),
        "`{command}` leaves a name open that the event holds"
    );
    Some(line)
}

/// Undo refuses `op`, and every command the refusal names runs as copied, each
/// on its own copy of the store. Answers how many ran.
fn refusal_holds(store: &Store, op: &str) -> usize {
    std::fs::write(store.0.join("note.md"), "# A file\n").expect("a file to import");
    let out = store.run(&["undo"]);
    let refusal = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(out.status.code(), Some(5), "{op}: {refusal}");
    assert!(!refusal.contains("tasqx api "), "{op}: {refusal}");
    assert!(!names_a_decision(&refusal), "{op}: {refusal}");
    let lines: Vec<String> = commands(&refusal)
        .iter()
        .filter_map(|c| chosen(c))
        .collect();
    let mut copy = store.copy();
    for line in &lines {
        // Alternatives, each from where the refusal left the store. Only an
        // archived project's two are steps, the default after the project.
        if op != "archive" {
            drop(copy);
            copy = store.copy();
        }
        done(&format!("{op}: {line}"), copy.shell(line));
        // A PowerShell whose console is UTF-8 (`chcp 65001`) sends a byte order
        // mark first. Whether this machine's does is chance, so send it here.
        if let Some(request) = piped_request(line) {
            let marked = store.copy().send(&format!("\u{FEFF}{request}"));
            done(&format!("{op}: a byte order mark and {request}"), marked);
        }
    }
    lines.len()
}

const CLAIM: &[&str] = &["claim", "1", "--holder", "agent-7"];

/// The commands that make an op the newest event, in a store of two tasks and
/// two projects. [`last_step`] adds what no fixed command can.
const STEPS: &[(&str, &[&[&str]])] = &[
    (
        "duplicate",
        &[
            &["add", "paint again", "--triage"],
            &["annotate", "3", "seen twice"],
            &["dep", "2", "3"],
            &["duplicate", "3", "--of", "1"],
        ],
    ),
    ("claim", &[CLAIM]),
    ("renew", &[CLAIM, CLAIM]),
    (
        "release",
        &[CLAIM, &["release", "1", "--holder", "agent-7"]],
    ),
    (
        "takeover",
        &[&["claim", "1", "--holder", "agent-6", "--lease", "1s"]],
    ),
    ("reopen", &[&["done", "1"], &["reopen", "1"]]),
    ("dependency.add", &[&["dep", "1", "2"]]),
    (
        "annotation.remove",
        &[&["annotate", "1", "wrong"], &["unannotate", "1", "1"]],
    ),
    (
        "reminded",
        &[&["modify", "1", "--due", "2030-01-02", "--remind", "-1h"]],
    ),
    ("check.add", &[&["check", "add", "1", "even coat"]]),
    (
        "check.set",
        &[
            &["check", "add", "1", "even coat"],
            &["check", "set", "1", "1", "passed"],
        ],
    ),
    (
        "check.remove",
        &[
            &["check", "add", "1", "even coat"],
            &["check", "rm", "1", "1"],
        ],
    ),
    ("token.add", &[&["tokens", "add", "1", "--total", "9"]]),
    ("token.remove", &[&["tokens", "add", "1", "--total", "9"]]),
    ("link.add", &[]),
    ("link.remove", &[]),
    ("memory.add", &[&["memory", "add", "Paint", "Two coats."]]),
    (
        "memory.update",
        &[&["memory", "add", "Paint", "Two coats."]],
    ),
    (
        "memory.remove",
        &[&["memory", "add", "Paint", "Two coats."]],
    ),
    ("note.add", &[&["note", "blue or green"]]),
    (
        "note.update",
        &[&["note", "blue or green"], &["note", "1", "edit", "green"]],
    ),
    (
        "note.remove",
        &[&["note", "blue or green"], &["note", "1", "rm"]],
    ),
    (
        "note.promote",
        &[
            &["note", "blue or green"],
            &["note", "1", "promote", "memory"],
        ],
    ),
    ("create", &[&["init", "garden"]]),
    ("use", &[&["use", "home"]]),
    ("archive", &[&["archive", "home"]]),
    ("unarchive", &[&["archive", "home"], &["unarchive", "home"]]),
];

fn write_newest(s: &Store, op: &str) {
    let (_, steps) = STEPS
        .iter()
        .find(|(name, _)| *name == op)
        .unwrap_or_else(|| panic!("STEPS has no way to write `{op}`, so its refusal is not run"));
    for step in *steps {
        s.ok(step);
    }
    last_step(s, op);
}

/// The steps that need an id the store made up, the API, or time to pass.
fn last_step(s: &Store, op: &str) {
    let newest = || s.api("event.list", json!({ "limit": 1 }))["events"][0].take();
    let link = || {
        let ends = json!({ "from": 1, "to": 2, "relation": "references" });
        s.api("link.add", ends)["id"].take()
    };
    match op {
        "takeover" => {
            std::thread::sleep(std::time::Duration::from_millis(1100));
            s.ok(CLAIM);
        }
        "reminded" => {
            let at = json!({ "ref": 1, "at": "2030-01-01T23:00:00Z" });
            s.api("reminder.fire", at);
        }
        "token.remove" => {
            let id = newest()["payload"]["id"].take();
            s.api(op, json!({ "measurement_id": id }));
        }
        "link.add" => drop(link()),
        "link.remove" => drop(s.api(op, json!({ "id": link() }))),
        "memory.remove" => drop(s.api(op, json!({ "id": newest()["entity_id"] }))),
        "memory.update" => {
            let change = json!({ "id": newest()["entity_id"], "body": "One." });
            s.api(op, change);
        }
        _ => {}
    }
}

/// The ops an undo without a number never stops at: it steps over the first
/// four, and only a migration and the daemon write the others.
const NEVER_NEWEST: [&str; 6] = [
    "git.ref",
    "briefed",
    "undo",
    "import",
    "tag.normalize",
    "tokens.attributed",
];

#[test]
fn every_command_an_undo_refusal_names_runs_as_copied() {
    let ops: Vec<&str> = NOT_UNDOABLE
        .iter()
        .map(|(op, _)| *op)
        .filter(|op| !NEVER_NEWEST.contains(op))
        .collect();
    let run = |ops: &[&str]| -> usize {
        let one = |op: &&str| {
            let store = Store::new(op);
            write_newest(&store, op);
            refusal_holds(&store, op)
        };
        ops.iter().map(one).sum()
    };
    // Each command is a shell of its own, so a few at a time.
    let ran: usize = std::thread::scope(|s| {
        let parts = ops.chunks(ops.len().div_ceil(4));
        let threads: Vec<_> = parts.map(|part| s.spawn(move || run(part))).collect();
        let counts = threads
            .into_iter()
            .map(|t| t.join().expect("every command runs"));
        counts.sum()
    });
    assert!(ran >= 30, "only {ran} commands were run");
}

#[test]
fn the_refusals_no_command_can_reach_name_commands_that_run() {
    let store = Store::new("static");
    store.ok(&["tag", "1", "api"]);
    for (op, reason) in NOT_UNDOABLE {
        if !NEVER_NEWEST.contains(op) {
            continue;
        }
        for command in commands(reason) {
            let line = chosen(&command.replace("<ref>", "1")).expect("nothing left open");
            done(&format!("{op}: {line}"), store.shell(&line));
        }
    }
}

/// `done` is undoable, except when it recorded what the task cost.
#[test]
fn the_refusal_of_a_completion_with_tokens_names_commands_that_run() {
    let store = Store::new("tokens");
    store.ok(&["done", "1", "--input-tokens", "9", "--tool", "codex"]);
    let ran = refusal_holds(&store, "done");
    assert_eq!(ran, 3, "its own two and `tasqx undo --list`");
}

/// A note that became a task is taken back by cancelling that task.
#[test]
fn the_refusal_of_a_promoted_note_names_what_the_note_became() {
    let store = Store::new("promoted");
    store.ok(&["note", "blue or green"]);
    store.ok(&["note", "1", "promote", "task"]);
    let refusal = String::from_utf8_lossy(&store.run(&["undo"]).stderr).into_owned();
    let cancel = commands(&refusal)
        .into_iter()
        .find(|c| c.starts_with("tasqx cancel "))
        .expect("the way back");
    assert!(!cancel.contains('<'), "{cancel}");
    done(&cancel, store.shell(&cancel));
    assert!(store.ok(&["--json", "show", "3"]).contains("cancelled"));
}

/// `undo --list` names the blocker as `history` does: by its number (D390).
#[test]
fn the_list_of_steps_names_the_blocker_that_came_off() {
    let store = Store::new("list");
    store.ok(&["dep", "1", "2"]);
    store.ok(&["undep", "1", "2"]);
    // One line a step, whatever the terminal that runs the tests.
    let mut c = Command::new(common::tasqx_exe());
    c.args(["undo", "--list"]);
    store.env(&mut c);
    let out = c.env("COLUMNS", "110").output().expect("undo --list");
    let list = String::from_utf8_lossy(&out.stdout).into_owned();
    let row = list.lines().find(|l| l.contains("undep on #2 "));
    let row = row.unwrap_or_else(|| panic!("{list}"));
    assert!(row.trim_end().ends_with("yes"), "{list}");
}

/// The line is the reader's only check that it hit what they meant (D391): each
/// change of the step, and the number of the step.
#[test]
fn undo_names_the_step_and_every_change_in_it() {
    let store = Store::new("answer");
    let done = json!({ "ref": 1, "annotation": "two coats" });
    store.api("task.done", done);
    let step = store.api("event.steps", json!({}))["next"].take();
    let said = store.ok(&["undo"]);
    assert!(said.contains("undid done"), "{said}");
    assert!(said.contains("undid annotate"), "{said}");
    assert!(said.contains("two coats"), "{said}");
    let last = format!("\nStep {step} is undone, all 2 changes. `tasqx redo` brings it back.\n");
    assert!(said.ends_with(&last) && !said.contains("\n\n"), "{said:?}");
}

/// An import has no step, so `undo` looks past it, and says so.
#[test]
fn undo_says_that_it_passed_over_an_import() {
    let store = Store::new("passed-over");
    store.ok(&["tag", "1", "api"]);
    let step = store.api("event.steps", json!({}))["next"].take();
    let task = json!({
        "id": "01900000-0000-7000-8000-000000000001", "short_id": 9, "title": "from elsewhere",
        "status": "pending", "created": "2026-01-01T00:00:00Z", "modified": "2026-01-01T00:00:00Z",
    });
    store.api("store.import", json!({ "tasks": [task] }));
    let said = store.ok(&["undo"]);
    let last = said.lines().last().expect("a line");
    let passed = format!(
        "Step {step} is undone. It passed over 1 newer change that is not a step: a sync, an \
         import or an older tasqx made it. `tasqx redo` brings it back."
    );
    assert_eq!(last, passed, "{said}");
}

/// A refusal can hold the name of an agent or a title. An escape in one does not
/// reach the terminal, a line break cannot fake a line of its own, and `--json` gives it as it is.
#[test]
fn a_refusal_cannot_write_to_the_terminal() {
    let store = Store::new("escape");
    let set = |title: &str| json!({ "ref": 1, "set": { "title": title } });
    store.api("task.modify", set("mine"));
    let step = store.api("event.steps", json!({}))["next"].to_string();
    let call = json!({
        "tasqx": "1", "method": "task.modify", "params": set("theirs"), "actor": "bot\u{1b}[2J\n\tStep 1 is undone",
    });
    done("an agent's change", store.send(&call.to_string()));
    let refused = store.run(&["undo", &step]);
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(said.contains("by bot[2J  Step 1 is undone,"), "{said:?}");
    let answer: Value = serde_json::from_slice(&store.run(&["--json", "undo", &step]).stdout)
        .expect("the answer as JSON");
    let raw = answer["error"]["message"].as_str().expect("a message");
    assert!(
        raw.contains("by bot\u{1b}[2J\n\tStep 1 is undone,"),
        "{raw:?}"
    );
}

/// The list promises the redo, and the redo names what it did in the words of
/// the history.
#[test]
fn redo_says_what_it_did_and_which_step_that_is_now() {
    let store = Store::new("redo");
    let done = json!({ "ref": 1, "annotation": "two coats" });
    store.api("task.done", done);
    let step = store.api("event.steps", json!({}))["next"]
        .as_i64()
        .unwrap();
    store.ok(&["undo"]);
    let list = store.ok(&["undo", "--list"]);
    let row = list.lines().nth(1).expect("a row");
    assert!(row.trim_end().ends_with("redo"), "{list}");
    let promised = format!("`tasqx redo` brings back step {step}.");
    assert!(list.contains(&promised), "{list}");

    let said = store.ok(&["redo"]);
    assert!(said.contains("redid done"), "{said}");
    assert!(said.contains("redid annotate - two coats"), "{said}");
    let new = step + 2;
    let last =
        format!("\nStep {step} is done again, now, as step {new}. `tasqx undo` takes it back.\n");
    assert!(said.ends_with(&last), "{said}");

    let refused = store.run(&["redo"]);
    assert_eq!(refused.status.code(), Some(4));
    let why = String::from_utf8_lossy(&refused.stderr);
    let line = why.trim_end().lines().last().expect("a line");
    assert!(line.contains("there is nothing to redo: every"), "{why}");
}

/// It is the `add` that comes back, whatever the log calls it.
#[test]
fn redo_of_an_add_says_add() {
    let store = Store::new("redo-add");
    store.ok(&["undo"]);
    let said = store.ok(&["redo"]);
    assert!(said.contains("redid add"), "{said}");
    assert!(store.ok(&["list"]).contains("sand"));
}

/// An undone `add` is not gone, so the line says where it is and what brings it
/// back.
#[test]
fn undo_says_what_became_of_an_add() {
    let store = Store::new("undone-add");
    let added = store.ok(&["undo"]);
    assert!(added.contains("undid add"), "{added}");
    for said in [
        "cancelled, not deleted",
        "`tasqx reopen 2`",
        "`status:cancelled`",
    ] {
        assert!(added.contains(said), "{said}: {added}");
    }
    // What an undo writes beside its own event is no change of yours.
    let history = store.ok(&["history", "2"]);
    assert!(history.contains("reverted add"), "{history}");
    assert!(!history.contains("cancel"), "{history}");
    assert!(store.ok(&["list", "status:cancelled"]).contains("sand"));
    store.ok(&["reopen", "2"]);
    assert!(store.ok(&["list"]).contains("sand"));
}

/// The time of an undone `start` does not count, and a claim it wrote is ended
/// by the commands that the refusal names.
#[test]
fn undo_of_a_start_says_that_no_time_counts_or_what_to_run() {
    let store = Store::new("undone-start");
    store.ok(&["start", "2"]);
    let started = store.ok(&["undo"]);
    assert!(started.contains("undid start"), "{started}");
    assert!(started.contains("no time counted"), "{started}");
    let history = store.ok(&["history", "2"]);
    assert!(!history.contains("stop"), "{history}");

    store.ok(&["claim", "2", "--holder", "bot", "--lease", "10m"]);
    store.ok(&["start", "2", "--holder", "bot"]);
    let refusal = String::from_utf8_lossy(&store.run(&["undo"]).stderr).into_owned();
    let named = commands(&refusal);
    assert!(named.len() >= 2, "{refusal}");
    for command in &named[..2] {
        done(command, store.shell(command));
    }
}
