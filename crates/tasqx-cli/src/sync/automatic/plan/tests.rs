use super::*;

const SECOND: Duration = Duration::from_secs(1);
const MINUTE: Duration = Duration::from_secs(60);

/// A store and its plan on a clock that a test moves.
struct World {
    plan: Plan,
    now: Instant,
    seen: Seen,
    written: u64,
}

impl World {
    /// Synced once, with nothing to do for the next five minutes.
    fn at_rest() -> World {
        let now = Instant::now();
        let mut world = World {
            plan: Plan::new(Times::default(), now),
            now,
            seen: Seen {
                last: "e1".into(),
                mark: Some("e1".into()),
                written: Some(SystemTime::UNIX_EPOCH),
            },
            written: 0,
        };
        assert!(world.is_due(), "at once when the daemon starts");
        world.ends(Ended::Well);
        world
    }

    fn is_due(&mut self) -> bool {
        self.plan.is_due(self.now, &self.seen)
    }

    fn changes(&mut self, event: &str) {
        self.seen.last = event.into();
        let _ = self.is_due();
    }

    /// Somebody writes the connection.
    fn is_written(&mut self) {
        self.written += 1;
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(self.written);
        self.seen.written = Some(at);
    }

    /// The one that was due ends; a good one leaves the remote with it all.
    fn ends(&mut self, how: Ended) {
        if how == Ended::Well {
            self.seen.mark = Some(self.seen.last.clone());
            self.is_written();
        }
        self.plan.ended(self.now, how, self.seen.written);
    }

    /// How long until it is due, a second at a time.
    fn waits(&mut self) -> Duration {
        let began = self.now;
        while !self.is_due() {
            self.now += SECOND;
            assert!(self.now - began < 24 * 60 * MINUTE, "never due");
        }
        self.now - began
    }
}

#[test]
fn it_looks_at_the_remote_every_five_minutes() {
    let mut world = World::at_rest();
    assert_eq!(world.waits(), 5 * MINUTE);
    world.ends(Ended::Well);
    assert_eq!(world.waits(), 5 * MINUTE);
}

#[test]
fn a_change_is_synced_once_it_has_been_quiet() {
    let mut world = World::at_rest();
    world.changes("e2");
    world.now += 6 * SECOND;
    world.changes("e3");
    assert_eq!(world.waits(), 10 * SECOND, "from the last change on");
    world.ends(Ended::Well);
    assert_eq!(world.waits(), 5 * MINUTE, "and only once");
}

#[test]
fn a_burst_that_goes_on_is_not_waited_for_longer_than_two_minutes() {
    let mut world = World::at_rest();
    let began = world.now;
    let mut n = 2;
    world.changes("e2");
    while !world.is_due() {
        world.now += 5 * SECOND;
        n += 1;
        world.seen.last = format!("e{n}");
    }
    assert_eq!(world.now - began, 2 * MINUTE);
}

/// What another computer sent is in the log as well, and the mark of the sync
/// that took it in is behind it.
#[test]
fn what_a_sync_brought_in_asks_for_no_other() {
    let mut world = World::at_rest();
    world.waits();
    world.seen.last = "from another computer".into();
    world.ends(Ended::Well);
    assert_eq!(world.waits(), 5 * MINUTE);
}

#[test]
fn a_change_made_while_a_sync_ran_is_not_forgotten() {
    let mut world = World::at_rest();
    world.changes("e2");
    world.waits();
    world.ends(Ended::Well);
    world.seen.last = "e3".into();
    assert_eq!(world.waits(), 10 * SECOND);
}

#[test]
fn it_tries_less_often_after_each_failure_and_as_before_after_a_success() {
    let mut world = World::at_rest();
    let mut waited = Vec::new();
    for _ in 0..6 {
        world.waits();
        world.ends(Ended::Badly);
        world.changes(&format!("{:?}", world.now));
        waited.push(world.waits().as_secs() / 60);
    }
    assert_eq!(
        waited,
        [5, 10, 20, 30, 30, 30],
        "a change does not hurry it"
    );
    world.ends(Ended::Well);
    assert_eq!(world.waits(), 5 * MINUTE);
    world.ends(Ended::Badly);
    assert_eq!(world.waits(), 5 * MINUTE, "it counts from one again");
}

#[test]
fn what_only_a_person_can_solve_waits_for_that_person() {
    let mut world = World::at_rest();
    world.waits();
    world.ends(Ended::ForAPerson);
    world.changes("e2");
    world.now += 5 * 60 * MINUTE;
    assert!(!world.is_due(), "hours later");
    world.is_written();
    assert!(
        world.waits() <= 10 * SECOND,
        "set up again, or synced by hand"
    );
}

#[test]
fn a_problem_nobody_looks_at_is_tried_again_after_six_hours() {
    let mut world = World::at_rest();
    world.waits();
    world.ends(Ended::ForAPerson);
    assert_eq!(world.waits(), 6 * 60 * MINUTE);
}

#[test]
fn another_remote_is_synced_at_once() {
    let mut world = World::at_rest();
    world.seen.mark = None;
    world.is_written();
    assert_eq!(world.waits(), Duration::ZERO);
}

#[test]
fn a_sync_by_hand_puts_the_next_look_off() {
    let mut world = World::at_rest();
    world.now += 4 * MINUTE;
    world.is_written();
    assert_eq!(world.waits(), 5 * MINUTE);
}

#[test]
fn one_that_gave_way_comes_back_soon_and_is_no_failure() {
    let mut world = World::at_rest();
    world.waits();
    world.ends(Ended::GaveWay);
    assert_eq!(world.waits(), 30 * SECOND);
    world.ends(Ended::Badly);
    assert_eq!(world.waits(), 5 * MINUTE, "the first failure");
}

/// The wait is over as soon as the computer is awake, however long it slept.
#[test]
fn a_night_asleep_is_one_sync_and_not_many() {
    let mut world = World::at_rest();
    world.now += 9 * 60 * MINUTE;
    assert!(world.is_due());
    world.ends(Ended::Well);
    assert_eq!(world.waits(), 5 * MINUTE);
}
