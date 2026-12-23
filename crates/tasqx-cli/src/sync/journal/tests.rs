use super::*;
use crate::sync::tests::scratch;

/// A store beside a connector folder holding `config.json`, a key and a state.
fn before(tag: &str) -> (PathBuf, PathBuf) {
    let dir = scratch(tag);
    let store = dir.join("tasks.db");
    let connector = dir.join("remotes").join("dir");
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
    std::fs::write(state_path(store), "new state").unwrap();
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
    let journal = Journal::begin(&store, "dir").unwrap();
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
    let journal = Journal::begin(&store, "dir").unwrap();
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
    let journal = Journal::begin(&store, "dir").unwrap();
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
    let dir = scratch("journal-first");
    let store = dir.join("tasks.db");
    let connector = dir.join("remotes").join("dir");
    let journal = Journal::begin(&store, "dir").unwrap();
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

/// Two stores in one directory, so with one connector folder, which holds "A";
/// the setup of the first was killed after every write.
fn a_killed_beside_b(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
    let (a, connector) = before(tag);
    drop(Journal::begin(&a, "dir").unwrap());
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
        let journal = Journal::begin(&b, "dir").unwrap();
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
            drop(Journal::begin(&b, "dir").unwrap());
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
