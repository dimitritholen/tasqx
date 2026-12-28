//! D393: what people type to change one task or several, and what happens.
//!
//! Each line runs on a store of its own with task 1, 2 and 3. A refusal must
//! leave that store alone, and every command that it names is then run too.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::support::{bin, db_path, fresh_config_dir};

/// A line as it is typed, words that its answer must have, and the change it
/// made. After a refusal that is the change by the command the refusal names.
type Typed = (&'static str, &'static str, &'static str);

const DONE_CANCEL: &[Typed] = &[
    ("done 2", "done", "2.status=done"),
    ("done 1 3", "2 tasks", "1.status=done 3.status=done"),
    (
        "done 1,3 '#2'",
        "3 tasks",
        "1.status=done 2.status=done 3.status=done",
    ),
    ("done 3 3", "done", "3.status=done"),
    ("done +2", "done", "2.status=done"),
    ("done ID2 3", "2 tasks", "2.status=done 3.status=done"),
    ("done 3 ID2", "2 tasks", "2.status=done 3.status=done"),
    ("done 3 --force 1", "2 tasks", "1.status=done 3.status=done"),
    (
        "done 3 SHORT2 --force",
        "`tasqx done 3 2 --force`",
        "2.status=done 3.status=done",
    ),
    (
        "done SHORT2 --tool x --total-tokens 5",
        "`tasqx done 2 --tool x --total-tokens 5`",
        "2.status=done",
    ),
    (
        "done 1 3 --total-tokens 5 --tool x --force --holder me",
        "`tasqx done 1 3 --holder me --force`",
        "1.status=done 3.status=done",
    ),
    ("done 1 login", "neither short_id nor UUID", ""),
    ("done login", "neither short_id nor UUID", ""),
    ("done 1 99", "no task with short_id 99", ""),
    ("done project:web -- +x", "`tasqx list project:web +x`", ""),
    ("done 1 project:web", "`tasqx list project:web`", ""),
    (
        "cancel 1 3",
        "2 tasks",
        "1.status=cancelled 3.status=cancelled",
    ),
    (
        "rm 3 SHORT2 --holder 'a b'",
        "`tasqx cancel 3 2 --holder \"a b\"`",
        "2.status=cancelled 3.status=cancelled",
    ),
    ("cancel @working", "`tasqx list @working`", ""),
];

const TAGS: &[Typed] = &[
    ("tag 2 x", "tagged", "2.tags=x"),
    ("tag +2 x", "tagged", "2.tags=x"),
    ("tag 2 3 x y", "2 tasks", "2.tags=x,y 3.tags=old,x,y"),
    ("tag 2,3 +x", "2 tasks", "2.tags=x 3.tags=old,x"),
    ("tag 2 2 x", "tagged", "2.tags=x"),
    ("tag 2 +2026", "tagged", "2.tags=2026"),
    ("tag 2 x 3", "tagged", "2.tags=3,x"),
    ("tag 2 ID3 x", "2 tasks", "2.tags=x 3.tags=old,x"),
    (
        "tag 2 SHORT3 x",
        "`tasqx tag 2 3 x`",
        "2.tags=x 3.tags=old,x",
    ),
    ("tag 2 deadbeef", "tagged", "2.tags=deadbeef"),
    ("tag 2 2026", "`tasqx tag 2 +2026`", "2.tags=2026"),
    ("tag 2 3 2", "`tasqx tag 2 3 +2`", "2.tags=2 3.tags=2,old"),
    ("tag 2,3 4", "`tasqx tag 2 3 +4`", "2.tags=4 3.tags=4,old"),
    ("tag 2 ID3", "name the tag after the last task", ""),
    ("tag project:web x", "`tasqx list project:web`", ""),
    ("untag 1 3 old", "2 tasks", "1.tags= 3.tags="),
    ("untag 1 old 3", "does not have the tag", ""),
    (
        "untag 1 SHORT3 old",
        "`tasqx untag 1 3 old`",
        "1.tags= 3.tags=",
    ),
];

struct Seed {
    dir: PathBuf,
    ids: Vec<String>,
}

fn run(tag: &str, dir: &Path, line: &[String]) -> (bool, String) {
    let out = bin(tag, dir).args(line).output().expect("run tasqx");
    let text = [out.stdout, out.stderr].concat();
    (
        out.status.success(),
        String::from_utf8_lossy(&text).into_owned(),
    )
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
    assert!(run(tag, &dir, &words("tag 1 old")).0);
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

fn check(tag: &'static str, table: &[Typed]) {
    let seed = seed(tag);
    let copy = seed.dir.join("seed.db");
    std::fs::copy(db_path(tag), &copy).expect("copy the store");
    let state = || tasks(&run(tag, &seed.dir, &words("export")).1);
    let before = state();
    for (line, says, changed) in table {
        std::fs::copy(&copy, db_path(tag)).expect("a fresh store");
        let mut typed = line.to_string();
        for (n, id) in (1..).zip(&seed.ids) {
            typed = typed.replace(&format!("ID{n}"), id);
            typed = typed.replace(&format!("SHORT{n}"), &id[..11]);
        }
        let (ok, answer) = run(tag, &seed.dir, &words(&typed));
        assert!(answer.contains(says), "{line}: no {says} in {answer}");
        if !ok {
            assert_eq!(changes(&before, &state()), "", "{line} was refused");
            for named in answer.split('`').filter(|part| part.starts_with("tasqx ")) {
                let (ok, answer) = run(tag, &seed.dir, &words(&named[6..]));
                assert!(ok, "{line} names `{named}`, which says: {answer}");
            }
        }
        assert_eq!(changes(&before, &state()), *changed, "{line}: {answer}");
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
