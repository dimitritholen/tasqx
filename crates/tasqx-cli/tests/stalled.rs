//! D359 through the real binary: the mark in `list`, the line in `next`, the
//! setting, and the bytes of every answer when nothing is stalled.

mod common;

use std::path::PathBuf;

use serde_json::Value;

struct Store {
    dir: PathBuf,
    db: PathBuf,
}

const START: &str = "2026-10-05T09:00:00Z";
const SOON: &str = "2026-10-05T11:00:00Z";
const LATER: &str = "2026-10-08T09:30:00Z";

impl Store {
    /// One task, started at [`START`].
    fn new(tag: &str) -> Store {
        let (dir, db) = common::scratch_store(&format!("stalled-{tag}"));
        let store = Store { dir, db };
        store.at(START, &["add", "Move the timetable"]);
        store.at(START, &["start", "1"]);
        store
    }

    /// stdout of a command run when the clock says `now`.
    fn at(&self, now: &str, args: &[&str]) -> String {
        let mut cmd = common::bin(&self.dir, &self.db);
        let out = cmd.env("TASQX_NOW", now).args(args).output().expect("run");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {err}");
        String::from_utf8(out.stdout).expect("UTF-8")
    }

    fn json(&self, now: &str, args: &[&str]) -> Value {
        serde_json::from_str(&self.at(now, args)).expect("JSON")
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn says_so(text: &str) -> bool {
    text.contains("stalled") || text.contains("No progress")
}

#[test]
fn list_marks_the_task_and_says_what_to_do() {
    let s = Store::new("list");
    let out = s.at(LATER, &["list"]);
    assert!(out.contains("stalled 3d"), "{out}");
    assert!(out.contains("No progress on #1"), "{out}");
    assert!(out.contains("tasqx annotate <ref> <text>"), "{out}");
    assert!(s.at(LATER, &["list", "@stalled"]).contains("timetable"));
}

#[test]
fn next_says_it_in_text_in_json_and_beside_the_card() {
    let s = Store::new("next");
    assert!(s.at(LATER, &["next"]).contains("No progress on #1"));
    assert!(s.at(LATER, &["next", "--card"]).contains("No progress"));
    let json = s.json(LATER, &["next", "--json"]);
    assert_eq!(json["stalled"]["total"], 1);
    assert_eq!(json["stalled"]["tasks"][0]["stalled_since"], START);
}

/// An import without history says nothing of who started the clock, so the
/// terminal is not told to stop it.
#[test]
fn an_imported_clock_without_history_is_asked_about_first() {
    let s = Store::new("no-history");
    let mut doc = s.json(START, &["export"]);
    doc.as_object_mut().expect("a document").remove("events");
    let file = s.dir.join("bare.json");
    std::fs::write(&file, doc.to_string()).expect("write");
    let (dir, db) = common::scratch_store("stalled-no-history-copy");
    let copy = Store { dir, db };
    copy.at(START, &["import", &file.to_string_lossy()]);
    for args in [&["list"][..], &["next"]] {
        let out = copy.at(LATER, args);
        assert!(out.contains("no record of who started it"), "{out}");
        assert!(!out.contains("tasqx stop"), "{out}");
    }
}

#[test]
fn next_says_it_when_there_is_nothing_to_pick() {
    let s = Store::new("empty-pick");
    s.at(START, &["add", "Blocks it"]);
    s.at(START, &["dep", "1", "2"]);
    s.at(START, &["modify", "2", "wait:2027-01-01"]);
    let out = s.at(LATER, &["next"]);
    assert!(out.contains("Nothing actionable"), "{out}");
    assert!(out.contains("No progress on #1"), "{out}");
}

/// A note ends it, and then every answer is what it was before D359: no key,
/// no column and no line.
#[test]
fn with_recent_progress_no_answer_mentions_it() {
    let s = Store::new("silent");
    let answers = |now: &str| {
        let calls: [&[&str]; 6] = [
            &["list"],
            &["list", "--json"],
            &["next"],
            &["next", "--json"],
            &["next", "--card"],
            &["agenda", "--json"],
        ];
        calls.map(|args| s.at(now, args)).concat()
    };
    assert!(!says_so(&answers(SOON)));
    assert!(says_so(&answers(LATER)));
    s.at(LATER, &["annotate", "1", "still on it"]);
    assert!(!says_so(&answers(LATER)));
}

#[test]
fn the_setting_moves_the_bound_and_turns_it_off() {
    let s = Store::new("setting");
    s.at(SOON, &["config", "set", "tasks.stalled_after", "90m"]);
    assert!(s.at(SOON, &["list"]).contains("stalled 2h"));
    for off in ["0", "off", "PT0S"] {
        s.at(SOON, &["config", "set", "tasks.stalled_after", off]);
        assert!(!says_so(&s.at(LATER, &["list"])), "{off}");
    }
}
