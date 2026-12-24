//! Each way that a setup can go, for a folder and for a bucket.

use serde_json::{json, Value};

use super::{connection_of, is_empty, Case, OLD};
use crate::join::files;
use crate::world::PASSPHRASE;

#[test]
fn a_first_computer_makes_a_new_copy() {
    for case in Case::both("asked-new") {
        let a = case.world.machine("a");
        let look = case.look(&a);
        assert_eq!(look["connector"], case.connector());
        assert_eq!(look["copy"], false, "{look}");
        assert_eq!(look["now"], Value::Null, "{look}");
        assert_eq!(look["same_place"], false, "{look}");
        assert!(!a.state_file().exists() && !a.key_file().exists());

        let did = case.ask(&a, &case.save(PASSPHRASE, &look)).answer();
        assert_eq!(
            did,
            json!({ "step": "save", "connector": case.connector(), "joined": false })
        );
        let look = case.look(&a);
        assert_eq!(look["now"], case.shown(), "{look}");
        assert_eq!(look["same_place"], true, "{look}");

        // A terminal goes on with it, and leaves the same files.
        let b = case.world.machine("b");
        case.set_up(&b);
        assert_eq!(connection_of(&a), connection_of(&b));
        case.ok(&a, &["init", "home"]);
        case.ok(&a, &["sync"]);
    }
}

#[test]
fn another_computer_joins_the_copy_and_replaces_what_it_had() {
    for case in Case::both("asked-join") {
        case.first("a");
        let b = case.elsewhere("b");
        let look = case.look(&b);
        assert_eq!(look["copy"], true, "{look}");
        assert_eq!(look["now"], case.old("b"), "{look}");
        assert_eq!(look["same_place"], false, "{look}");
        let did = case.ask(&b, &case.save(PASSPHRASE, &look)).answer();
        assert_eq!(did["joined"], true, "{did}");

        let c = case.elsewhere("c");
        case.set_up(&c);
        assert_eq!(connection_of(&b), connection_of(&c));
        case.ok(&b, &["sync"]);
        assert!(b.export().to_string().contains("from a"));
    }
}

#[test]
fn a_wrong_passphrase_is_refused_and_changes_nothing() {
    for case in Case::both("asked-wrong") {
        case.first("a");
        let b = case.elsewhere("b");
        let look = case.look(&b);
        let before = files(&b.dir);
        let ran = case.ask(&b, &case.save("hunter2 hunter2", &look));
        let why = ran.refused("wrong_passphrase");
        assert!(why.contains("Nothing was changed"), "{why}");
        assert_eq!(files(&b.dir), before);
        case.ask(&b, &case.save(PASSPHRASE, &look)).answer();
    }
}

/// Also with the passphrase of that copy: the person chose a new one, and was
/// told of no copy.
#[test]
fn a_copy_that_arrives_between_the_look_and_the_save_is_told() {
    for case in Case::both("asked-arrived") {
        let b = case.elsewhere("b");
        let look = case.look(&b);
        assert_eq!(look["copy"], false, "{look}");
        case.first("a");
        let before = files(&b.dir);
        for passphrase in [PASSPHRASE, "hunter2 hunter2"] {
            let ran = case.ask(&b, &case.save(passphrase, &look));
            let why = ran.refused("copy_arrived");
            assert!(why.contains("Nothing was changed"), "{why}");
        }
        assert_eq!(files(&b.dir), before);
    }
}

#[test]
fn a_copy_that_is_gone_at_the_save_is_told() {
    for case in Case::both("asked-gone") {
        case.first("a");
        let b = case.elsewhere("b");
        let look = case.look(&b);
        assert_eq!(look["copy"], true, "{look}");
        let before = files(&b.dir);
        match &case.s3 {
            // The check of the credentials, and the copy itself.
            Some(s3) => (0..2).for_each(|_| s3.force(404, "NoSuchKey")),
            None => {
                std::fs::remove_dir_all(case.world.remote()).unwrap();
                std::fs::create_dir(case.world.remote()).unwrap();
            }
        }
        let ran = case.ask(&b, &case.save(PASSPHRASE, &look));
        let why = ran.refused("copy_gone");
        assert!(why.contains("Nothing was changed"), "{why}");
        assert_eq!(files(&b.dir), before);
    }
}

/// Another setup, or a disconnect, between what the person saw and the save.
#[test]
fn a_connection_that_changed_since_the_look_is_told() {
    for case in Case::both("asked-between") {
        let b = case.world.machine("b");
        let look = case.look(&b);
        let b = case.elsewhere("b");
        let before = files(&b.dir);
        let ran = case.ask(&b, &case.save(PASSPHRASE, &look));
        let why = ran.refused("connection_changed");
        assert!(why.contains("Nothing was changed"), "{why}");
        assert_eq!(files(&b.dir), before);

        let look = case.look(&b);
        case.ask(&b, &json!({ "step": "disconnect" })).answer();
        let ran = case.ask(&b, &case.save(PASSPHRASE, &look));
        ran.refused("connection_changed");
        assert!(!b.state_file().exists() && !b.key_file().exists());
    }
}

#[test]
fn the_same_place_again_keeps_its_last_sync() {
    for case in Case::both("asked-again") {
        let a = case.first("a");
        let before = connection_of(&a);
        let look = case.look(&a);
        assert_eq!(look["same_place"], true, "{look}");
        case.ask(&a, &case.save(PASSPHRASE, &look)).answer();
        let version = |files: &[(std::path::PathBuf, String)]| {
            let state = files
                .iter()
                .find(|(p, _)| p.ends_with("tasks.db.sync.json"));
            serde_json::from_str::<Value>(&state.unwrap().1).unwrap()["version"].clone()
        };
        assert!(version(&before).is_string());
        assert_eq!(version(&connection_of(&a)), version(&before));
    }
}

#[test]
fn a_disconnect_leaves_nothing_here_and_everything_there() {
    for case in Case::both("asked-off") {
        let a = case.first("a");
        let there = files(&case.world.remote());
        let before = files(&a.dir);
        let not_this = json!({ "step": "disconnect", "shown": { "now": case.old("a") } });
        case.ask(&a, &not_this).refused("connection_changed");
        assert_eq!(files(&a.dir), before);

        let this = json!({ "step": "disconnect", "shown": { "now": case.shown() } });
        let did = case.ask(&a, &this).answer();
        assert_eq!(did, json!({ "step": "disconnect" }));
        assert!(!a.state_file().exists() && !a.key_file().exists());
        assert_eq!(files(&case.world.remote()), there);
        // Again: there is nothing left to do.
        case.ask(&a, &json!({ "step": "disconnect" })).answer();
    }
}

/// In a folder that has other files, tasqx makes one of its own. The look says
/// so, and takes along the one that it made to try.
#[test]
fn a_look_at_a_folder_in_use_answers_the_one_that_the_copy_goes_to() {
    let case = Case::folder("asked-inside");
    let b = case.world.machine("b");
    let dropbox = case.world.root.join("Dropbox");
    std::fs::create_dir_all(&dropbox).unwrap();
    std::fs::write(dropbox.join("photo.jpg"), "").unwrap();
    let mut question = case.about("look");
    question["values"]["path"] = json!(dropbox);
    let look = case.ask(&b, &question).answer();
    let inside = dropbox.join("tasqx-sync");
    assert_eq!(look["path"], json!(inside), "{look}");
    assert!(!inside.exists(), "a look leaves nothing");

    let mut save = case.save(OLD, &look);
    save["values"]["path"] = json!("~/tasqx-sync");
    let ran = case.ask(&b, &save);
    assert_eq!(
        ran.code,
        Some(2),
        "not the one that was shown: {}",
        ran.said()
    );
    assert!(!b.state_file().exists());
    save["values"]["path"] = look["path"].clone();
    case.ask(&b, &save).answer();
    assert!(is_empty(&inside));
    b.ok(&["init", "home"]);
    b.ok(&["sync"]);
    assert!(inside.join("HEAD").exists());
}

/// A mistyped path, or a drive that is away: what a look or a refused save made
/// on the way goes again, and what was there stays.
#[test]
fn a_look_and_a_refused_save_leave_no_folder_that_they_made() {
    let case = Case::folder("asked-mistyped");
    let b = case.world.machine("b");
    let shared = case.world.root.join("Shared");
    std::fs::create_dir_all(&shared).unwrap();
    let mistyped = shared.join("Shraed/team/tasqx");
    let mut look = case.about("look");
    look["values"]["path"] = json!(mistyped);
    let mut save = case.save(OLD, &case.ask(&b, &look).answer());
    assert!(is_empty(&shared), "the look left a folder");

    save["values"]["path"] = json!(mistyped);
    save["shown"]["copy"] = json!(true);
    case.ask(&b, &save).refused("copy_gone");
    assert!(is_empty(&shared), "the save left a folder");
}
