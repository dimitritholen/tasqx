//! What `modify` says when a call after the write does not go as planned.

use serde_json::{json, Value};

use super::{fields_of, with_saved_title, Asked};
use crate::sugar::{parse_add, AddFlags, ParseContext};

fn renamed() -> Value {
    json!({ "short_id": 1, "_rev": 2, "set": { "title": "New" }, "previous_title": "Old" })
}

#[test]
fn the_card_shows_the_title_that_this_command_stored() {
    let raced = json!({ "short_id": 1, "title": "Of another writer", "status": "pending" });
    let task = with_saved_title(raced, &renamed());
    assert_eq!(task["title"], "New");
    assert_eq!(task["status"], "pending");

    // `read_back_or_self` hands back the result itself when the read fails.
    assert_eq!(with_saved_title(renamed(), &renamed())["title"], "New");

    let untouched = json!({ "title": "Old" });
    let result = json!({ "set": { "priority": "H" } });
    assert_eq!(with_saved_title(untouched, &result)["title"], "Old");
}

/// `--expected-rev` with the revision of an edit that was never shown would
/// overwrite it.
#[test]
fn the_card_shows_its_own_revision_when_another_writer_changed_the_title() {
    let raced = json!({ "title": "Of another writer", "_rev": 3 });
    assert_eq!(with_saved_title(raced, &renamed())["_rev"], 2);

    // The same title: the later revision is that of another edit of it.
    let tagged = json!({ "title": "New", "_rev": 3 });
    assert_eq!(with_saved_title(tagged, &renamed())["_rev"], 3);
}

/// The question can stand past midnight, and `tomorrow` is then another day.
#[test]
fn a_reminder_on_a_day_is_that_day_and_one_before_the_due_date_stays_so() {
    let stored = |remind: &str| {
        let flags = AddFlags {
            remind: Some(remind.to_string()),
            ..AddFlags::default()
        };
        let mut asked = Asked {
            parsed: parse_add(&[], flags, ParseContext::Modify).expect("a flag"),
            move_due: None,
            clear: Vec::new(),
            expected_rev: None,
            holder: None,
            force_claim: false,
        };
        let set = fields_of(&mut asked).expect("a reminder");
        set["remind"].as_str().expect("text").to_string()
    };
    for day in ["tomorrow", "in +3 days", "friday 9am"] {
        let at = stored(day);
        assert!(at.parse::<jiff::Timestamp>().is_ok(), "{day}: {at}");
    }
    assert_eq!(stored("-1h"), "-1h");
}
