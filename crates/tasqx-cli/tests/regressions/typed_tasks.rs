//! D393: what people type to change one task or several, and what happens.
//!
//! Each line runs on a store of its own with task 1, 2 and 3. A refusal must
//! leave that store alone, and every command that it names is then run too.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::support::{db_path, fresh_config_dir};
use crate::common::raw_bin;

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
        "beginning of the id of task #2",
        "",
    ),
    ("done SHORT2 --tool x", "beginning of the id of task #2", ""),
    ("done 1,ID3", "2 tasks", "1.status=done 3.status=done"),
    ("done 1 x ID3", "is the id of task #3", ""),
    (
        "done 1 3 --total-tokens 5 --tool x --force --holder me",
        "`tasqx done 1 3 --holder me --force`",
        "1.status=done 3.status=done",
    ),
    (
        "done 1 3 --tool x --holder @team",
        "or all without them",
        "",
    ),
    (
        "done 1 3 --tool x --holder \"O'Brien$5\"",
        "or all without them",
        "",
    ),
    ("done 1 ID3 --tool x", "or all without them", ""),
    ("done --tool x -- 1 3", "or all without them", ""),
    ("--no-daemon done 1 3 --tool x", "or all without them", ""),
    ("done 1 login", "`login` is not the number of a task", ""),
    ("done bank", "write `title:` before it", ""),
    ("done 1 99", "no task with short_id 99", ""),
    ("done project:web +x", "no task to change", ""),
    ("done 1 project:web", "not with both", ""),
    (
        "cancel 1 3",
        "2 tasks",
        "1.status=cancelled 3.status=cancelled",
    ),
    ("rm 3 c3c3c3c3", "beginning of the id of task #3", ""),
    ("cancel @working", "would change 3 tasks", ""),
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
    ("tag 2 SHORT3 x", "beginning of the id of task #3", ""),
    ("tag 2 x c3c3c3c3", "beginning of the id of task #3", ""),
    ("tag 2 +x ID3", "is the id of task #3", ""),
    ("tag 2 3,SHORT1 x", "beginning of the id of task #1", ""),
    ("tag 2 c3-c3-c3-c3", "tagged", "2.tags=c3-c3-c3-c3"),
    ("tag 2 deadbeef", "tagged", "2.tags=deadbeef"),
    ("tag 2 2026", "`tasqx tag 2 +2026`", "2.tags=2026"),
    ("tag 2 3 2", "`tasqx tag 2 3 +2`", "2.tags=2 3.tags=2,old"),
    ("tag 2,3 4", "`tasqx tag 2 3 +4`", "2.tags=4 3.tags=4,old"),
    ("tag 2 ID3", "name the tag after them", ""),
    ("tag 2 007", "`tasqx tag 2 +007`", "2.tags=007"),
    ("tag 2 -- 007", "A tag of digits needs its plus", ""),
    ("tag +old +new", "the filter first, and then `--tag`", ""),
    (
        "tag +old x",
        "`tasqx modify +old --tag x`",
        "1.tags=old,x 3.tags=old,x",
    ),
    ("untag 1 3 old", "2 tasks", "1.tags= 3.tags="),
    ("untag 1 old 3", "does not have the tag", ""),
    ("untag 1 old SHORT3", "beginning of the id of task #3", ""),
];

const MODIFY: &[Typed] = &[
    ("modify -pH 2", "modified", "2.priority=H"),
    ("modify 2 --priority L", "modified", "2.priority=L"),
    (
        "modify 2 3 --priority L",
        "2 tasks",
        "2.priority=L 3.priority=L",
    ),
    (
        "modify 2,3 --priority L",
        "2 tasks",
        "2.priority=L 3.priority=L",
    ),
    (
        "modify --priority L 2 3",
        "2 tasks",
        "2.priority=L 3.priority=L",
    ),
    (
        "modify +2 ID3 --priority L",
        "2 tasks",
        "2.priority=L 3.priority=L",
    ),
    ("modify 2 2 --priority L", "modified", "2.priority=L"),
    (
        "modify 2 --priority L 3",
        "`tasqx modify 2 3 --priority L`",
        "2.priority=L 3.priority=L",
    ),
    (
        "modify 2 --priority L 2",
        "`tasqx modify 2 --priority L`",
        "2.priority=L",
    ),
    (
        "modify 2 SHORT3 --priority L",
        "beginning of the id of task #3",
        "",
    ),
    (
        "modify 2 +urgent SHORT3",
        "beginning of the id of task #3",
        "",
    ),
    ("modify 2 +urgent ID3", "is the id of task #3", ""),
    (
        "modify 2 apples c3c3c3c3",
        "beginning of the id of task #3",
        "",
    ),
    (
        "modify 2 apples,SHORT3",
        "beginning of the id of task #3",
        "",
    ),
    (
        "modify 2,ID3 --priority L",
        "2 tasks",
        "2.priority=L 3.priority=L",
    ),
    ("modify 2 c3-c3-c3-c3", "modified", "2.title=c3-c3-c3-c3"),
    (
        "modify 2 SHORT3 apples",
        "beginning of the id of task #3",
        "",
    ),
    (
        "modify 2 'SHORT3 apples'",
        "modified",
        "2.title=SHORT3 apples",
    ),
    ("modify SHORT2 apples", "beginning of the id of task #2", ""),
    ("modify 2 deadbeef", "modified", "2.title=deadbeef"),
    (
        "modify 2 --priority L apples",
        "modified",
        "2.title=apples 2.priority=L",
    ),
    (
        "modify 2 3 apples",
        "`tasqx modify 2 \"3 apples\"`",
        "2.title=3 apples",
    ),
    (
        "modify 2 2 apples",
        "`tasqx modify 2 \"2 apples\"`",
        "2.title=2 apples",
    ),
    (
        "modify 2,3 apples",
        "`tasqx modify 2 \"3 apples\"`",
        "2.title=3 apples",
    ),
    (
        "modify 2 3 apples !high --holder me",
        "`tasqx modify 2 \"3 apples\" --priority H --holder me`",
        "2.title=3 apples 2.priority=H",
    ),
    ("modify 2 '3 apples'", "modified", "2.title=3 apples"),
    ("modify 2 '3 4'", "without quotes", ""),
    (
        "modify 2 3 +x !low",
        "`tasqx modify 2 3 --priority L --tag x`",
        "2.priority=L 2.tags=x 3.priority=L 3.tags=old,x",
    ),
    (
        "modify 2 2 --expected-rev 99 --priority L",
        "re-read with `tasqx show 2 --json`",
        "",
    ),
    (
        "modify 2 3 --expected-rev 4",
        "nothing is left to change",
        "",
    ),
    ("modify 2 3 '\\+api'", "goes in double quotes", ""),
    (
        "modify 2 3 apples --holder @team",
        "goes in double quotes",
        "",
    ),
    (
        "modify 2 3 apples --holder \"O'Brien$5\"",
        "goes in double quotes",
        "",
    ),
    ("modify 2 3 -- --force", "goes in double quotes", ""),
    ("modify 2 3 -- --clear=due", "goes in double quotes", ""),
    ("--no-daemon modify 2 3 apples", "goes in double quotes", ""),
    (
        "modify 2 3 +x --remind=-1h",
        "the change is made with flags",
        "",
    ),
    (
        "modify 2 3 --expected-rev 4 --holder me --force-claim --priority L",
        "`tasqx modify 2 3 --priority L`",
        "2.priority=L 3.priority=L",
    ),
    ("modify 2 3", "needs something to change", ""),
    ("modify 2 2", "needs something to change", ""),
    ("modify 2 99 --priority L", "no task with short_id 99", ""),
    (
        "modify project:web +x",
        "all these words are the filter",
        "",
    ),
    (
        "modify 2 3 --due 'on +1w'",
        "`tasqx modify 2 3 --due 2027-01-04`",
        "2.due=2027-01-04T00:00:00Z 3.due=2027-01-04T00:00:00Z",
    ),
    (
        "modify 2 3 --due=-1d",
        "`tasqx modify 2 3 --due 2026-12-27`",
        "2.due=2026-12-27T00:00:00Z 3.due=2026-12-27T00:00:00Z",
    ),
    (
        "modify 2 3 --due '+2d 17:00'",
        "`tasqx modify 2 3 --due 2026-12-30T17:00:00Z`",
        "2.due=2026-12-30T17:00:00Z 3.due=2026-12-30T17:00:00Z",
    ),
    (
        "modify 2 3 --due 'in +3 days'",
        "`tasqx modify 2 3 --due 2026-12-31`",
        "2.due=2026-12-31T00:00:00Z 3.due=2026-12-31T00:00:00Z",
    ),
    ("modify 1 3 --clear priority", "was M", "1.priority=none"),
    (
        "modify 1 3 --tracked 2h",
        "tracked 2h",
        "1.tracked_seconds=7200 3.tracked_seconds=7200",
    ),
    (
        "modify 1 3 --clear tracked --priority L",
        "was priority M, tracked 1h30",
        "1.priority=L 1.tracked_seconds=none 3.priority=L",
    ),
];

/// Nobody is at the keyboard in these: without `--yes` nothing changes.
const CHOSEN: &[Typed] = &[
    ("done +old --yes", "2 tasks", "1.status=done 3.status=done"),
    ("done +old", "add --yes", ""),
    ("done 1-3", "would change 3 tasks", ""),
    ("done +old --json", "add --yes", ""),
    (
        "done +old --yes --json",
        "\"count\"",
        "1.status=done 3.status=done",
    ),
    (
        "cancel @working -old --yes",
        "cancelled",
        "2.status=cancelled",
    ),
    (
        "done 'title:Report or title:Paper' --yes",
        "2 tasks",
        "1.status=done 2.status=done",
    ),
    ("done 1-2 --yes", "2 tasks", "1.status=done 2.status=done"),
    (
        "done 3 1-2,2 --yes",
        "3 tasks",
        "1.status=done 2.status=done 3.status=done",
    ),
    (
        "done 3 2-99 --yes",
        "2 tasks",
        "2.status=done 3.status=done",
    ),
    ("done 3 1-1 7 --yes", "no task with number 7", ""),
    ("done 6-9 --yes", "in the range", ""),
    ("done 3-1", "from the lowest number to the highest", ""),
    (
        "modify 3-2 --priority L",
        "from the lowest number to the highest",
        "",
    ),
    ("done ''", "an empty filter", ""),
    ("done '' --yes", "an empty filter", ""),
    ("cancel '()' --yes", "expected a filter term", ""),
    ("done +old 2 --yes", "not with both", ""),
    ("done 2 +old --yes", "not with both", ""),
    ("done 1-2 +old --yes", "not with both", ""),
    ("done Report", "write `title:` before it", ""),
    ("done +old Report --force", "write `title:` before it", ""),
    ("done \"O'Brien$5\"", "write `title:` before it", ""),
    ("done stauts:done --yes", "stauts", ""),
    ("done status:done --yes", "no task to change", ""),
    ("done '(+old)or(2)' --yes", "not with both", ""),
    ("done '(+old)and(Report)' --yes", "write `title:`", ""),
    ("done '\"a:b\" or +old' --yes", "write `title:`", ""),
    (
        "done +old OR title:Paper --yes",
        "3 tasks",
        "1.status=done 2.status=done 3.status=done",
    ),
    ("done -old --yes", "done", "2.status=done"),
    (
        "cancel --yes -old @working",
        "cancelled",
        "2.status=cancelled",
    ),
    ("done -2 --yes", "'-2'", ""),
    (
        "done -2fa --yes",
        "3 tasks",
        "1.status=done 2.status=done 3.status=done",
    ),
    ("done +nobody --yes", "no task to change", ""),
    (
        "done +old --tool x --yes",
        "`tasqx done +old --yes`",
        "1.status=done 3.status=done",
    ),
    (
        "modify +old --priority L --yes",
        "2 tasks",
        "1.priority=L 3.priority=L",
    ),
    (
        "modify +old -x --priority L --yes",
        "2 tasks",
        "1.priority=L 3.priority=L",
    ),
    (
        "modify title:Paper --priority L --yes",
        "modified",
        "2.priority=L",
    ),
    (
        "modify 2-3 --tag x --clear due --yes",
        "2 tasks",
        "2.tags=x 3.tags=old,x",
    ),
    ("modify +old --yes", "needs something to change", ""),
    ("modify 1-3 apples --yes", "a title is for one task", ""),
    ("modify +old apples --yes", "write `title:` before it", ""),
    ("modify -old --priority L --yes", "modified", "2.priority=L"),
    (
        "modify +old --due +1w --yes",
        "`tasqx modify +old --due 2027-01-04 --yes`",
        "1.due=2027-01-04T00:00:00Z 3.due=2027-01-04T00:00:00Z",
    ),
    (
        "tag 2-3 x",
        "`tasqx modify 2-3 --tag x`",
        "2.tags=x 3.tags=old,x",
    ),
    ("untag 1-3 old", "not a range or a filter", ""),
];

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
    let seed = seed(tag);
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
