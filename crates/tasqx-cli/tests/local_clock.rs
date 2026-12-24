//! A time that somebody types or reads is on the clock of their own computer, on
//! every surface (D382).
//!
//! As in `local_day.rs`, each command is a process of its own with `TZ` and
//! `TASQX_NOW` set, so the answers are the same on any machine.

#[path = "common/at.rs"]
mod at;
mod common;

use at::At;
use serde_json::{json, Value};

/// The clock goes an hour forward on the 29th of March 2026 at 02:00, and an hour
/// back on the 25th of October at 03:00.
const AMSTERDAM: &str = "CET-1CEST,M3.5.0,M10.5.0/3";

/// A zone, and nine in the morning of the 22nd of December there.
const NINE: [(&str, &str); 4] = [
    ("UTC0", "2026-12-22T09:00:00Z"),
    ("CET-1", "2026-12-22T08:00:00Z"),
    ("EST5", "2026-12-22T14:00:00Z"),
    ("IST-5:30", "2026-12-22T03:30:00Z"),
];

/// The 21st in all four zones.
const NOON: &str = "2026-12-21T12:00:00Z";

fn field(at: &At, title: &str, name: &str) -> String {
    let all = at.json(&["list", "status:pending or status:backlog", "--json"]);
    let tasks = all["tasks"].as_array().expect("tasks").clone();
    let task = tasks.iter().find(|t| t["title"] == title);
    let task = task.unwrap_or_else(|| panic!("no {title}: {all}"));
    task[name].as_str().unwrap_or_default().to_string()
}

fn api(at: &At, method: &str, params: Value) -> Value {
    at.feed(
        &["api"],
        &[json!({"tasqx":"1","id":"1","method":method,"params":params})],
    )
}

#[test]
fn a_typed_clock_is_the_clock_here_wherever_it_is_typed() {
    for (tz, nine) in NINE {
        let at = At::new(&format!("typed-{}", &tz[..3]), tz, NOON);
        at.run(&["add", "sugar", "due:2026-12-22T09:00"]);
        at.run(&["add", "flag", "--due", "tomorrow 09:00"]);
        at.run(&["add", "changed", "--due", "friday"]);
        at.run(&["modify", "3", "--due", "2026-12-22 09:00"]);
        api(
            &at,
            "task.add",
            json!({"title": "api", "due": "tomorrow 9am"}),
        );
        at.mcp(
            "tasqx_add_task",
            json!({"title": "agent", "due": "2026-12-22T09:00"}),
        );
        at.run(&["add", "offset", "due:2026-12-22T09:00:00Z"]);
        for title in ["sugar", "flag", "changed", "api", "agent"] {
            assert_eq!(field(&at, title, "due"), nine, "{title} in {tz}");
        }
        assert_eq!(field(&at, "offset", "due"), "2026-12-22T09:00:00Z", "{tz}");

        let mut wanted = vec!["agent", "api", "changed", "flag", "sugar"];
        if tz == "UTC0" {
            wanted.insert(4, "offset");
        }
        let around = "due.after:2026-12-22T08:59 due.before:2026-12-22T09:01";
        assert_eq!(at.titles(around), wanted, "{tz}");
    }
}

#[test]
fn the_other_date_fields_and_a_reminder_read_the_same_clock() {
    for (tz, nine) in NINE {
        let at = At::new(&format!("fields-{}", &tz[..3]), tz, NOON);
        let nine_here = "2026-12-22T09:00";
        at.run(&[
            "add",
            "all",
            "--due",
            "2026-12-24",
            "--scheduled",
            nine_here,
        ]);
        at.run(&["modify", "1", "--wait", nine_here, "--remind", nine_here]);
        let task = at.json(&["show", "1", "--json"]);
        for name in ["scheduled", "wait", "remind"] {
            assert_eq!(task[name], json!(nine), "{name} in {tz}");
        }
        let period = at.json(&[
            "report",
            "--json",
            "--since",
            "today 00:00",
            "--until",
            nine_here,
        ]);
        assert_eq!(period["until"], json!(nine), "{tz}");
    }
}

/// The last second of today and the first of tomorrow, on both sides of midnight,
/// read the same on each screen.
#[test]
fn every_screen_shows_the_clock_here() {
    for (tz, _) in NINE {
        let at = At::new(&format!("screens-{}", &tz[..3]), tz, NOON);
        at.run(&["add", "Late", "--due", "today 23:59:59"]);
        at.run(&["add", "Early", "--due", "tomorrow 00:00"]);
        for screen in ["list", "agenda"] {
            let text = at.run(&[screen]);
            let row = |title: &str| {
                let found = text.lines().find(|l| l.contains(title));
                found
                    .unwrap_or_else(|| panic!("{screen}: {text}"))
                    .to_string()
            };
            assert!(row("Late").contains("23:59"), "{screen} in {tz}:\n{text}");
            assert!(row("Early").contains("00:00"), "{screen} in {tz}:\n{text}");
            assert!(!text.contains("UTC"), "{screen} in {tz}:\n{text}");
        }
        let shown = at.run(&["show", "1"]) + &at.run(&["show", "2"]);
        assert!(shown.contains("today 23:59"), "{tz}:\n{shown}");
        assert!(shown.contains("tomorrow 00:00"), "{tz}:\n{shown}");
        let echo = at.run(&["modify", "2", "--due", "tomorrow 01:00"]);
        assert!(echo.contains("tomorrow 01:00"), "{tz}:\n{echo}");
        assert!(!(shown + &echo).contains("UTC"), "{tz}");
    }
}

/// An event is on the clock and on the date here, also when the two are written out.
#[test]
fn history_has_the_day_and_the_time_of_one_clock() {
    for (tz, then) in [
        ("UTC0", "20 Dec 23:30"),
        ("CET-1", "21 Dec 00:30"),
        ("EST5", "20 Dec 18:30"),
        ("IST-5:30", "21 Dec 05:00"),
    ] {
        let mut at = At::new(&format!("history-{}", &tz[..3]), tz, "2026-12-20T23:30:00Z");
        at.run(&["add", "A"]);
        at.now = "2026-12-28T12:00:00Z".into();
        let text = at.run(&["history", "1"]);
        assert!(text.contains(then), "{tz}:\n{text}");
    }
}

/// 01:00 at UTC+1, 19:00 in New York and 05:30 in India are midnight UTC, which is
/// how a date without a time is stored. They stay times.
#[test]
fn a_time_that_falls_on_midnight_utc_is_no_whole_day() {
    for (tz, typed) in [("CET-1", "01:00"), ("EST5", "19:00"), ("IST-5:30", "05:30")] {
        let mut at = At::new(&format!("mark-{}", &tz[..3]), tz, NOON);
        at.run(&["add", "Timed", "--due", &format!("tomorrow {typed}")]);
        assert!(
            at.run(&["list"]).contains(&format!("tomorrow {typed}")),
            "{tz}"
        );
        let due = field(&at, "Timed", "due");
        assert!(due.ends_with("T00:00:00.001Z"), "{tz}: {due}");
        at.now = due.replace("00.001Z", "01Z");
        assert_eq!(at.overdue(), 1, "{tz}: it has passed");
    }
}

/// The text an agent reads has the clock here with its offset. Sent back as it is,
/// it is the same moment, and the JSON beside it stays in UTC.
#[test]
fn an_agent_sees_which_clock_and_can_send_a_time_back() {
    for (tz, nine) in NINE {
        let at = At::new(&format!("agent-{}", &tz[..3]), tz, NOON);
        at.run(&["add", "One", "--due", "tomorrow 09:00"]);
        at.run(&["add", "Two"]);
        let asked = json!({"ref": "1", "view": "markdown"});
        let answer = at.mcp("tasqx_get_task", asked).to_string();
        let from = answer.find("2026-12-22T09:00:00").expect("the time here");
        let read: String = answer[from..]
            .chars()
            .take_while(|c| !c.is_whitespace())
            .collect();
        at.mcp(
            "tasqx_modify_task",
            json!({"ref": "2", "set": {"due": read}}),
        );
        assert_eq!(field(&at, "Two", "due"), nine, "{read} in {tz}");
    }
}

#[test]
fn a_repeating_task_keeps_its_time_when_the_clock_changes() {
    for (day, before, after) in [
        ("2026-03-28", "2026-03-28T08:00:00Z", "2026-03-29T07:00:00Z"),
        ("2026-10-24", "2026-10-24T07:00:00Z", "2026-10-25T08:00:00Z"),
    ] {
        let at = At::new(
            &format!("repeat-{day}"),
            AMSTERDAM,
            &format!("{day}T06:00:00Z"),
        );
        at.run(&["add", "Standup", "--due", "today 09:00", "recur:daily"]);
        assert_eq!(field(&at, "Standup", "due"), before);
        at.run(&["done", "1"]);
        assert_eq!(field(&at, "Standup", "due"), after);
        assert!(at.run(&["list"]).contains("tomorrow 09:00"), "{day}");
    }
}

#[test]
fn a_time_that_is_skipped_or_comes_twice_is_shown_as_it_will_be() {
    for (now, typed, stored, shown) in [
        (
            "2026-03-28T12:00:00Z",
            "tomorrow 02:30",
            "2026-03-29T01:30:00Z",
            "tomorrow 03:30",
        ),
        (
            "2026-10-24T12:00:00Z",
            "tomorrow 02:30",
            "2026-10-25T00:30:00Z",
            "tomorrow 02:30",
        ),
    ] {
        let at = At::new(&format!("change-{}", &now[..10]), AMSTERDAM, now);
        let echo = at.run(&["add", "Night", "--due", typed]);
        assert!(echo.contains(shown), "{echo}");
        assert_eq!(field(&at, "Night", "due"), stored);
    }
}

/// What a store holds is not touched, and a script reads the same in every zone.
#[test]
fn json_and_the_export_are_in_utc_in_every_zone() {
    let mut at = At::new("machine", "UTC0", NOON);
    at.run(&["add", "A", "due:2026-12-22T17:00:00Z"]);
    let ask = |at: &At| (at.run(&["show", "1", "--json"]), at.run(&["export"]));
    let in_utc = ask(&at);
    assert!(in_utc.0.contains("2026-12-22T17:00:00Z"), "{}", in_utc.0);
    for (tz, _) in NINE {
        at.tz = tz.to_string();
        assert_eq!(ask(&at).0, in_utc.0, "{tz}");
        assert!(ask(&at).1.contains("2026-12-22T17:00:00Z"), "{tz}");
    }
}

/// Where somebody sees which clock it is: on the screen about this tasqx, and on
/// the page that is read on another computer.
#[test]
fn about_and_the_report_name_the_clock() {
    let mut at = At::new("zone", AMSTERDAM, NOON);
    at.run(&["add", "A", "--due", "today 17:00"]);
    let times = |at: &At| {
        let screen = at.run(&["about"]);
        let row = screen.lines().find(|l| l.trim_start().starts_with("times"));
        row.expect("the row").trim_end().to_string()
    };
    assert!(times(&at).ends_with("UTC+01:00"), "{}", times(&at));
    let page = at.run(&["report", "--html"]);
    assert!(
        page.contains("21 Dec 2026 13:00 UTC+01:00"),
        "the moment it was made"
    );
    assert!(
        page.contains("made this page (UTC+01:00)"),
        "whose days these are"
    );
    at.tz = "UTC0".into();
    assert!(times(&at).ends_with("  UTC"), "{}", times(&at));
}

/// An evening in New York is after midnight UTC, and still before tomorrow.
#[test]
fn an_evening_comes_before_the_next_day() {
    let at = At::new("order", "EST5", NOON);
    at.run(&["add", "Next", "--due", "tomorrow"]);
    at.run(&["add", "Evening", "--due", "today 21:00"]);
    let list = at.json(&["list", "--sort", "due", "--json"]);
    let tasks = list["tasks"].as_array().expect("tasks");
    let titles: Vec<_> = tasks.iter().map(|t| t["title"].clone()).collect();
    assert_eq!(titles, ["Evening", "Next"]);
    // So a task can wait until then and be due the day after.
    at.run(&["add", "W", "--due", "tomorrow", "--wait", "today 20:00"]);
}

/// A refusal names a time as the text of an answer does.
#[test]
fn a_refusal_names_a_time_on_the_clock_here() {
    let at = At::new("refusal", "CET-1", NOON);
    at.run(&["add", "Parked", "--wait", "friday 09:00"]);
    at.run(&["add", "Day", "--wait", "friday"]);
    at.run(&["claim", "2", "--holder", "a"]);
    let refused = |args: &[&str]| {
        let out = at.command().args(args).output().expect("run tasqx");
        assert!(!out.status.success(), "{args:?}");
        String::from_utf8(out.stderr).expect("UTF-8")
    };
    let parked = refused(&["done", "1"]);
    assert!(parked.contains("(2026-12-25T09:00:00+01:00)"), "{parked}");
    let day = refused(&["done", "2", "--force-claim"]);
    assert!(day.contains("(2026-12-25)"), "{day}");
    let claimed = refused(&["claim", "2", "--holder", "b"]);
    assert!(
        claimed.contains(":00+01:00; wait for the lease"),
        "{claimed}"
    );
    let inverted = refused(&[
        "add",
        "X",
        "--due",
        "2026-12-22",
        "--wait",
        "2026-12-23 09:00",
    ]);
    let named = "wait (2026-12-23T09:00:00+01:00) is after due (2026-12-22)";
    assert!(inverted.contains(named), "{inverted}");
    at.run(&["note", "idea"]);
    let undo = refused(&["undo"]);
    assert!(undo.contains("(at 2026-12-21T13:00:00+01:00)"), "{undo}");
}
