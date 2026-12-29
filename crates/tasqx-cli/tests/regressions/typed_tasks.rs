//! D393: what people type to change one task or several, and what happens.
//!
//! Each line runs on a store of its own with task 1, 2 and 3. A refusal must
//! leave that store alone, and every command that it names is then run too.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::support::{db_path, fresh_config_dir};
use crate::common::raw_bin;

mod tables;
use tables::{Typed, CHOSEN, DONE_CANCEL, MODIFY, MOVES, TAGS};

struct Seed {
    dir: PathBuf,
    ids: Vec<String>,
}

impl Seed {
    fn with_ids(&self, text: &str) -> String {
        let mut text = text.to_string();
        for (n, id) in (1..).zip(&self.ids) {
            text = text.replace(&format!("ID{n}"), id);
            text = text.replace(&format!("SHORT{n}"), &id[..11]);
        }
        text
    }
}

fn run(tag: &str, dir: &Path, line: &[String]) -> (bool, String) {
    // Without `--no-daemon`: a refusal names no command for a call with it.
    let mut tasqx = raw_bin(dir, &db_path(tag));
    tasqx.env("TASQX_SOCK", dir.join("no-daemon.sock"));
    tasqx.env("TASQX_NOW", "2026-12-28T09:00:00Z");
    let out = tasqx.args(line).output().expect("run tasqx");
    let text = [out.stdout, out.stderr].concat();
    let text = String::from_utf8_lossy(&text).into_owned();
    let said = text.lines().filter(|l| !l.contains("note: no daemon at"));
    let said: Vec<_> = said.collect();
    (out.status.success(), said.join("\n"))
}

/// Three tasks, whose ids do not begin alike as those of one minute do.
fn seed(tag: &str) -> Seed {
    let dir = fresh_config_dir(tag);
    for add in [
        "init web",
        "add Report --priority M --estimate 1h",
        "add Paper",
        "add Bank -t old",
    ] {
        assert!(run(tag, &dir, &words(add)).0, "{add}");
    }
    for change in ["tag 1 old", "modify 1 --tracked 90m"] {
        assert!(run(tag, &dir, &words(change)).0, "{change}");
    }
    let (_, doc) = run(tag, &dir, &words("export"));
    let mut text = doc.clone();
    let mut ids = Vec::new();
    for (i, task) in tasks(&doc).iter().enumerate() {
        let id = task["id"].as_str().expect("an id");
        let apart = format!("{}{}", ["a1a1a1a1", "b2b2b2b2", "c3c3c3c3"][i], &id[8..]);
        text = text.replace(id, &apart);
        ids.push(apart);
    }
    let file = dir.join("seed.json");
    std::fs::write(&file, text).expect("write the seed");
    std::fs::remove_file(db_path(tag)).expect("an empty store");
    let import = ["import".to_string(), file.display().to_string()];
    let (ok, said) = run(tag, &dir, &import);
    assert!(ok, "{said}");
    Seed { dir, ids }
}

fn tasks(doc: &str) -> Vec<Value> {
    let doc: Value = serde_json::from_str(doc).expect("an export");
    let mut tasks = doc["tasks"].as_array().expect("tasks").clone();
    tasks.sort_by_key(|t| t["short_id"].as_i64());
    tasks
}

/// `line` as a shell splits it.
fn words(line: &str) -> Vec<String> {
    let (mut words, mut word, mut quote) = (Vec::new(), None::<String>, None);
    for c in line.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (None, ' ') => words.extend(word.take()),
            (_, c) => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    words
}

/// What differs in `after`: `2.tags=x 3.status=done`.
fn changes(before: &[Value], after: &[Value]) -> String {
    let text = |v: &Value| match v {
        Value::Array(all) => {
            let mut all: Vec<_> = all.iter().filter_map(Value::as_str).collect();
            all.sort_unstable();
            all.join(",")
        }
        Value::Null => "none".to_string(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    let mut out = Vec::new();
    for (was, is) in before.iter().zip(after) {
        for field in [
            "title",
            "status",
            "priority",
            "due",
            "tags",
            "tracked_seconds",
        ] {
            if was[field] != is[field] {
                out.push(format!("{}.{field}={}", is["short_id"], text(&is[field])));
            }
        }
    }
    out.join(" ")
}

/// Run what a refusal names. Where that asks, the answer is yes.
fn run_named(tag: &str, dir: &Path, line: &str) -> (bool, String) {
    let (ok, answer) = run(tag, dir, &words(line));
    match answer.contains("add --yes") {
        true => run(tag, dir, &words(&format!("{line} --yes"))),
        false => (ok, answer),
    }
}

fn check(tag: &'static str, table: &[Typed]) {
    check_after(tag, &[], table);
}

/// Run `table`, each line on a store where the lines of `first` have run.
fn check_after(tag: &'static str, first: &[&str], table: &[Typed]) {
    let seed = seed(tag);
    for line in first {
        assert!(run(tag, &seed.dir, &words(line)).0, "{line}");
    }
    let copy = seed.dir.join("seed.db");
    std::fs::copy(db_path(tag), &copy).expect("copy the store");
    let state = || tasks(&run(tag, &seed.dir, &words("export")).1);
    let before = state();
    for (line, says, changed) in table {
        std::fs::copy(&copy, db_path(tag)).expect("a fresh store");
        let (typed, changed) = (seed.with_ids(line), seed.with_ids(changed));
        let (ok, answer) = run(tag, &seed.dir, &words(&typed));
        assert!(answer.contains(says), "{line}: no {says} in {answer}");
        if !ok {
            assert_eq!(changes(&before, &state()), "", "{line} was refused");
            let names_one = |text: &str| text.contains("`tasqx ");
            assert_eq!(names_one(says), names_one(&answer), "{line}: {answer}");
            for named in answer.split('`').filter(|part| part.starts_with("tasqx ")) {
                let (ok, answer) = run_named(tag, &seed.dir, &named[6..]);
                assert!(ok, "{line} names `{named}`, which says: {answer}");
            }
        }
        assert_eq!(changes(&before, &state()), changed, "{line}: {answer}");
    }
}

#[test]
fn what_people_type_to_close_tasks() {
    check("typed-close", DONE_CANCEL);
}

#[test]
fn what_people_type_to_tag_tasks() {
    check("typed-tags", TAGS);
}

#[test]
fn what_people_type_to_modify_tasks() {
    check("typed-modify", MODIFY);
}

#[test]
fn what_people_type_to_choose_tasks() {
    check("typed-chosen", CHOSEN);
}

/// `+2` in brackets is the tag, also when there is a task 2.
#[test]
fn a_tag_of_digits_in_a_filter_is_no_task() {
    let tag = "typed-digits";
    let dir = seed(tag).dir;
    let state = || tasks(&run(tag, &dir, &words("export")).1);
    let before = state();
    assert!(run(tag, &dir, &words("tag 1 +2")).0);
    let (ok, said) = run(tag, &dir, &words("done '(+2)' --yes"));
    assert!(ok, "{said}");
    assert_eq!(changes(&before, &state()), "1.status=done 1.tags=2,old");
}

#[test]
fn what_people_type_to_move_due_dates() {
    let due = ["modify 1 --due 2027-01-31", "modify 3 --due 2027-01-05"];
    check_after("typed-moves", &due, MOVES);
}

/// More tasks than a list has by itself, and one of them is closed.
#[test]
fn a_range_reaches_every_task_in_it() {
    let tag = "typed-many";
    let dir = seed(tag).dir;
    let mut doc: Value = serde_json::from_str(&run(tag, &dir, &words("export")).1).expect("json");
    let one = tasks(&doc.to_string())[1].clone();
    for n in 4..=230 {
        let mut task = one.clone();
        let id = one["id"].as_str().expect("an id");
        task["id"] = format!("{}{n:04}", &id[..id.len() - 4]).into();
        task["short_id"] = n.into();
        doc["tasks"].as_array_mut().expect("tasks").push(task);
    }
    std::fs::write(dir.join("seed.json"), doc.to_string()).expect("write the seed");
    std::fs::remove_file(db_path(tag)).expect("an empty store");
    let import = [
        "import".to_string(),
        dir.join("seed.json").display().to_string(),
    ];
    let (ok, said) = run(tag, &dir, &import);
    assert!(ok, "{said}");
    assert!(run(tag, &dir, &words("done 7")).0);
    let (ok, said) = run(tag, &dir, &words("cancel 5-228 --yes"));
    assert!(ok && said.contains("223 tasks"), "{said}");
    let (_, after) = run(tag, &dir, &words("export"));
    let cancelled = |t: &&Value| t["status"] == "cancelled";
    assert_eq!(tasks(&after).iter().filter(cancelled).count(), 223);
}
