use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};

use super::*;
use crate::config_cmd::tests::workspace_connector;
use crate::sync::asking::tests::unused;
use crate::sync::asking::Agreed;
use crate::sync::guided::tests::{copy_of, plain, Does, Script};
use crate::sync::state::{key_path, read_key, state_path};
use crate::sync::tests::scratch;
use tasqx_core::remote::{Connector, Values};

/// A store about to be set up through `dir`, whose copy is `copies`: what each
/// look finds, the last one for every look after it.
struct Saving {
    root: PathBuf,
    program: PathBuf,
    copies: RefCell<Vec<Option<Copy>>>,
    /// Runs at each look at the copy.
    looks: Cell<usize>,
}

impl Saving {
    /// `None` where the workspace has not built the connector.
    fn new(tag: &str, copies: Vec<Option<Copy>>) -> Option<Saving> {
        let root = scratch(tag);
        let copy = root.join("remote");
        std::fs::create_dir_all(copy.join("snapshots")).unwrap();
        let version = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        std::fs::write(copy.join("snapshots").join(version), "abc").unwrap();
        std::fs::write(copy.join("HEAD"), version).unwrap();
        Some(Saving {
            root,
            program: workspace_connector("tasqx-remote-dir")?,
            copies: RefCell::new(copies),
            looks: Cell::new(0),
        })
    }

    fn settings(&self) -> PathBuf {
        self.root.join("tasks.db.sync.remotes/dir")
    }

    fn store(&self) -> PathBuf {
        self.root.join("tasks.db")
    }

    /// Save a setup with `agreed`, by a person who follows `does`.
    fn save(&self, agreed: Agreed, does: Vec<Does>) -> (Result<Became, ApiError>, String) {
        let store = self.store();
        let fetch = |_: &mut Dialogue, _: &Remote, _: &Values| {
            self.looks.set(self.looks.get() + 1);
            let mut copies = self.copies.borrow_mut();
            let next = copies.remove(0);
            if copies.is_empty() {
                copies.push(next.clone());
            }
            Ok(next)
        };
        let asking = Asking {
            store: &store,
            ctx: plain(100),
            env: &|_| None,
            fetch: &fetch,
            begins: &|| Ok(()),
        };
        let mut remote = unused("dir");
        remote.connector = Connector::new(self.program.clone(), self.settings());
        let path = self.root.join("remote").display().to_string();
        let mut answers = Answers {
            remote,
            values: Values::from([("path".into(), path)]),
            agreed,
            made: None,
            shown: Some(None),
        };
        let mut person = Script::new(does);
        let ctx = plain(100);
        let mut dialogue = Dialogue {
            person: &mut person,
            ctx: &ctx,
        };
        let saved = asking.save(&mut dialogue, &mut answers);
        (saved.map(|()| answers.agreed.became), person.said)
    }

    fn key(&self) -> Option<String> {
        read_key(&key_path(&self.store())).unwrap()
    }
}

fn agreed(passphrase: &str, became: Became, seen: Seen) -> Agreed {
    Agreed {
        passphrase: passphrase.into(),
        became,
        seen,
    }
}

fn joined() -> Agreed {
    agreed("the first", Became::Joined, Seen::Copy)
}

#[test]
fn a_copy_that_went_after_it_was_tried_is_not_joined() {
    let Some(saving) = Saving::new("saving-gone", vec![None]) else {
        return;
    };
    let (saved, _) = saving.save(joined(), vec![]);
    let why = saved.unwrap_err().message;
    assert!(why.contains("not there any more"), "{why}");
    assert!(why.contains("Nothing was changed"), "{why}");
    assert_eq!(saving.key(), None);
    assert!(!state_path(&saving.store()).exists());
    assert!(!saving.settings().join("config.json").exists());
}

#[test]
fn a_copy_that_changed_has_its_passphrase_asked_for_only_when_it_needs_another() {
    let another = Some(copy_of(&["the first", "the first"]));
    let Some(saving) = Saving::new("saving-newer", vec![another]) else {
        return;
    };
    let (saved, said) = saving.save(joined(), vec![]);
    assert_eq!(saved.unwrap(), Became::Joined);
    assert_eq!(said, "");
    assert_eq!(saving.key().as_deref(), Some("the first"));

    let others = Some(copy_of(&["the second"]));
    let saving = Saving::new("saving-changed", vec![others]).unwrap();
    let does = ["wrong", "the second"].map(Does::TypeOnce).into();
    let (saved, said) = saving.save(joined(), does);
    assert_eq!(saved.unwrap(), Became::Joined);
    assert!(said.contains("has just changed"), "{said}");
    assert_eq!(saving.key().as_deref(), Some("the second"));
    assert_eq!(saving.looks.get(), 2, "the new one is looked at as well");
}

/// Another computer synced while this one was asked: its passphrase is the one
/// that opens the copy, so the new one is dropped before anything is saved.
#[test]
fn a_copy_that_comes_in_during_the_questions_takes_the_place_of_the_proposal() {
    let copy = Some(copy_of(&["the first"]));
    let Some(saving) = Saving::new("saving-came-in", vec![copy]) else {
        return;
    };
    let new = agreed("six new words", Became::New, Seen::Nothing);
    let (saved, said) = saving.save(new, vec![Does::TypeOnce("the first")]);
    assert_eq!(saved.unwrap(), Became::Joined);
    assert!(said.contains("another computer has just arrived"), "{said}");
    assert_eq!(saving.key().as_deref(), Some("the first"));
}

#[test]
fn a_connection_that_another_setup_changed_meanwhile_is_not_replaced() {
    let copy = Some(copy_of(&["the first"]));
    let Some(saving) = Saving::new("saving-replaced", vec![copy]) else {
        return;
    };
    let theirs = r#"{"connector":"r2"}"#;
    std::fs::write(state_path(&saving.store()), theirs).unwrap();
    let (saved, _) = saving.save(joined(), vec![]);
    let e = saved.unwrap_err();
    assert_eq!(e.code, tasqx_core::ErrorCode::Conflict);
    assert!(e.message.contains("while this one asked"), "{e}");
    let state = std::fs::read_to_string(state_path(&saving.store())).unwrap();
    assert_eq!(state, theirs);
    assert_eq!(saving.key(), None);
}

/// A script gave a passphrase for a remote that nobody looked at.
#[test]
fn what_nobody_looked_at_is_saved_without_a_look() {
    let Some(saving) = Saving::new("saving-unseen", vec![None]) else {
        return;
    };
    let unseen = agreed("given", Became::Unsaid, Seen::NotLooked);
    assert_eq!(saving.save(unseen, vec![]).0.unwrap(), Became::Unsaid);
    assert_eq!(saving.looks.get(), 0);
    assert!(Path::new(&state_path(&saving.store())).exists());
}
