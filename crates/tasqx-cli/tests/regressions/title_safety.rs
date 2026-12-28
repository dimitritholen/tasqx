//! #739: a typing mistake in `modify` does not overwrite the title unseen, and
//! a phone number stays in it.

use serde_json::Value;

use super::support::{bin, fresh_config_dir};

pub(super) struct Store {
    tag: &'static str,
    dir: std::path::PathBuf,
}

impl Store {
    pub(super) fn with_task(tag: &'static str, title: &str) -> Store {
        let store = Store {
            tag,
            dir: fresh_config_dir(tag),
        };
        store.ok(&["add", title]);
        store
    }

    pub(super) fn run(&self, args: &[&str]) -> std::process::Output {
        bin(self.tag, &self.dir)
            .args(args)
            .output()
            .expect("run tasqx")
    }

    pub(super) fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {err}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    pub(super) fn task(&self, id: &str) -> Value {
        serde_json::from_str(&self.ok(&["show", id, "--json"])).expect("a task as JSON")
    }

    /// `args` exits 2, its message holds `names`, and task 1 is as it was.
    pub(super) fn refuses(&self, args: &[&str], names: &str) {
        let before = self.task("1");
        let out = self.run(args);
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {err}");
        assert!(err.contains(names), "{args:?} must name {names:?}: {err}");
        let after = self.task("1");
        for field in ["title", "priority", "tags", "due", "_rev"] {
            assert_eq!(after[field], before[field], "{args:?} changed {field}");
        }
    }
}

#[test]
fn modify_refuses_a_title_of_only_task_numbers() {
    let store = Store::with_task("title-numbers", "Bel de klant");
    let hint = "right after the first one, without quotes. ";
    store.refuses(&["modify", "1", "3\t4"], hint);
    store.refuses(&["modify", "1", " 3 "], hint);
    store.refuses(&["modify", "1", "!high", "#3"], hint);

    // Apart, the numbers are tasks (D393) and never the title.
    store.refuses(
        &["modify", "1", "3", "4", "+api"],
        "with several tasks the change is made with flags",
    );
    store.refuses(&["modify", "1", "3,4"], "needs something to change");
    store.refuses(
        &["modify", "1", "3", "offertes", "sturen"],
        "a title that starts with a number goes in double quotes",
    );
    let out = store.run(&["modify", "1", "3", "--priority", "L"]);
    assert_eq!(out.status.code(), Some(4), "there is no task 3");
    assert_eq!(store.task("1")["title"], "Bel de klant");

    store.ok(&["modify", "1", "3 offertes sturen"]);
    assert_eq!(store.task("1")["title"], "3 offertes sturen");
}

#[test]
fn modify_refuses_an_empty_field_and_names_the_command_that_clears_it() {
    let store = Store::with_task("title-empty-field", "Bel de klant");
    for (word, clear) in [
        ("due:", "--clear due"),
        ("sched:", "--clear scheduled"),
        ("every:", "--clear recurrence"),
        ("est:", "--clear estimate"),
        ("proj:", "--clear project"),
        ("priority:", "--clear priority"),
        ("Due:", "--clear due"),
        ("status:", "start/stop/done/cancel"),
        ("+", "tasqx untag"),
        (" due:", "--clear due"),
        (" status:done", "start/stop/done/cancel"),
    ] {
        store.refuses(&["modify", "1", word], clear);
    }
    // The space after the colon is the same slip with the value still there.
    store.refuses(&["modify", "1", "due:", "friday"], "--clear due");
    store.refuses(&["modify", "1", "due:", "!high"], "--clear due");

    store.ok(&["modify", "1", "Betaling due: vrijdag"]);
    assert_eq!(store.task("1")["title"], "Betaling due: vrijdag");
}

/// `priority:` is no sugar key, so a value after the colon or quotes around the
/// title do not help there.
#[test]
fn an_empty_field_that_only_has_an_option_names_that_option() {
    let store = Store::with_task("title-option-field", "Bel de klant");
    for (word, option) in [
        ("priority:", "--priority"),
        ("tracked:", "--tracked"),
        ("budget_tokens:", "--budget-tokens"),
        ("recurrence:", "--repeat"),
    ] {
        store.refuses(&["modify", "1", word], option);
        let out = store.run(&["modify", "1", word]);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!err.contains("colon") && !err.contains("quotes"), "{err}");
    }
}

#[test]
fn a_tag_that_is_refused_leaves_the_title_alone() {
    let store = Store::with_task("title-bad-tag", "Bel de klant");
    store.refuses(&["modify", "1", "Nieuw", "--tag", "two words"], "two-words");
    store.refuses(&["modify", "1", "Nieuw", "--tag", ""], "empty tag");
}

#[test]
fn a_title_change_prints_the_old_and_the_new_title() {
    let store = Store::with_task("title-echo", "Bel de klant");
    let text = store.ok(&["modify", "1", "Mail", "de", "klant"]);
    assert!(text.contains("#1  Mail de klant"), "{text}");
    assert!(text.contains("was  Bel de klant"), "{text}");

    let json = store.ok(&["modify", "1", "App de klant", "--json"]);
    let result: Value = serde_json::from_str(&json).expect("JSON");
    assert_eq!(result["previous_title"], "Mail de klant");

    let text = store.ok(&["modify", "1", "!high"]);
    assert!(!text.contains("was  "), "no title changed: {text}");
}

#[test]
fn a_phone_number_stays_in_the_title_of_add_and_modify() {
    let store = Store::with_task("title-phone", "Eerste taak");
    for (n, title) in [
        "Bel klant +31612345678 terug",
        "Bel +31 6 12345678 terug",
        "Bel +31 (0)20-123 45 67, dan mailen",
        "Bel +31 6 20100314",
        "+31612345678 bellen",
    ]
    .iter()
    .enumerate()
    {
        let id = (n + 2).to_string();
        store.ok(&["add", title]);
        assert_eq!(store.task(&id)["title"], *title);
        assert_eq!(store.task(&id)["tags"], serde_json::json!([]));

        let words: Vec<&str> = title.split(' ').collect();
        store.ok(&[&["modify", "1"], &words[..], &["+werk"]].concat());
        assert_eq!(store.task("1")["title"], *title);
        assert_eq!(store.task("1")["tags"], serde_json::json!(["werk"]));
    }
}

/// A store can hold a phone number as a tag, from before it stayed in the title.
#[test]
fn untag_still_takes_off_a_phone_number() {
    let store = Store::with_task("title-untag", "Bel klant terug");
    store.ok(&["tag", "1", "+31612345678"]);
    assert_eq!(store.task("1")["tags"], serde_json::json!(["31612345678"]));
    store.ok(&["untag", "1", "+31612345678"]);
    assert_eq!(store.task("1")["tags"], serde_json::json!([]));
}
