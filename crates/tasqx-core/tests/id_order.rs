//! Ids made by one process keep the order they were made in when the system
//! clock steps back a little, and start again from the clock when it steps back
//! a lot (task #213, D338).
//!
//! The clock is set through `TASQX_NOW`, which belongs to the whole process, so
//! the tests of this binary take turns through [`CLOCK`].

mod common;

use std::sync::{Mutex, MutexGuard};

use common::{engine, ok as call};
use jiff::Timestamp;
use serde_json::json;
use tasqx_core::Engine;

static CLOCK: Mutex<()> = Mutex::new(());

fn clock() -> MutexGuard<'static, ()> {
    CLOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn at(clock: &str) {
    // SAFETY: the tests of this binary hold `CLOCK` while they set or read the
    // clock, and no other thread is running meanwhile.
    unsafe { std::env::set_var("TASQX_NOW", clock) };
}

fn note(e: &Engine, body: &str) -> String {
    call(e, "annotation.add", json!({ "ref": 1, "body": body }))["annotation"]["id"]
        .as_str()
        .expect("annotation id")
        .to_string()
}

fn bodies(e: &Engine) -> Vec<String> {
    call(e, "task.get", json!({ "ref": 1 }))["annotations"]
        .as_array()
        .expect("annotations")
        .iter()
        .map(|a| a["body"].as_str().expect("body").to_string())
        .collect()
}

/// The Unix milliseconds in the first 48 bits of a v7.
fn millis(id: &str) -> i64 {
    i64::from_str_radix(&(id[..8].to_string() + &id[9..13]), 16).expect("a v7 id")
}

/// The steps that explain CI run 50870520459: on `uuid` 1.23.5 they give the
/// notes the CI prefixes, `01a299e4-9097` (02.999) and then `01a299e4-8cb1`
/// (02.001), so the second note sorted first. The run logged no clock readings,
/// so these are one sequence that explains it, not a record of what the runner
/// did.
#[test]
fn notes_keep_their_order_when_the_clock_steps_back_between_them() {
    let _clock = clock();
    let e = engine();
    at("2026-12-21T18:37:02.000Z");
    call(&e, "task.add", json!({ "title": "t" }));
    at("2026-12-21T18:37:01.999Z");
    note(&e, "first");
    at("2026-12-21T18:37:02.001Z");
    note(&e, "second");
    assert_eq!(bodies(&e), ["first", "second"]);
}

/// A clock a decade ahead, corrected: the note written after the correction
/// carries the corrected time, so a note written later still, by this process
/// or a fresh one, sorts after it. The note written while the clock was wrong
/// keeps its future id and so sorts last (D338's accepted cost), and the newest
/// page of events no longer puts the corrected write above the later one.
#[test]
fn after_a_big_step_back_ids_follow_the_clock_again() {
    let _clock = clock();
    let e = engine();
    at("2026-12-21T18:00:00Z");
    call(&e, "task.add", json!({ "title": "t" }));
    at("2036-12-21T18:00:00Z");
    note(&e, "during bad clock");
    at("2026-12-21T18:01:00Z");
    let corrected = note(&e, "after correction");
    at("2026-12-21T18:02:00Z");
    note(&e, "later");

    let corrected_at: Timestamp = "2026-12-21T18:01:00Z".parse().unwrap();
    assert_eq!(millis(&corrected), corrected_at.as_millisecond());
    assert_eq!(
        bodies(&e),
        ["after correction", "later", "during bad clock"]
    );

    let page = call(&e, "event.list", json!({ "ref": 1, "limit": 2 }));
    let page: Vec<&str> = page["events"]
        .as_array()
        .expect("events")
        .iter()
        .map(|ev| ev["payload"]["body"].as_str().unwrap_or(""))
        .collect::<Vec<_>>();
    assert_eq!(page, ["during bad clock", "later"], "{page:?}");
}

/// The one source, through the public gateway: an id made on one thread
/// without a pin, handed to a second thread whose clock reads half a second
/// earlier, is below the id that thread makes. One source per thread, or a
/// second source for pinned ids, would put the second id below the first.
#[test]
fn ids_climb_across_threads_and_across_the_pin_through_one_source() {
    let _clock = clock();
    // SAFETY: as in `at`.
    unsafe { std::env::remove_var("TASQX_NOW") };
    let first = std::thread::spawn(|| tasqx_core::clock::uuid_v7().to_string())
        .join()
        .expect("first thread");

    let earlier = Timestamp::from_millisecond(millis(&first) - 500).expect("an instant");
    at(&earlier.to_string());
    let second = std::thread::spawn(|| tasqx_core::clock::uuid_v7().to_string())
        .join()
        .expect("second thread");
    assert!(first < second, "{first} then {second}");
}
