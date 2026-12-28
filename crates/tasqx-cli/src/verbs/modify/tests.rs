//! What `modify` says when a call after the write does not go as planned.

use serde_json::{json, Value};
use tasqx_core::ApiError;

use super::{name_the_saved, with_saved_title};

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

    // The same title: the later revision is that of this command's `tag.add`.
    let tagged = json!({ "title": "New", "_rev": 3 });
    assert_eq!(with_saved_title(tagged, &renamed())["_rev"], 3);
}

#[test]
fn a_tag_call_that_fails_after_the_rename_names_both_titles() {
    let e = name_the_saved(ApiError::conflict("the store is locked"), &renamed());
    assert_eq!(e.exit_code(), 5);
    for part in [
        "the store is locked",
        "\"New\"",
        "\"Old\"",
        "saved",
        "could not be confirmed",
    ] {
        assert!(e.message.contains(part), "{part}: {}", e.message);
    }

    let other = json!({ "set": { "priority": "H" } });
    let e = name_the_saved(ApiError::conflict("locked"), &other);
    assert!(e.message.ends_with("were saved."), "{}", e.message);

    let e = name_the_saved(ApiError::conflict("locked"), &Value::Null);
    assert_eq!(e.message, "locked", "nothing was stored before the tags");
}
