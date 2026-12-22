use std::cell::RefCell;

use serde_json::json;
use tasqx_core::{Engine, ErrorCode};

use super::run_loop::{Remote, MAX_ATTEMPTS};
use super::state::State;
use super::*;
use serde_json::Value;
use std::path::{Path, PathBuf};
use tasqx_core::remote::{PushOutcome, Snapshot};

pub(super) fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tasqx-sync-unit-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A store on disk, as the command would have it.
pub(super) fn store(dir: &Path, name: &str) -> Backend {
    let path = dir.join(format!("{name}.db"));
    Backend::Local(Engine::open(path.to_str().unwrap()).unwrap())
}

fn add(be: &mut Backend, title: &str) {
    if be.call("project.list", &json!({})).unwrap()["projects"]
        .as_array()
        .unwrap()
        .is_empty()
    {
        be.call("project.create", &json!({"name": "home"})).unwrap();
    }
    be.call("task.add", &json!({"title": title})).unwrap();
}

pub(super) fn titles(be: &mut Backend) -> Vec<String> {
    let mut t: Vec<String> = be.call("store.export", &json!({})).unwrap()["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["title"].as_str().unwrap().to_string())
        .collect();
    t.sort();
    t
}

/// The state a store has right after its setup.
fn set_up() -> State {
    State {
        connector: "fake".into(),
        version: None,
        synced_at: None,
        renumbered: None,
    }
}

/// A sync about to begin on the store `a.db` in `dir`.
fn tally(dir: &Path) -> Tally {
    Tally::new(&dir.join("a.db"), set_up())
}

const PASSPHRASE: &str = "correct horse battery staple";

/// Every machine in these tests shares one passphrase, at the cheapest
/// Argon2 cost so a debug build does not spend seconds per seal.
fn key() -> SyncKey {
    SyncKey::cheap(PASSPHRASE)
}

/// What a connector would hold for this document.
fn sealed(doc: &[u8]) -> Vec<u8> {
    seal::seal(&key(), doc).unwrap()
}

/// The export document another machine would have pushed, holding these
/// tasks, before it is sealed.
pub(super) fn document_of(titles: &[&str]) -> Vec<u8> {
    let mut other = Backend::Local(Engine::open_in_memory().unwrap());
    for t in titles {
        add(&mut other, t);
    }
    serde_json::to_vec(&other.call("store.export", &json!({})).unwrap()).unwrap()
}

/// The same, as the connector holds it.
fn snapshot_of(titles: &[&str]) -> Vec<u8> {
    sealed(&document_of(titles))
}

type Hook = Box<dyn FnMut(&mut Vec<(String, Vec<u8>)>)>;

/// An in-memory remote. `snapshots` is what a pull returns, first = HEAD.
/// `before_push` runs inside every push, before the version check — the
/// seat of another machine racing this one.
struct Fake {
    snapshots: RefCell<Vec<(String, Vec<u8>)>>,
    pushes: RefCell<Vec<Option<String>>>,
    next: RefCell<u32>,
    before_push: RefCell<Option<Hook>>,
    fail_push: bool,
}

impl Fake {
    fn new(snapshots: Vec<(String, Vec<u8>)>) -> Fake {
        Fake {
            snapshots: RefCell::new(snapshots),
            pushes: RefCell::new(Vec::new()),
            next: RefCell::new(0),
            before_push: RefCell::new(None),
            fail_push: false,
        }
    }
}

impl Remote for Fake {
    fn pull(&self, out_dir: &Path) -> Result<Vec<Snapshot>, remote::Error> {
        std::fs::create_dir_all(out_dir).unwrap();
        // A fixed file name per slot, as tasqx-remote-r2 writes one: a
        // reused directory would hand back the previous attempt's bytes.
        let mut out = Vec::new();
        for (i, (version, bytes)) in self.snapshots.borrow().iter().enumerate() {
            let path = out_dir.join(format!("snapshot-{i}"));
            assert!(!path.exists(), "every attempt pulls into a fresh directory");
            std::fs::write(&path, bytes).unwrap();
            out.push(Snapshot {
                version: version.clone(),
                path,
            });
        }
        Ok(out)
    }

    fn push(&self, in_path: &Path, expected: Option<&str>) -> Result<PushOutcome, remote::Error> {
        self.pushes.borrow_mut().push(expected.map(str::to_string));
        if self.fail_push {
            return Err(remote::Error::Failed {
                program: "tasqx-remote-fake".into(),
                verb: "push",
                code: Some(1),
                stderr: "the link dropped".into(),
            });
        }
        if let Some(hook) = self.before_push.borrow_mut().as_mut() {
            hook(&mut self.snapshots.borrow_mut());
        }
        let head = self.snapshots.borrow().first().map(|s| s.0.clone());
        if head.as_deref() != expected {
            return Ok(PushOutcome::Conflict);
        }
        let mut n = self.next.borrow_mut();
        *n += 1;
        let version = format!("v{n}");
        let bytes = std::fs::read(in_path).unwrap();
        *self.snapshots.borrow_mut() = vec![(version.clone(), bytes)];
        Ok(PushOutcome::Pushed { version })
    }
}

#[test]
fn an_empty_remote_is_pushed_to_with_no_expected_version() {
    let dir = scratch("empty");
    let mut be = store(&dir, "a");
    add(&mut be, "Water the plants");
    let fake = Fake::new(Vec::new());
    let done = run_loop(&mut be, &fake, &dir, &key(), &mut tally(&dir)).unwrap();
    assert!(done.pushed);
    assert_eq!(done.attempts, 1);
    assert_eq!(*fake.pushes.borrow(), vec![None]);
    assert_eq!(done.version, "v1");
}

/// #1127: a doc added and removed before the first sync leaves the export
/// withholding its `memory.add` (D197), so `dropped_events` is nonzero on
/// the store that did it and zero on one that only merged the removal.
/// Two machines holding the same data must still agree they are in sync
/// rather than push at each other forever.
#[test]
fn a_removed_doc_s_dropped_events_do_not_keep_two_stores_pushing() {
    let dir = scratch("dropped");
    let mut a = store(&dir, "a");
    let mut b = store(&dir, "b");
    add(&mut a, "From a");
    let doc = a
        .call(
            "memory.add",
            &json!({"title": "Scratch", "body": "gone soon"}),
        )
        .unwrap();
    a.call("memory.remove", &json!({"id": doc["id"]})).unwrap();
    let dropped =
        |be: &mut Backend| be.call("store.export", &json!({})).unwrap()["dropped_events"].clone();
    assert!(
        dropped(&mut a).as_i64().unwrap() > 0,
        "the setup must drop an event"
    );

    let fake = Fake::new(Vec::new());
    run_loop(&mut a, &fake, &dir, &key(), &mut tally(&dir)).unwrap();
    // B merges A's snapshot first, so both share one project row.
    run_loop(&mut b, &fake, &dir, &key(), &mut tally(&dir)).unwrap();
    assert_eq!(dropped(&mut b), json!(0), "B never saw the doc's add");
    add(&mut b, "From b");
    let mut pushes = Vec::new();
    for _ in 0..3 {
        for be in [&mut a, &mut b] {
            pushes.push(
                run_loop(be, &fake, &dir, &key(), &mut tally(&dir))
                    .unwrap()
                    .pushed,
            );
        }
    }
    // One round to converge; the last round must push nothing.
    assert_eq!(pushes[4..], [false, false], "never settled: {pushes:?}");
    assert_eq!(titles(&mut a), titles(&mut b));
}

#[test]
fn every_snapshot_is_merged_and_the_push_expects_the_first() {
    let dir = scratch("every");
    let mut be = store(&dir, "a");
    add(&mut be, "Local");
    let fake = Fake::new(vec![
        ("head".into(), snapshot_of(&["From head"])),
        ("copy".into(), snapshot_of(&["From a conflict copy"])),
    ]);
    let mut tally = tally(&dir);
    run_loop(&mut be, &fake, &dir, &key(), &mut tally).unwrap();
    assert_eq!(
        titles(&mut be),
        ["From a conflict copy", "From head", "Local"]
    );
    assert_eq!(*fake.pushes.borrow(), vec![Some("head".to_string())]);
    assert_eq!(tally.snapshots, 2);
    assert_eq!(tally.tasks_new, 2);
}

#[test]
fn a_remote_that_already_holds_this_store_is_not_pushed_to() {
    let dir = scratch("same");
    let mut be = store(&dir, "a");
    add(&mut be, "Local");
    let mine = serde_json::to_vec(&be.call("store.export", &json!({})).unwrap()).unwrap();
    // Sealed afresh: another salt and nonce than any seal of this store
    // would draw, so only the OPENED documents can compare equal.
    let fake = Fake::new(vec![("head".into(), sealed(&mine))]);
    let done = run_loop(&mut be, &fake, &dir, &key(), &mut tally(&dir)).unwrap();
    assert!(!done.pushed);
    assert_eq!(done.version, "head");
    assert!(fake.pushes.borrow().is_empty());
}

#[test]
fn a_conflict_starts_over_from_the_pull_and_merges_what_raced_in() {
    let dir = scratch("retry");
    let mut be = store(&dir, "a");
    add(&mut be, "Local");
    let fake = Fake::new(vec![("v0".into(), snapshot_of(&["Theirs"]))]);
    let raced = snapshot_of(&["Theirs, later"]);
    let mut once = Some(raced);
    *fake.before_push.borrow_mut() = Some(Box::new(move |snaps| {
        if let Some(bytes) = once.take() {
            *snaps = vec![("raced".into(), bytes)];
        }
    }));
    let done = run_loop(&mut be, &fake, &dir, &key(), &mut tally(&dir)).unwrap();
    assert!(done.pushed);
    assert_eq!(done.attempts, 2);
    assert_eq!(
        *fake.pushes.borrow(),
        vec![Some("v0".to_string()), Some("raced".to_string())]
    );
    assert_eq!(titles(&mut be), ["Local", "Theirs", "Theirs, later"]);
    // What landed on the remote is this store, all three tasks of it.
    let pushed: Value =
        serde_json::from_slice(&key().open(&fake.snapshots.borrow()[0].1).unwrap()).unwrap();
    assert_eq!(pushed["tasks"].as_array().unwrap().len(), 3);
}

#[test]
fn a_remote_that_keeps_moving_fails_after_three_attempts_and_keeps_the_merges() {
    let dir = scratch("persistent");
    let mut be = store(&dir, "a");
    add(&mut be, "Local");
    let fake = Fake::new(vec![("v0".into(), snapshot_of(&["Theirs"]))]);
    let mut n = 0;
    *fake.before_push.borrow_mut() = Some(Box::new(move |snaps| {
        n += 1;
        let bytes = snaps[0].1.clone();
        *snaps = vec![(format!("moved{n}"), bytes)];
    }));
    let err = run_loop(&mut be, &fake, &dir, &key(), &mut tally(&dir)).unwrap_err();
    assert_eq!(err.code, tasqx_core::ErrorCode::Conflict, "{err}");
    assert!(err.message.contains("run `tasqx sync` again"), "{err}");
    assert_eq!(fake.pushes.borrow().len(), MAX_ATTEMPTS as usize);
    assert_eq!(titles(&mut be), ["Local", "Theirs"], "the merge is kept");
}

#[test]
fn a_push_that_fails_records_nothing_and_keeps_only_the_merge() {
    let dir = scratch("failed");
    let db = dir.join("a.db");
    let mut be = Backend::Local(Engine::open(db.to_str().unwrap()).unwrap());
    add(&mut be, "Local");
    let mut fake = Fake::new(vec![("v0".into(), snapshot_of(&["Theirs"]))]);
    fake.fail_push = true;
    let mut tally = tally(&dir);
    let err = run_loop(&mut be, &fake, &dir, &key(), &mut tally).unwrap_err();
    assert_eq!(err.code, tasqx_core::ErrorCode::Internal, "{err}");
    // Merged and kept, so what it renumbered is known to the caller.
    let [moved] = tally.renumbered.changed.tasks.as_slice() else {
        panic!("{:?}", tally.renumbered);
    };
    assert_eq!((&moved["from"], &moved["to"]), (&json!(1), &json!(2)));
    assert!(err.message.contains("the link dropped"), "{err}");
    assert_eq!(titles(&mut be), ["Local", "Theirs"]);
    let state = read_state(&state_path(&db)).unwrap().unwrap();
    assert_eq!((state.version, state.synced_at), (None, None), "no sync");
    assert_eq!(
        fake.snapshots.borrow()[0].0,
        "v0",
        "the remote is untouched"
    );
}

/// The merge stays when the push after it fails, so the next sync has nothing
/// to say of it: the failed one says where the new numbers can be read.
#[test]
fn a_sync_that_fails_after_the_merge_keeps_and_points_at_the_new_numbers() {
    let dir = scratch("failed-renumbered");
    let mut be = store(&dir, "a");
    add(&mut be, "Local");
    let db = dir.join("a.db");
    let mut fake = Fake::new(vec![("v0".into(), snapshot_of(&["Theirs"]))]);
    fake.fail_push = true;
    let mut sync = |fake: &Fake, before: State| {
        let mut tally = Tally::new(&db, before);
        let ended = run_loop(&mut be, fake, &dir, &key(), &mut tally);
        finish(&mut be, ended, tally)
    };
    let err = sync(&fake, set_up()).unwrap_err();
    assert!(err.message.starts_with("sync: "), "{err}");
    assert!(err.message.contains("the link dropped"), "{err}");
    let says = "gave 1 task another number here: `tasqx sync --status` names them";
    assert!(err.message.contains(says), "{err}");
    assert_eq!(err.data.unwrap()["renumbered"][0]["title"], "Theirs");
    let kept = read_state(&state_path(&db)).unwrap().unwrap();
    let last = kept.renumbered.clone().expect("recorded");
    assert_eq!(last.changed.tasks[0]["to"], 2);
    assert_eq!(kept.synced_at, None, "it is no sync");

    fake.fail_push = false;
    let after = sync(&fake, kept).unwrap();
    assert_eq!(after.get("renumbered"), None, "known by now: {after}");
    let state = read_state(&state_path(&db)).unwrap().unwrap();
    assert_eq!(state.renumbered, Some(last), "still the last one");
}

/// The error may be a daemon's, whose `data` this process does not choose.
#[test]
fn an_error_whose_data_is_no_object_still_gives_the_tasks() {
    let dir = scratch("odd-data");
    let mut be = store(&dir, "a");
    add(&mut be, "Local");
    let export = be.call("store.export", &json!({})).unwrap();
    let mut tally = tally(&dir);
    let moved = json!({"id": export["tasks"][0]["id"], "from": 7, "to": 1});
    tally.renumbered.add(&json!({ "renumbered": [moved] }));
    let odd = ApiError::new(ErrorCode::Internal, "odd", Some(json!("text")));
    let said = finish(&mut be, Err(odd), tally).unwrap_err();
    assert_eq!(said.data.unwrap()["renumbered"][0]["title"], "Local");
}

/// Two snapshots that each renumber one task, in one sync: one record holds
/// both, in place of an earlier sync's.
#[test]
fn every_merge_of_one_sync_adds_to_one_record() {
    let dir = scratch("one-record");
    let mut be = store(&dir, "a");
    add(&mut be, "Local");
    let fake = Fake::new(vec![
        ("head".into(), snapshot_of(&["From head"])),
        ("copy".into(), snapshot_of(&["From a copy"])),
    ]);
    let earlier = json!({"renumbered": [{"id": "t", "from": 8, "to": 9}]});
    let before = State {
        renumbered: Some(renumbered::Renumbered::now(changed::Changed::read(
            &earlier,
        ))),
        ..set_up()
    };
    let mut tally = Tally::new(&dir.join("a.db"), before);
    let ended = run_loop(&mut be, &fake, &dir, &key(), &mut tally);
    finish(&mut be, ended, tally).unwrap();
    let state = read_state(&state_path(&dir.join("a.db"))).unwrap().unwrap();
    let kept = state.renumbered.unwrap().changed.tasks;
    let to: Vec<_> = kept.iter().map(|m| m["to"].as_i64().unwrap()).collect();
    assert_eq!(to, [2, 3], "{kept:?}");
}

/// A second merge puts the only task that moved back on the number it came
/// with. Nothing changed in the end, so the earlier sync's record is back.
#[test]
fn a_sync_that_changed_no_number_in_the_end_leaves_the_earlier_record() {
    let dir = scratch("folded");
    let earlier = json!({"renumbered": [{"id": "e", "from": 8, "to": 9}]});
    let earlier = renumbered::Renumbered::now(changed::Changed::read(&earlier));
    let before = State {
        renumbered: Some(earlier.clone()),
        ..set_up()
    };
    let mut record = Tally::new(&dir.join("a.db"), before).renumbered;
    let on_disk = || {
        let state = read_state(&state_path(&dir.join("a.db"))).unwrap().unwrap();
        state.renumbered.unwrap()
    };
    record.add(&json!({"renumbered": [{"id": "t", "from": 1, "to": 2}]}));
    assert_eq!(on_disk().changed.tasks[0]["to"], 2);
    let fold = json!({"dropped": 2, "dropped_id": "t", "kept": 1, "kept_id": "k"});
    record.add(&json!({ "deduplicated": [fold] }));
    assert!(record.changed.is_empty());
    assert_eq!(on_disk(), earlier);
}

#[test]
fn working_directories_are_gone_after_a_sync() {
    let dir = scratch("clean");
    let mut be = store(&dir, "a");
    add(&mut be, "Local");
    let work = dir.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let fake = Fake::new(vec![("v0".into(), snapshot_of(&["Theirs"]))]);
    run_loop(&mut be, &fake, &work, &key(), &mut tally(&dir)).unwrap();
    assert_eq!(std::fs::read_dir(&work).unwrap().count(), 0);
}

#[test]
fn a_snapshot_that_is_not_an_export_is_refused_by_version() {
    let dir = scratch("junk");
    let mut be = store(&dir, "a");
    let fake = Fake::new(vec![("v9".into(), sealed(b"{\"nope\": 1}"))]);
    let err = run_loop(&mut be, &fake, &dir, &key(), &mut tally(&dir)).unwrap_err();
    assert!(err.message.contains("v9"), "{err}");
    assert!(fake.pushes.borrow().is_empty());
}

#[test]
fn what_is_pushed_is_sealed_and_holds_no_plaintext() {
    let dir = scratch("sealed");
    let mut be = store(&dir, "a");
    add(&mut be, "Renew the passport");
    let fake = Fake::new(Vec::new());
    run_loop(&mut be, &fake, &dir, &key(), &mut tally(&dir)).unwrap();
    let blob = fake.snapshots.borrow()[0].1.clone();
    assert!(
        !blob.windows(8).any(|w| w == b"passport"),
        "no title in clear"
    );
    assert!(serde_json::from_slice::<Value>(&blob).is_err(), "not JSON");
    let opened: Value = serde_json::from_slice(&key().open(&blob).unwrap()).unwrap();
    assert_eq!(opened["tasks"][0]["title"], "Renew the passport");
}

/// A snapshot that will not open stops the sync before ANY snapshot of
/// the pull is merged — even one that would have opened — and nothing is
/// pushed.
fn refused_before_any_merge(tag: &str, bad: Vec<u8>) -> ApiError {
    let dir = scratch(tag);
    let mut be = store(&dir, "a");
    add(&mut be, "Local");
    let fake = Fake::new(vec![
        ("good".into(), snapshot_of(&["Theirs"])),
        ("bad".into(), bad),
    ]);
    let err = run_loop(&mut be, &fake, &dir, &key(), &mut tally(&dir)).unwrap_err();
    assert_eq!(err.code, tasqx_core::ErrorCode::BadRequest, "{err}");
    assert!(err.message.contains("bad"), "names the version: {err}");
    assert!(err.message.contains("nothing"), "{err}");
    assert_eq!(titles(&mut be), ["Local"], "nothing merged");
    assert!(fake.pushes.borrow().is_empty(), "nothing pushed");
    err
}

#[test]
fn a_snapshot_under_another_passphrase_is_refused_before_any_merge() {
    let other = seal::seal(&SyncKey::cheap("another passphrase"), &document_of(&["X"]));
    let err = refused_before_any_merge("wrongpass", other.unwrap());
    assert!(
        err.message.contains("passphrase"),
        "the likely cause: {err}"
    );
}

#[test]
fn a_snapshot_with_a_flipped_byte_is_refused_before_any_merge() {
    let mut blob = snapshot_of(&["X"]);
    let mid = blob.len() / 2;
    blob[mid] ^= 0x80;
    let err = refused_before_any_merge("flipped", blob);
    assert!(err.message.contains("altered"), "{err}");
}

#[test]
fn a_truncated_snapshot_is_refused_before_any_merge() {
    let mut blob = snapshot_of(&["X"]);
    blob.truncate(blob.len() - 20);
    let err = refused_before_any_merge("truncated", blob);
    assert!(err.message.contains("truncated"), "{err}");
}

#[test]
fn a_plaintext_snapshot_is_refused_before_any_merge() {
    let err = refused_before_any_merge("plain", document_of(&["X"]));
    assert!(err.message.contains("not encrypted"), "{err}");
}
