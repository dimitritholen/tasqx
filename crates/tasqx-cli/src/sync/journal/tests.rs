use super::*;
use crate::sync::tests::scratch;

/// A store with a connector folder holding `config.json`, a key and a state.
fn before(tag: &str) -> (PathBuf, PathBuf) {
    before_in(KeptIn::Own, tag)
}

fn before_in(kept_in: KeptIn, tag: &str) -> (PathBuf, PathBuf) {
    let store = scratch(tag).join("tasks.db");
    let connector = kept_in.dir(&store, "dir").unwrap();
    std::fs::create_dir_all(&connector).unwrap();
    std::fs::write(connector.join("config.json"), "A").unwrap();
    std::fs::write(connector.with_extension("setup"), "old id").unwrap();
    std::fs::write(key_path(&store), "old passphrase").unwrap();
    std::fs::write(state_path(&store), "old state").unwrap();
    (store, connector)
}

/// Every file a setup changes, changed.
fn change_all(store: &Path, connector: &Path) {
    std::fs::write(connector.join("config.json"), "B").unwrap();
    std::fs::write(connector.join("pulled.json"), "new").unwrap();
    std::fs::write(connector.with_extension("setup"), "new id").unwrap();
    std::fs::write(key_path(store), "new passphrase").unwrap();
    let state = serde_json::json!({ "own_connector": "dir", "setup": ID });
    std::fs::write(state_path(store), state.to_string()).unwrap();
}

/// That of each setup here.
const ID: &str = "the id of the setup";

fn begin(store: &Path) -> Journal {
    Journal::begin(store, "dir", ID).unwrap()
}

fn read(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn as_before(store: &Path, connector: &Path) -> bool {
    read(&connector.join("config.json")).as_deref() == Some("A")
        && !connector.join("pulled.json").exists()
        && read(&connector.with_extension("setup")).as_deref() == Some("old id")
        && read(&key_path(store)).as_deref() == Some("old passphrase")
        && read(&state_path(store)).as_deref() == Some("old state")
        && !journal_path(store).exists()
}

/// Review round 1: a write that reports an error after its rename has
/// changed the file, so the key and the state are put back like the rest.
#[test]
fn a_failed_step_puts_back_every_file_whatever_the_steps_reported() {
    let (store, connector) = before("journal-fail");
    let journal = begin(&store);
    assert!(journal_path(&store).is_file());
    change_all(&store, &connector);
    let e = journal.fail(ApiError::internal("the state write failed"));
    assert_eq!(e.message, "the state write failed");
    assert!(as_before(&store, &connector));
}

/// Review round 1: a setup killed between two writes is put back by whatever
/// takes the store's lock next.
#[test]
fn a_setup_killed_halfway_is_put_back_by_the_next_lock_holder() {
    let (store, connector) = before("journal-killed");
    let journal = begin(&store);
    change_all(&store, &connector);
    drop(journal);
    let _lock = SyncLock::store(&store, "nothing was synced").unwrap();
    assert!(as_before(&store, &connector));
}

/// Review round 1: one file that cannot be put back does not keep the others
/// from it, and the record stays for the next try.
#[test]
fn each_file_is_put_back_on_its_own_and_the_record_stays_until_all_are() {
    let (store, connector) = before("journal-each");
    let journal = begin(&store);
    change_all(&store, &connector);
    std::fs::remove_file(connector.join("config.json")).unwrap();
    std::fs::create_dir(connector.join("config.json")).unwrap();
    let e = journal.fail(ApiError::internal("it failed"));
    assert!(e
        .message
        .starts_with("it failed. What was there could not all"));
    assert!(e.message.contains("config.json"), "{}", e.message);
    assert_eq!(read(&key_path(&store)).as_deref(), Some("old passphrase"));
    assert_eq!(read(&state_path(&store)).as_deref(), Some("old state"));
    assert!(journal_path(&store).is_file(), "kept for the next try");

    std::fs::remove_dir(connector.join("config.json")).unwrap();
    let _lock = SyncLock::store(&store, "nothing was synced").unwrap();
    assert!(as_before(&store, &connector));
}

#[test]
fn a_first_setup_that_fails_leaves_nothing() {
    let store = scratch("journal-first").join("tasks.db");
    let connector = KeptIn::Own.dir(&store, "dir").unwrap();
    let journal = begin(&store);
    std::fs::create_dir_all(&connector).unwrap();
    change_all(&store, &connector);
    journal.fail(ApiError::internal("it failed"));
    let left: Vec<_> = std::fs::read_dir(&connector).unwrap().collect();
    assert!(left.is_empty(), "{left:?}");
    assert!(!key_path(&store).exists() && !state_path(&store).exists());
    assert!(!journal_path(&store).exists());
}

#[test]
fn a_record_that_does_not_parse_is_named_and_nothing_runs() {
    let (store, _) = before("journal-corrupt");
    std::fs::write(journal_path(&store), "{").unwrap();
    let e = SyncLock::store(&store, "nothing was synced").err().unwrap();
    assert!(e.message.contains("tasks.db.sync.setup"), "{}", e.message);
}

/// A setup by a tasqx up to 0.19.0, in the folder that stores share.
fn begin_shared(store: &Path) -> Journal {
    Journal::begin_in(KeptIn::Shared, store, "dir", None).unwrap()
}

/// Two stores in one directory that share one connector folder, which holds "A";
/// the setup of the first was killed after every write.
fn a_killed_beside_b(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
    let (a, connector) = before_in(KeptIn::Shared, tag);
    drop(begin_shared(&a));
    change_all(&a, &connector);
    let b = a.with_file_name("b.db");
    (a, b, connector)
}

/// What a command of `store` that uses the `dir` connector does first.
fn both_locks(store: &Path) -> (SyncLock, SyncLock) {
    let own = SyncLock::store(store, "nothing was synced").unwrap();
    let shared = SyncLock::connector(store, "dir", "nothing was synced").unwrap();
    (own, shared)
}

/// Task #249: the first store's record put its old settings back over a setup
/// the second store had finished since.
#[test]
fn a_killed_setup_is_not_put_back_over_a_later_setup_of_another_store() {
    let (a, b, connector) = a_killed_beside_b("journal-two-stores");
    {
        let _locks = both_locks(&b);
        let journal = begin_shared(&b);
        std::fs::write(connector.join("config.json"), "of b").unwrap();
        journal.finish().unwrap();
    }
    let _locks = both_locks(&a);
    let config = read(&connector.join("config.json"));
    assert_eq!(config.as_deref(), Some("of b"));
    assert_eq!(read(&key_path(&a)).as_deref(), Some("old passphrase"));
    assert_eq!(read(&state_path(&a)).as_deref(), Some("old state"));
    assert!(!journal_path(&a).exists());
}

/// Task #249: with both setups killed, the folder goes back to what it held
/// before the first, whichever store runs next.
#[test]
fn two_killed_setups_go_back_to_before_the_first_whichever_store_is_next() {
    for a_first in [true, false] {
        let (a, b, connector) = a_killed_beside_b(&format!("journal-both-{a_first}"));
        {
            let _locks = both_locks(&b);
            drop(begin_shared(&b));
            std::fs::write(connector.join("config.json"), "of b").unwrap();
            std::fs::write(key_path(&b), "of b").unwrap();
        }
        let order = if a_first { [&a, &b] } else { [&b, &a] };
        for store in order {
            drop(both_locks(store));
            let config = read(&connector.join("config.json"));
            assert_eq!(config.as_deref(), Some("A"), "a first: {a_first}");
        }
        assert!(as_before(&a, &connector), "a first: {a_first}");
        assert!(!key_path(&b).exists() && !journal_path(&b).exists());
    }
}

/// Task #249: another store's sync does not run on half-written settings. It
/// leaves the first store's own files to that store, and a record of another
/// connector alone.
#[test]
fn a_command_of_another_store_puts_back_only_the_shared_settings() {
    let (a, b, connector) = a_killed_beside_b("journal-shared-only");
    drop(SyncLock::connector(&b, "r2", "nothing was synced").unwrap());
    let config = || read(&connector.join("config.json"));
    assert_eq!(config().as_deref(), Some("B"), "not its connector");

    drop(both_locks(&b));
    assert_eq!(config().as_deref(), Some("A"));
    assert!(!connector.join("pulled.json").exists());
    assert_eq!(read(&key_path(&a)).as_deref(), Some("new passphrase"));
    drop(both_locks(&a));
    assert!(as_before(&a, &connector));
}

/// D374, review round 2: 0.18.0 knows no id, so its record says nothing about the
/// one that a store left there. Only a later version says that there was none.
#[test]
fn a_record_that_does_not_speak_of_an_id_leaves_it_alone() {
    for (says_none, id_after) in [(false, Some("new id")), (true, None)] {
        let (store, connector) = before_in(KeptIn::Shared, &format!("journal-no-id-{says_none}"));
        drop(begin_shared(&store));
        let path = journal_path(&store);
        let mut record: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let fields = record.as_object_mut().unwrap();
        fields.remove("setup_id").expect("this version says it");
        if says_none {
            fields.insert("setup_id".into(), serde_json::Value::Null);
        }
        std::fs::write(&path, record.to_string()).unwrap();
        change_all(&store, &connector);
        drop(both_locks(&store));
        assert_eq!(read(&connector.join("config.json")).as_deref(), Some("A"));
        assert_eq!(
            read(&connector.with_extension("setup")).as_deref(),
            id_after
        );
        assert!(!path.exists());
    }
}

/// D374, review round 2: the record stayed when its store was renamed, and
/// another store has the name now.
#[test]
fn a_record_is_not_put_back_over_the_connection_of_another_store() {
    let (store, connector) = before("journal-of-another");
    drop(begin(&store));
    change_all(&store, &connector);
    let theirs = r#"{"own_connector":"dir","setup":"of another store"}"#;
    std::fs::write(state_path(&store), theirs).unwrap();
    std::fs::write(key_path(&store), "their passphrase").unwrap();
    drop(SyncLock::store(&store, "nothing was synced").unwrap());
    assert_eq!(read(&state_path(&store)).as_deref(), Some(theirs));
    assert_eq!(read(&key_path(&store)).as_deref(), Some("their passphrase"));
    assert!(!journal_path(&store).exists());

    // Nor in a task file that does not sync.
    drop(begin(&store));
    std::fs::remove_file(state_path(&store)).unwrap();
    std::fs::remove_file(key_path(&store)).unwrap();
    drop(SyncLock::store(&store, "nothing was synced").unwrap());
    assert!(!state_path(&store).exists() && !key_path(&store).exists());
}

/// D374: a tasqx up to 0.19.0 puts back the record of any store beside its own. It
/// must not take the settings of one store for those that the stores share.
#[test]
fn an_older_tasqx_finds_no_connector_in_a_record_of_a_store_s_own_settings() {
    let (store, _) = before("journal-older");
    drop(begin(&store));
    let record = std::fs::read(journal_path(&store)).unwrap();
    let record: serde_json::Value = serde_json::from_slice(&record).unwrap();
    assert_eq!(record["own_connector"], "dir");
    assert!(record.get("connector").is_none(), "{record}");
}
