use super::*;
use std::sync::Mutex;

fn mint(source: &Mutex<IdSource>, at: Timestamp) -> uuid::Uuid {
    v7_at(source, || at).0
}

#[test]
fn an_unset_or_blank_pin_leaves_the_wall_clock_alone() {
    assert_eq!(pinned(None), Ok(None));
    assert_eq!(pinned(Some("")), Ok(None));
    assert_eq!(pinned(Some("   ")), Ok(None));
}

#[test]
fn a_pinned_instant_is_the_instant_it_names() {
    let ts = pinned(Some("2026-09-16T09:00:00Z")).unwrap().unwrap();
    assert_eq!(ts.to_string(), "2026-09-16T09:00:00Z");
    // Whitespace comes free with `VAR=$(date ...)` in a capture script.
    assert_eq!(pinned(Some("  2026-09-16T09:00:00Z\n")).unwrap(), Some(ts));
    // An offset spelling names the same instant as its UTC one.
    assert_eq!(pinned(Some("2026-09-16T11:00:00+02:00")).unwrap(), Some(ts));
}

/// The error text is the CLI's to print — it exits 2 on it — so it names
/// the variable and quotes the value it could not read.
#[test]
fn an_unparsable_pin_is_an_error_that_quotes_the_value() {
    for bad in ["tomorrow", "2026-09-16", "2026-09-16 09:00:00", "now"] {
        assert_eq!(
            pinned(Some(bad)).unwrap_err(),
            format!("tasqx: TASQX_NOW is not an RFC 3339 instant: {bad}"),
            "{bad:?}"
        );
    }
}

/// A pinned id carries the PIN's millisecond, and a burst of them still
/// climbs.
///
/// Both halves matter and they pull against each other. The first is the
/// fix: `event_id_floor` derives the `event.list {from}` bound from a `ts`
/// instant and compares it to `id`, so an id minted off the wall clock while
/// `ts` follows a future pin sorts below its own window and the row vanishes
/// from a bounded read. The second is what a naive fix would have broken:
/// with the clock frozen, every id in the run shares one millisecond, so
/// without a counter their order would be the order of their random bits —
/// and D142 orders annotations and measurements by `id` alone.
#[test]
fn a_pinned_id_carries_the_pin_and_a_burst_of_them_still_climbs() {
    let pin: Timestamp = "2030-01-01T00:00:00Z".parse().unwrap();
    let source = Mutex::new(IdSource::new());
    let ids: Vec<String> = (0..64).map(|_| mint(&source, pin).to_string()).collect();

    assert_eq!(millis(&ids[0]), pin.as_millisecond(), "{}", ids[0]);
    assert_climbs(&ids);
    let last = ids.last().unwrap();
    assert_eq!(millis(last), pin.as_millisecond(), "the 64th id drifted");
}

/// The Unix milliseconds in the first 48 bits of a v7.
fn millis(id: &str) -> i64 {
    i64::from_str_radix(&(id[..8].to_string() + &id[9..13]), 16).unwrap()
}

fn assert_climbs(ids: &[String]) {
    for pair in ids.windows(2) {
        assert!(pair[0] < pair[1], "an id went back: {pair:?}");
    }
}

/// Steps of a few milliseconds around the edge of a second, back and on
/// again. `uuid` before 1.27 joined the old second to the new fraction here,
/// and the id after it went back by almost a second.
#[test]
fn ids_climb_when_the_clock_steps_back_over_the_edge_of_a_second() {
    let edge = 1_800_000_000_000_i64;
    let source = Mutex::new(IdSource::new());
    let ids: Vec<String> = [0, 1, -1, 2, -2, 3, -900, 4, -995, 5, 999, 1_001]
        .iter()
        .map(|step| Timestamp::from_millisecond(edge + step).unwrap())
        .map(|at| mint(&source, at).to_string())
        .collect();
    assert_climbs(&ids);
}

/// Both sides of the bound: a step back of exactly [`HOLD_MILLIS`] still
/// climbs, one millisecond more starts again from the clock.
#[test]
fn ids_climb_through_a_step_back_of_the_bound_and_restart_past_it() {
    let at = |ms: i64| Timestamp::from_millisecond(1_800_000_000_000 + ms).unwrap();
    let hold = i64::try_from(HOLD_MILLIS).unwrap();

    let source = Mutex::new(IdSource::new());
    let within = [mint(&source, at(hold)), mint(&source, at(0))];
    assert!(within[0] < within[1], "{within:?}");
    assert_eq!(millis(&within[1].to_string()), at(hold).as_millisecond());

    let source = Mutex::new(IdSource::new());
    let past = [mint(&source, at(hold + 1)), mint(&source, at(0))];
    assert!(past[0] > past[1], "{past:?}");
    assert_eq!(millis(&past[1].to_string()), at(0).as_millisecond());
}

/// A clock that jumped ten years ahead and came back: the first id after it
/// carries the clock's time again, not the jump's, and the ids climb on from
/// there.
#[test]
fn ids_after_a_clock_that_jumped_far_ahead_start_again_from_the_clock() {
    let real: Timestamp = "2026-12-21T18:01:00Z".parse().unwrap();
    let ahead: Timestamp = "2036-12-21T18:00:00Z".parse().unwrap();
    let source = Mutex::new(IdSource::new());
    mint(&source, ahead);
    let after: Vec<String> = (0..3).map(|_| mint(&source, real).to_string()).collect();
    assert_eq!(millis(&after[0]), real.as_millisecond());
    assert_climbs(&after);
}

/// A thread that read the clock and was paused before it minted must not take
/// its old reading for a step back: that reset the source while the clock went
/// forward, and the next id at the same millisecond as the last could sort
/// below it (review of task #213). Twenty rounds, because without the fix a
/// round fails only when the fresh counter happens to start lower.
#[test]
fn a_reading_taken_before_another_thread_minted_does_not_reset_the_source() {
    let earlier = Timestamp::from_millisecond(1_800_000_000_000).unwrap();
    let later = Timestamp::from_millisecond(1_800_000_001_001).unwrap();
    for _ in 0..20 {
        let source = Mutex::new(IdSource::new());
        let (b, c) = paused_reader_then_two_mints(&source, earlier, later);
        assert!(b < c, "{b} then {c}");
    }
}

/// Thread A reads `earlier` and pauses until thread B has begun to mint at
/// `later`; then a third id is minted at `later`. Answers B's id and the third.
fn paused_reader_then_two_mints(
    source: &Mutex<IdSource>,
    earlier: Timestamp,
    later: Timestamp,
) -> (uuid::Uuid, uuid::Uuid) {
    let (reading, is_reading) = std::sync::mpsc::channel();
    let (started, has_started) = std::sync::mpsc::channel();
    std::thread::scope(|s| {
        let a = s.spawn(move || v7_at(source, move || pause(&reading, &has_started, earlier)));
        let b = s.spawn(move || {
            is_reading.recv().unwrap();
            started.send(()).unwrap();
            mint(source, later)
        });
        a.join().unwrap();
        let b = b.join().unwrap();
        (b, mint(source, later))
    })
}

/// A clock reading that says it is being taken, waits until the other thread
/// has begun to mint, and gives it time to get there before it answers.
fn pause(
    reading: &std::sync::mpsc::Sender<()>,
    has_started: &std::sync::mpsc::Receiver<()>,
    at: Timestamp,
) -> Timestamp {
    reading.send(()).unwrap();
    has_started.recv().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    at
}

/// The instant an id comes with is the reading it was minted from: the id
/// carries it, or a millisecond held up to a second ahead of it.
#[test]
fn an_id_comes_with_the_reading_it_was_minted_from() {
    let at = Timestamp::from_millisecond(1_800_000_000_500).unwrap();
    let source = Mutex::new(IdSource::new());
    let (id, read) = v7_at(&source, || at);
    assert_eq!((millis(&id.to_string()), read), (at.as_millisecond(), at));

    let back = Timestamp::from_millisecond(1_800_000_000_200).unwrap();
    let (id, read) = v7_at(&source, || back);
    assert_eq!((millis(&id.to_string()), read), (at.as_millisecond(), back));
}
