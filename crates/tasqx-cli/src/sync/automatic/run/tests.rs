//! Two computers and a remote in memory, each synced as the daemon does it.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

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

    /// The same for the daemon, which `closed` stops.
    fn syncs_until(&mut self, closed: &Arc<AtomicBool>, remote: &Fake) -> Result<Value, ApiError> {
        let before = read_state(&state_path(&self.db)).unwrap().unwrap();
        let closed = Arc::clone(closed);
        let gate = Arc::new(Gate::new(move || closed.load(Ordering::SeqCst)));
        let tally = Tally::new(&self.db, before).by(By::Itself);
        let mut tally = tally.through(&gate);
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
        self.links_the_doc_to_the_project();
    }

    /// Both ends are rows that each computer has under an id of its own.
    fn links_the_doc_to_the_project(&mut self) {
        let doc = self.export()["docs"][0]["id"].clone();
        let link = json!({
            "from": format!("memory:{}", doc.as_str().unwrap()),
            "to": "project:garden",
            "relation": "references",
        });
        self.be.call("link.add", &link).unwrap();
    }

    fn export(&mut self) -> Value {
        self.be.call("store.export", &json!({})).unwrap()
    }

    /// How many of `section` it has.
    fn count(&mut self, section: &str) -> usize {
        self.export()[section].as_array().unwrap().len()
    }
}

/// One thing of each kind that a person or an agent makes, and where an export
/// has it.
const KINDS: [(&str, &str, &str); 4] = [
    ("projects", "project.create", r#"{"name": "local-late"}"#),
    ("docs", "memory.add", r#"{"title": "Late", "body": "x"}"#),
    ("notes", "note.add", r#"{"body": "late"}"#),
    (
        "links",
        "link.add",
        r#"{"from": "task:1", "to": "task:2", "relation": "references"}"#,
    ),
];

/// Two computers that hold the same two tasks and are at rest.
fn at_rest(world: &str, remote: &Fake) -> (Computer, Computer) {
    let mut a = Computer::new(world, "a");
    let mut b = Computer::new(world, "b");
    add(&mut a.be, "One");
    add(&mut a.be, "Two");
    a.syncs(remote);
    b.syncs(remote);
    assert!(!a.syncs(remote) && !b.syncs(remote));
    (a, b)
}

/// Review round 1: only what the merge itself wrote is no change of ours.
#[test]
fn a_change_of_any_kind_during_an_incoming_pull_is_still_sent() {
    for (section, method, params) in KINDS {
        let remote = empty();
        let (mut a, mut b) = at_rest(&format!("late-{section}"), &remote);
        add(&mut b.be, "From b");
        assert!(b.syncs(&remote));
        let db = a.db.clone();
        *remote.after_pull.borrow_mut() = Some(Box::new(move || {
            let here = tasqx_core::Engine::open(db.to_str().unwrap()).unwrap();
            let params = serde_json::from_str(params).unwrap();
            Backend::Local(here).call(method, &params).unwrap();
        }));
        let before = b.count(section);
        a.syncs(&remote);
        if a.is_dirty() {
            a.syncs(&remote);
        }
        b.syncs(&remote);
        assert_eq!(b.count(section), before + 1, "{section}");
        assert!(!a.syncs(&remote) && !b.syncs(&remote), "{section}: at rest");
    }
}

/// Review round 1: a cloud client puts an older copy back.
#[test]
fn a_change_of_any_kind_that_the_cloud_lost_is_sent_again() {
    for (section, method, params) in KINDS {
        let remote = empty();
        let (mut a, mut b) = at_rest(&format!("undone-{section}"), &remote);
        let older = remote.snapshots.borrow().clone();
        let params = serde_json::from_str(params).unwrap();
        a.be.call(method, &params).unwrap();
        assert!(a.syncs(&remote));
        *remote.snapshots.borrow_mut() = older;
        let before = b.count(section);
        assert!(a.syncs(&remote), "{section} is not in what is there now");
        b.syncs(&remote);
        assert_eq!(b.count(section), before + 1, "{section}");
        assert!(!a.syncs(&remote) && !b.syncs(&remote), "{section}: at rest");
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

/// Review round 1: it was turned off, or a person came, while it pulled.
#[test]
fn nothing_is_merged_or_sent_once_it_has_to_give_way() {
    let remote = empty();
    let (mut a, mut b) = at_rest("gives-way", &remote);
    let turn_off_during_the_pull = || {
        let closed = Arc::new(AtomicBool::new(false));
        let close = Arc::clone(&closed);
        let hook = move || close.store(true, Ordering::SeqCst);
        *remote.after_pull.borrow_mut() = Some(Box::new(hook));
        closed
    };
    let pushes = remote.pushes.borrow().len();
    add(&mut a.be, "Mine");
    let gone = a.syncs_until(&turn_off_during_the_pull(), &remote);
    assert_eq!(gone.unwrap_err().code, ErrorCode::Conflict);
    assert_eq!(remote.pushes.borrow().len(), pushes, "nothing was sent");
    assert!(a.is_dirty(), "it is still to be sent");

    assert!(a.syncs(&remote));
    let gone = b.syncs_until(&turn_off_during_the_pull(), &remote);
    assert_eq!(gone.unwrap_err().code, ErrorCode::Conflict);
    assert!(!titles(&mut b.be).contains(&"Mine".to_string()));
    b.syncs(&remote);
    assert!(titles(&mut b.be).contains(&"Mine".to_string()));
}

/// A push that has begun is seen through.
#[test]
fn a_push_that_has_begun_is_finished_and_written_down() {
    let remote = empty();
    let mut a = Computer::new("begun", "a");
    add(&mut a.be, "Mine");
    let closed = Arc::new(AtomicBool::new(false));
    let close = Arc::clone(&closed);
    let hook: crate::sync::tests::Hook = Box::new(move |_| close.store(true, Ordering::SeqCst));
    *remote.before_push.borrow_mut() = Some(hook);
    assert_eq!(a.syncs_until(&closed, &remote).unwrap()["pushed"], true);
    assert!(!a.is_dirty());
}

#[test]
fn a_push_that_lost_the_race_takes_the_other_in_and_goes_again() {
    let remote = empty();
    let mut a = Computer::new("race", "a");
    let mut b = Computer::new("race", "b");
    a.syncs(&remote);
    b.syncs(&remote);
    add(&mut b.be, "From b");
    assert!(b.syncs(&remote));
    let theirs = remote.snapshots.borrow()[0].1.clone();
    // B's push gets in between A's pull and A's push.
    remote.snapshots.borrow_mut()[0].0 = "before-b".into();
    let mut theirs = Some(vec![("b-was-first".to_string(), theirs)]);
    *remote.before_push.borrow_mut() = Some(Box::new(move |snapshots| {
        if let Some(theirs) = theirs.take() {
            *snapshots = theirs;
        }
    }));
    add(&mut a.be, "From a");
    let did = a.syncs_by(By::Itself, &remote).unwrap();
    assert_eq!(
        (&did["pushed"], &did["attempts"]),
        (&json!(true), &json!(2)),
        "{did}"
    );
    assert_eq!(titles(&mut a.be), ["From a", "From b"]);
    b.syncs(&remote);
    assert_eq!(titles(&mut b.be), ["From a", "From b"]);
    assert!(!a.syncs(&remote) && !b.syncs(&remote));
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

/// Review round 2: the same two stores as in `two_computers_come_to_rest`, with
/// one file that each names in its own way (D340).
#[test]
fn two_spellings_of_one_source_come_to_rest() {
    let remote = empty();
    let mut both = ["a", "b"].map(|name| Computer::new("spelled", name));
    let spellings = ["//?/C:/review/guide.md", "c:/review/guide.md"];
    for (one, source) in both.iter_mut().zip(spellings) {
        let project = json!({ "name": "garden" });
        one.be.call("project.create", &project).unwrap();
        let doc = json!({ "title": "Guide", "body": "x", "source": source });
        one.be.call("memory.add", &doc).unwrap();
        one.links_the_doc_to_the_project();
    }
    let [a, b] = &mut both;
    assert!(a.syncs(&remote) && b.syncs(&remote));
    assert!(!a.syncs(&remote), "a only takes it in");
    for round in 0..3 {
        assert!(!a.syncs(&remote) && !b.syncs(&remote), "round {round}");
    }
    assert_eq!((a.count("docs"), b.count("docs")), (1, 1));
}

/// Review round 2: the link came back from the computer that had not removed it.
#[test]
fn a_removed_link_to_a_joined_project_is_not_sent_again() {
    let remote = empty();
    let mut a = Computer::new("unlinked", "a");
    let mut b = Computer::new("unlinked", "b");
    a.lives("a");
    b.lives("b");
    assert!(a.syncs(&remote) && b.syncs(&remote) && !a.syncs(&remote));
    let link = b.export()["links"][0]["id"].clone();
    b.be.call("link.remove", &json!({ "id": link })).unwrap();
    assert!(b.syncs(&remote));
    assert!(!a.syncs(&remote), "a has nothing to send");
    assert_eq!((a.count("links"), b.count("links")), (0, 0));
    assert!(!b.syncs(&remote));
}
