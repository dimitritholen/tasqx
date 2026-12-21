//! `TASQX_NOW` pins every clock a command reads and writes (D149).

#[cfg(unix)]
use super::support::db_path;
use super::support::{bin, fresh_config_dir};
#[cfg(unix)]
use crate::common;
#[cfg(unix)]
use crate::common::StubDaemon;

/// A pin the CLI cannot read is fatal at the door, and it says which value it
/// choked on.
///
/// The alternative — ignore it and use the wall clock — is the failure the pin
/// exists to remove: the capture runs, the screens look right, and the fixtures
/// drift by a day against a `TASQX_NOW` with a typo in it. The engine's own
/// `clock::now` falls back instead of exiting (a library cannot exit a process
/// it does not own), so this exit is what makes that branch unreachable from a
/// real run, and it must be asserted through the binary rather than on the
/// function.
#[test]
fn a_clock_pin_the_cli_cannot_read_exits_two_and_quotes_it() {
    let dir = fresh_config_dir("bad-pin");
    let out = bin("bad-pin", &dir)
        .env("TASQX_NOW", "tomorrow")
        .args(["list"])
        .output()
        .expect("run tasqx");
    assert_eq!(
        out.status.code(),
        Some(2),
        "a bad TASQX_NOW must exit 2, not render: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("TASQX_NOW") && err.contains("tomorrow"),
        "the refusal must name the variable and the value: {err:?}"
    );

    // Blank is not a typo: `TASQX_NOW=` is how a script clears it.
    let cleared = bin("bad-pin", &dir)
        .env("TASQX_NOW", "  ")
        .args(["list"])
        .output()
        .expect("run tasqx");
    assert!(
        cleared.status.success(),
        "a blank pin is an unset pin: {}",
        String::from_utf8_lossy(&cleared.stderr)
    );
}

/// The pin reaches the STORE, and that is the whole point of it.
///
/// A read-only pin was the first cut of D149 and it is half a pin: the capture
/// manifest renders write echoes (`add`, `start`, `done`) against a demo store
/// standing on a day in the past, so a `created` stamped from the wall clock
/// lands after the pinned "today" and `show` spells the new task "created in 15
/// days", with `active_since` in the future and `tracked` negative. Here: a
/// task added under a pin is stamped with the pinned instant, its due date is
/// relative to the pinned day, and its urgency — computed inside the engine —
/// is scored at the same instant rather than at the real one.
#[test]
fn a_write_under_a_pin_is_stamped_with_the_pin() {
    let dir = fresh_config_dir("pin-writes");
    let pin = "2026-09-16T09:00:00Z";
    let run = |args: &[&str]| -> std::process::Output {
        let out = bin("pin-writes", &dir)
            .env("TASQX_NOW", pin)
            .args(args)
            .output()
            .expect("run tasqx");
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out
    };
    run(&["add", "Ship it", "due:tomorrow"]);
    let out = run(&["--json", "show", "1"]);
    let task: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");

    assert_eq!(
        task["created"].as_str(),
        Some(pin),
        "`created` must be the pinned instant, not the wall clock: {task}"
    );
    assert_eq!(
        task["due"].as_str(),
        Some("2026-09-17T00:00:00Z"),
        "`due:tomorrow` is midnight of the day after the PINNED today: {task}"
    );

    // Urgency is the engine's arithmetic, not a label, and it is the value a
    // read-only pin would have left moving with the real day.
    let urgency = task["urgency"].as_f64().expect("an urgency score");
    let day_later = bin("pin-writes", &dir)
        .env("TASQX_NOW", "2026-09-17T09:00:00Z")
        .args(["--json", "show", "1"])
        .output()
        .expect("run tasqx");
    let later: serde_json::Value = serde_json::from_slice(&day_later.stdout).expect("json");
    assert_ne!(
        later["urgency"].as_f64(),
        Some(urgency),
        "a day of pinned time must move the score the way a real day would: {later}"
    );
    assert_eq!(
        later["created"].as_str(),
        Some(pin),
        "reading at another pin must not restamp the row: {later}"
    );
}

/// Two capture runs at one pin produce the same bytes, writes included; two
/// pins a day apart do not.
///
/// This is the property the drift job in #644 rests on, asserted end to end:
/// the same commands against two FRESH stores, each built by the same writes
/// under the same pin, must render identically — which can only hold if the
/// stamps, the scores and the spellings all come from the pin.
#[test]
fn one_pin_renders_the_same_bytes_twice_and_another_pin_does_not() {
    let pin = "2026-09-16T09:00:00Z";
    // The store is BUILT at one instant and RENDERED at another, because a
    // store built fresh at every pin renders the same relative text at any of
    // them ("created today", "due tomorrow") — which is a real property and
    // not the one under test. What a drift job compares is a fixed store seen
    // from a moving day.
    let capture = |tag: &str, built_at: &str, read_at: &str| -> String {
        let dir = fresh_config_dir(tag);
        let run = |at: &str, args: &[&str]| -> String {
            let out = bin(tag, &dir)
                .env("TASQX_NOW", at)
                .env("COLUMNS", "100")
                .args(args)
                .output()
                .expect("run tasqx");
            assert!(
                out.status.success(),
                "{args:?} failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        let mut screen = run(built_at, &["add", "Ship it", "due:tomorrow"]);
        screen.push_str(&run(built_at, &["done", "1"]));
        screen.push_str(&run(read_at, &["list", "status:done"]));
        screen.push_str(&run(read_at, &["why", "1"]));
        screen.push_str(&run(read_at, &["show", "1"]));
        screen
    };

    let first = capture("pin-bytes-a", pin, pin);
    let second = capture("pin-bytes-b", pin, pin);
    assert_eq!(
        first, second,
        "two runs at one pin must be byte-identical, or a drift job fires on the calendar"
    );

    let day_later = capture("pin-bytes-c", pin, "2026-09-17T09:00:00Z");
    assert_ne!(
        first, day_later,
        "the same store read a pinned day later must read differently, or the \
         relative dates are not following the clock at all"
    );
}

/// A malformed pin is refused BEFORE anything writes, and on every path.
///
/// Review finding (PR #26): `clock::now` was the only fatal reader, and it runs
/// while a verb renders — after the engine has already stamped and committed
/// the row. `tasqx add` with a broken `TASQX_NOW` therefore created a task from
/// the wall clock and exited 2 afterwards, which reads as "nothing happened"
/// and is not. Commands that never ask the time at all — `about`, `docs`,
/// `daemon` — did not notice the broken environment at any point. The check now
/// sits at the top of `run()`, so the exit code is the same for all of them and
/// the store is untouched.
#[test]
fn a_malformed_pin_cannot_write_and_is_refused_on_clockless_paths_too() {
    let dir = fresh_config_dir("pin-before-write");
    let bad = |args: &[&str]| -> std::process::Output {
        bin("pin-before-write", &dir)
            .env("TASQX_NOW", "not-an-instant")
            .args(args)
            .output()
            .expect("run tasqx")
    };

    let added = bad(&["add", "This must not exist"]);
    assert_eq!(
        added.status.code(),
        Some(2),
        "add under a broken pin must refuse: {}",
        String::from_utf8_lossy(&added.stdout)
    );

    // The store is the assertion, not the exit code: a refusal that lands after
    // the INSERT is not a refusal.
    let listed = bin("pin-before-write", &dir)
        .args(["--json", "list"])
        .output()
        .expect("run tasqx");
    assert!(listed.status.success());
    let result: serde_json::Value = serde_json::from_slice(&listed.stdout).expect("json");
    assert_eq!(
        result["tasks"].as_array().map(Vec::len),
        Some(0),
        "a refused command wrote a task anyway: {result}"
    );

    // Bytes that are not UTF-8 at all. `std::env::var(..).ok()` folded this
    // into "no pin" and the command ran on the wall clock, silently — the one
    // outcome the door exists to prevent (CodeRabbit, PR #26).
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let raw = std::ffi::OsStr::from_bytes(b"2026-09-16T09:00:00\xffZ");
        let out = bin("pin-before-write", &dir)
            .env("TASQX_NOW", raw)
            .args(["list"])
            .output()
            .expect("run tasqx");
        assert_eq!(
            out.status.code(),
            Some(2),
            "a TASQX_NOW that is not Unicode was treated as no pin at all"
        );
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("TASQX_NOW"),
            "the refusal must name the variable: {:?}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // `about` reads no clock and used to run happily on a broken pin, on the
    // very screen that is supposed to tell you which clock you are on.
    for clockless in [vec!["about"], vec!["docs"], vec!["completions", "bash"]] {
        let out = bad(&clockless);
        assert_eq!(
            out.status.code(),
            Some(2),
            "{clockless:?} ignored a malformed TASQX_NOW"
        );
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("TASQX_NOW"),
            "{clockless:?} refused without naming the variable"
        );
    }
}

/// A pinned clock never travels through a daemon — in either direction.
///
/// Review finding (PR #26): `TASQX_NOW` is read per process and nothing on the
/// wire carries it, so a pinned client talking to an unpinned daemon had the
/// engine stamp and score at one instant while the client parsed and rendered
/// at another. Both halves are closed here: a pinned one-shot command runs
/// in-process even with a daemon reachable, and the two commands that ARE a
/// daemon refuse to start pinned at all.
#[cfg(unix)]
#[test]
fn a_pinned_command_runs_in_process_and_a_pinned_daemon_refuses_to_start() {
    let dir = fresh_config_dir("pin-no-daemon");
    let stub = StubDaemon::start("pin-no-daemon");
    let socket = stub.addr.to_string_lossy().into_owned();

    // The stub accepts and hangs up, so anything that routes to it dies on
    // `UnexpectedEof`. Success here IS the proof that the pin kept the command
    // in-process — the fixture's own `--no-daemon` cannot be what did it,
    // because `--socket` is refused alongside it.
    let mut cmd = common::raw_bin(&dir, &db_path("pin-no-daemon"));
    let pinned = cmd
        .env("TASQX_NOW", "2026-09-16T09:00:00Z")
        .args(["--socket", &socket, "add", "In process, not over the wire"])
        .output()
        .expect("run tasqx");
    assert!(
        pinned.status.success(),
        "a pinned command was routed to a daemon: {}",
        String::from_utf8_lossy(&pinned.stderr)
    );

    // And it landed in the local store, which is the other half of "in-process":
    // the remote path never reads $TASQX_DB at all.
    let listed = bin("pin-no-daemon", &dir)
        .env("TASQX_NOW", "2026-09-16T09:00:00Z")
        .args(["--json", "list"])
        .output()
        .expect("run tasqx");
    let result: serde_json::Value = serde_json::from_slice(&listed.stdout).expect("json");
    assert_eq!(
        result["tasks"].as_array().map(Vec::len),
        Some(1),
        "the pinned write did not reach $TASQX_DB: {result}"
    );

    for server in [vec!["daemon"], vec!["watch"]] {
        let out = bin("pin-no-daemon", &dir)
            .env("TASQX_NOW", "2026-09-16T09:00:00Z")
            .args(&server)
            .output()
            .expect("run tasqx");
        assert_eq!(
            out.status.code(),
            Some(2),
            "`tasqx {}` started on a pinned clock",
            server[0]
        );
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("TASQX_NOW cannot be served through a daemon"),
            "`tasqx {}` refused without saying why: {err:?}",
            server[0]
        );
    }
}

/// An event written under a pin is inside its own window.
///
/// Review finding (PR #26): `ts` followed the pin but `id` was minted by
/// `Uuid::now_v7()` off the wall clock, and `event.list {from}` bounds on `id`
/// (D59, because `ts` is TEXT that cannot be compared). With the pin AHEAD of
/// real time the new event's id sorted below a floor derived from its own
/// timestamp, so a bounded read dropped rows the same command had just written
/// — silently, since an empty window looks like a quiet day.
#[test]
fn an_event_written_under_a_future_pin_is_inside_its_own_window() {
    let dir = fresh_config_dir("pin-event-floor");
    // Years ahead of the wall clock, which is the shape of the bug: the
    // one-second margin in `event_id_floor` covers a millisecond tick, not a
    // clock disagreement.
    let pin = "2030-01-01T00:00:00Z";
    let added = bin("pin-event-floor", &dir)
        .env("TASQX_NOW", pin)
        .args(["add", "Written in the future"])
        .output()
        .expect("run tasqx");
    assert!(
        added.status.success(),
        "{}",
        String::from_utf8_lossy(&added.stderr)
    );

    let mut child = bin("pin-event-floor", &dir)
        .env("TASQX_NOW", pin)
        .args(["api"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("spawn api");
    {
        use std::io::Write;
        child
            .stdin
            .as_mut()
            .expect("stdin")
            .write_all(
                format!(r#"{{"tasqx":"1","method":"event.list","params":{{"from":"{pin}"}}}}"#)
                    .as_bytes(),
            )
            .expect("write envelope");
    }
    let out = child.wait_with_output().expect("api output");
    let resp: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    let events = resp["result"]["events"]
        .as_array()
        .unwrap_or_else(|| panic!("event.list returned no events array: {resp}"));
    assert!(
        events.iter().any(|e| e["op"] == "add"),
        "the add event is outside a window that starts at its own instant: {resp}"
    );
    // The id is what `from` actually bounds on, and it must carry the PIN: a
    // v7 minted in 2026 starts `01…`, one minted at this pin starts `01b8…`,
    // and the second is the only one that can sort above the floor.
    let id = events[0]["id"].as_str().expect("an event id");
    let pinned_floor = {
        // The same derivation `storage::event_id_floor` uses, spelled out here
        // so the test does not depend on the crate it is guarding.
        let ms: i64 = 1_893_456_000_000 - 1_000; // 2030-01-01T00:00:00Z, less the margin
        format!(
            "{:08x}-{:04x}-7000-8000-000000000000",
            ms >> 16,
            ms & 0xffff
        )
    };
    assert!(
        id > pinned_floor.as_str(),
        "the event id was minted off the wall clock ({id}), so a window starting \
         at the pin cannot contain it"
    );
}
