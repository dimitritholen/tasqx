//! Two computers and a remote in memory, each synced as the daemon does it.

use std::path::PathBuf;

use super::*;
use crate::sync::run_loop::run_loop;
use crate::sync::state::{read_state, state_path, write_state};
use crate::sync::tests::{add, key, scratch, set_up, snapshot_of, store, titles, Fake};

struct Computer {
    be: Backend,
    dir: PathBuf,
    db: PathBuf,
}

impl Computer {
    fn new(world: &str, name: &str) -> Computer {
        let dir = scratch(&format!("{world}-{name}"));
        let db = dir.join("a.db");
        let mut be = store(&dir, "a");
        let _ = be.call("project.list", &json!({}));
        write_state(&state_path(&db), &set_up()).unwrap();
        Computer { be, dir, db }
    }

    fn syncs_by(&mut self, by: By, remote: &Fake) -> Result<Value, ApiError> {
        let before = read_state(&state_path(&self.db)).unwrap().unwrap();
        let mut tally = Tally::new(&self.db, before).by(by);
        let ended = run_loop(&mut self.be, remote, &self.dir, &key(), &mut tally);
        crate::sync::finish(&mut self.be, ended, tally)
    }

    /// Whether it pushed.
    fn syncs(&mut self, remote: &Fake) -> bool {
        self.syncs_by(By::Itself, remote).unwrap()["pushed"] == true
    }

    /// What the daemon compares to know that something changed here.
    fn is_dirty(&mut self) -> bool {
        let mark = read_state(&state_path(&self.db)).unwrap().unwrap().event;
        mark != Some(last_event(&mut self.be).unwrap())
    }

    /// A task, a project and a doc that the other computer has as well, each
    /// made there and not here.
    fn lives(&mut self, name: &str) {
        add(&mut self.be, &format!("From {name}"));
        let words = format!("as {name} says it");
        let project = json!({ "name": "garden", "description": words });
        self.be.call("project.create", &project).unwrap();
        let doc = json!({ "title": "Rules", "body": words, "source": "rules.md" });
        self.be.call("memory.add", &doc).unwrap();
        self.be.call("note.add", &json!({ "body": words })).unwrap();
    }
}

fn empty() -> Fake {
    Fake::new(Vec::new())
}

/// The one property that keeps two daemons from pushing at each other for
/// ever: once both have what the other had, neither pushes, though the two
/// stores differ for good.
#[test]
fn two_computers_come_to_rest() {
    let remote = empty();
    let mut a = Computer::new("rest", "a");
    let mut b = Computer::new("rest", "b");
    // Both have a #1, so one of them gets another number, on one side only.
    a.lives("a");
    b.lives("b");
    assert!(a.syncs(&remote), "the first copy");
    assert!(b.syncs(&remote), "b has more");
    assert!(!a.syncs(&remote), "a only takes it in");
    for round in 0..3 {
        assert!(!a.is_dirty() && !b.is_dirty(), "round {round}");
        assert!(!a.syncs(&remote) && !b.syncs(&remote), "round {round}");
    }
    assert_eq!(remote.pushes.borrow().len(), 2);
    assert_eq!(titles(&mut a.be), ["From a", "From b"]);
    assert_eq!(titles(&mut b.be), ["From a", "From b"]);

    add(&mut a.be, "Later");
    assert!(a.is_dirty());
    assert!(a.syncs(&remote));
    assert!(!b.syncs(&remote), "what came in is no change of b's");
    assert!(!b.is_dirty());
    assert!(!a.syncs(&remote));
    assert_eq!(remote.pushes.borrow().len(), 3);
}

/// Without the log to go by, the two stores of `two_computers_come_to_rest`
/// push at each other every time: that test would pass for nothing.
#[test]
fn the_two_of_that_test_do_differ_for_good() {
    let remote = empty();
    let mut a = Computer::new("differ", "a");
    let mut b = Computer::new("differ", "b");
    a.lives("a");
    b.lives("b");
    for _ in 0..3 {
        a.syncs_by(By::Person, &remote).unwrap();
        b.syncs_by(By::Person, &remote).unwrap();
    }
    assert!(remote.pushes.borrow().len() > 3);
}

#[test]
fn a_change_made_during_a_sync_stays_one_to_push() {
    let remote = empty();
    let mut a = Computer::new("during", "a");
    add(&mut a.be, "First");
    a.syncs(&remote);
    let state = read_state(&state_path(&a.db)).unwrap().unwrap();
    let found = [Snapshot {
        version: state.version.clone().unwrap(),
        path: PathBuf::new(),
    }];
    let mut tally = Tally::new(&a.db, state).by(By::Itself);
    may_go_on(&mut a.be, &mut tally).unwrap();
    add(&mut a.be, "While it looks");
    assert_eq!(has_news(&tally, &found).unwrap(), News::None);
    assert!(a.is_dirty());
    assert!(a.syncs(&remote));
}

#[test]
fn a_push_that_lost_the_race_takes_the_other_in_and_goes_again() {
    let remote = empty();
    let mut a = Computer::new("race", "a");
    let mut b = Computer::new("race", "b");
    a.syncs(&remote);
    b.syncs(&remote);
    add(&mut a.be, "From a");
    add(&mut b.be, "From b");
    assert!(a.syncs(&remote));
    assert!(b.syncs(&remote));
    assert!(!a.syncs(&remote));
    assert_eq!(titles(&mut a.be), ["From a", "From b"]);
}

/// A computer that is set up again with another passphrase does not lock the
/// others out, though it has nothing to merge.
#[test]
fn it_never_pushes_over_a_copy_that_it_cannot_open() {
    let remote = empty();
    let mut a = Computer::new("shut", "a");
    a.syncs(&remote);
    remote.snapshots.borrow_mut()[0].1 = b"sealed with something else".to_vec();
    add(&mut a.be, "New");
    let e = a.syncs_by(By::Itself, &remote).unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest, "{e}");
    assert_eq!(remote.pushes.borrow().len(), 1);
}

#[test]
fn it_does_not_start_a_new_copy_where_one_was() {
    let remote = empty();
    let mut a = Computer::new("gone", "a");
    add(&mut a.be, "Kept");
    a.syncs(&remote);
    remote.snapshots.borrow_mut().clear();
    let e = a.syncs_by(By::Itself, &remote).unwrap_err();
    assert!(e.message.contains("is gone"), "{e}");
    assert_eq!(e.code, ErrorCode::Internal, "a folder can come back");
    assert_eq!(remote.pushes.borrow().len(), 1, "nothing was put there");
    // A person who syncs by hand has seen it.
    assert!(a.syncs_by(By::Person, &remote).unwrap()["pushed"] == true);
    assert!(!a.syncs(&remote));
}

/// Two computers put a copy in the same place at once, and the cloud keeps one.
#[test]
fn a_change_that_the_cloud_lost_is_pushed_again() {
    let remote = empty();
    let mut a = Computer::new("lost", "a");
    let mut b = Computer::new("lost", "b");
    a.syncs(&remote);
    b.syncs(&remote);
    let before = remote.snapshots.borrow().clone();
    add(&mut a.be, "From a");
    a.syncs(&remote);
    *remote.snapshots.borrow_mut() = before;
    add(&mut b.be, "From b");
    b.syncs(&remote);
    assert!(a.syncs(&remote), "it is not in what is there now");
    assert!(!b.syncs(&remote));
    assert_eq!(titles(&mut b.be), ["From a", "From b"]);
}

#[test]
fn it_does_not_mix_a_store_that_was_replaced() {
    let remote = empty();
    let mut a = Computer::new("replaced", "a");
    add(&mut a.be, "Ours");
    a.syncs(&remote);
    let mut other = Computer::new("replaced", "other");
    add(&mut other.be, "Another life");
    std::fs::copy(state_path(&a.db), state_path(&other.db)).unwrap();
    let e = other.syncs_by(By::Itself, &remote).unwrap_err();
    assert!(e.message.contains("was replaced"), "{e}");
    assert_eq!(e.code, ErrorCode::BadRequest);
    assert_eq!(titles(&mut other.be), ["Another life"]);
    assert_eq!(remote.pushes.borrow().len(), 1);
}

/// A state of before D366 does not say what the remote holds.
#[test]
fn a_store_without_a_mark_is_compared_once() {
    let remote = Fake::new(vec![("v0".into(), snapshot_of(&["Theirs"]))]);
    let mut a = Computer::new("mark", "a");
    add(&mut a.be, "Ours");
    assert!(a.is_dirty());
    assert!(a.syncs(&remote));
    assert!(!a.is_dirty());
}

#[test]
fn a_sync_that_fails_after_the_merge_still_has_its_change_to_push() {
    let mut remote = Fake::new(vec![("v0".into(), snapshot_of(&["Theirs"]))]);
    let mut a = Computer::new("failing", "a");
    add(&mut a.be, "Ours");
    remote.fail_push = true;
    a.syncs_by(By::Itself, &remote).unwrap_err();
    assert!(a.is_dirty());
    remote.fail_push = false;
    assert!(a.syncs(&remote));
    assert!(!a.is_dirty());
}
