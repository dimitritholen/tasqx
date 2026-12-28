//! What `modify` says when a call after the write does not go as planned.

use serde_json::{json, Value};

use super::with_saved_title;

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
