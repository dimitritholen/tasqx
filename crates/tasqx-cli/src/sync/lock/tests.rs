use super::*;
use crate::sync::tests::scratch;

#[test]
fn a_second_holder_waits_then_is_refused_and_gets_it_once_the_first_lets_go() {
    let store = scratch("lock").join("tasks.db");
    let first = SyncLock::store(&store, "nothing was synced").unwrap();
    let started = Instant::now();
    let wait = Duration::from_millis(200);
    let e = take(
        &lock_path(&store),
        Waits::of(wait),
        "x",
        "nothing was set up",
    )
    .err();
    let e = e.expect("held");
    assert!(started.elapsed() >= wait, "it waited");
    assert_eq!(e.code, ErrorCode::Conflict);
    assert!(e.is_retryable());
    assert!(e
        .message
        .ends_with("so nothing was set up; try again once it has"));
    drop(first);
    // Not at once: a child that another test starts right now has a copy of
    // every open file until it runs its program, and so of the lock (#269).
    take(
        &lock_path(&store),
        Waits::of(WAIT),
        "x",
        "nothing was set up",
    )
    .unwrap();
    assert!(lock_path(&store).is_file(), "the file stays");
}

/// D366: how an automatic sync hears that a person waits for its lock.
#[test]
fn whoever_waits_says_so_until_it_has_the_lock_or_gives_up() {
    let store = scratch("lock-turn").join("tasks.db");
    let turn = store.with_file_name("tasks.db.sync.turn");
    let lock = lock_path(&store);
    let held = SyncLock::store_by(By::Itself, &store, "x").unwrap();
    assert!(SyncLock::store_by(By::Itself, &store, "x").is_err());
    assert!(!turn.exists(), "one that does not wait says nothing");
    let waiting = {
        let store = store.clone();
        std::thread::spawn(move || SyncLock::store(&store, "nothing was synced"))
    };
    let started = Instant::now();
    while !turns::somebody_waits(&lock) {
        assert!(started.elapsed() < WAIT, "nobody said so");
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(held);
    let _theirs = waiting.join().unwrap().expect("it is their turn");
    assert!(!turns::somebody_waits(&lock), "nobody waits any more");
}

/// Review round 1 of D366: one that cannot stop halfway is waited for.
#[test]
fn a_busy_holder_gets_longer_and_one_that_is_not_does_not() {
    let store = scratch("lock-busy").join("tasks.db");
    let lock = lock_path(&store);
    let held = SyncLock::store_by(By::Itself, &store, "x").unwrap();
    let [short, long] = [100, 60_000].map(Duration::from_millis);
    let waits = Waits {
        any: short,
        busy: Some(long),
    };
    assert!(take(&lock, waits, "x", "y").is_err(), "it is not busy");

    let busy = turns::say_busy(std::slice::from_ref(&lock));
    assert!(turns::is_busy(&lock));
    assert!(take(&lock, Waits::of(short), "x", "y").is_err(), "a setup");
    let letting_go = std::thread::spawn(move || {
        std::thread::sleep(short * 5);
        drop((busy, held));
    });
    take(&lock, waits, "x", "y").expect("it was worth the wait");
    letting_go.join().unwrap();
    assert!(!turns::is_busy(&lock));
}

/// Review round 1: with `WAIT` at zero every other test still passed.
#[test]
fn a_lock_let_go_within_the_wait_is_taken_and_not_refused() {
    let store = scratch("lock-wait").join("tasks.db");
    let first = SyncLock::store(&store, "nothing was synced").unwrap();
    let letting_go = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        drop(first);
    });
    SyncLock::store(&store, "nothing was set up").expect("it waits for the holder");
    letting_go.join().unwrap();
}

#[test]
fn the_connector_lock_sits_beside_its_folder_and_is_one_for_two_stores() {
    let dir = scratch("lock-connector");
    let a = SyncLock::connector(&dir.join("a.db"), "dir", "nothing was set up").unwrap();
    assert!(dir.join("remotes").join("dir.lock").is_file());
    let path = dir.join("remotes").join("dir.lock");
    let e = take(&path, Waits::of(Duration::ZERO), "x", "nothing was set up").err();
    assert_eq!(e.expect("one lock for both").code, ErrorCode::Conflict);
    drop(a);
}

/// Review round 2: what came after the automatic sync, another sync by hand, was
/// waited for as if it were still that one.
#[test]
fn the_longer_wait_ends_when_the_holder_is_no_longer_busy() {
    let store = scratch("lock-calm").join("tasks.db");
    let lock = lock_path(&store);
    let _held = SyncLock::store_by(By::Itself, &store, "x").unwrap();
    let busy = turns::say_busy(std::slice::from_ref(&lock));
    let calm = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        // Before it: `take` can see that it is gone before this thread goes on.
        let calm_from = Instant::now();
        drop(busy);
        calm_from
    });
    let waits = Waits {
        any: Duration::from_millis(400),
        busy: Some(Duration::from_secs(8)),
    };
    let refused = take(&lock, waits, "x", "y").err().expect("it is held");
    let since = calm.join().unwrap().elapsed();
    assert!(since >= waits.any, "the usual wait, from then: {since:?}");
    assert!(since < Duration::from_secs(4), "{since:?}");
    assert_eq!(refused.code, ErrorCode::Conflict);
}
