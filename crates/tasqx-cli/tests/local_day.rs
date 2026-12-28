//! "Today" is the day on this machine's calendar, on every surface (D377).
//!
//! Each command runs in a process of its own with `TZ` and `TASQX_NOW` set, so
//! the answers are the same on any machine. The zones are POSIX strings, which
//! need no zone database.

#[path = "common/at.rs"]
mod at;
mod common;
#[path = "common/world.rs"]
mod world;

use std::process::Stdio;

use at::At;
use serde_json::{json, Value};

const CENTRAL_EUROPE: &str = "CET-1CEST,M3.5.0,M10.5.0/3";

/// A zone, an instant, and the date it is there. Half a minute before and after
/// each midnight, and around both days the clock changes.
const DAYS: [(&str, &str, &str); 16] = [
    ("UTC0", "2026-12-20T23:59:30Z", "2026-12-20"),
    ("UTC0", "2026-12-21T00:00:30Z", "2026-12-21"),
    ("CET-1", "2026-12-20T22:59:30Z", "2026-12-20"),
    ("CET-1", "2026-12-20T23:00:30Z", "2026-12-21"),
    ("EST5", "2026-12-21T04:59:30Z", "2026-12-20"),
    ("EST5", "2026-12-21T05:00:30Z", "2026-12-21"),
    ("IST-5:30", "2026-12-20T18:29:30Z", "2026-12-20"),
    ("IST-5:30", "2026-12-20T18:30:30Z", "2026-12-21"),
    (CENTRAL_EUROPE, "2026-03-28T22:59:30Z", "2026-03-28"),
    (CENTRAL_EUROPE, "2026-03-28T23:00:30Z", "2026-03-29"),
    (CENTRAL_EUROPE, "2026-03-29T21:59:30Z", "2026-03-29"),
    (CENTRAL_EUROPE, "2026-03-29T22:00:30Z", "2026-03-30"),
    (CENTRAL_EUROPE, "2026-10-24T22:00:30Z", "2026-10-25"),
    (CENTRAL_EUROPE, "2026-10-25T22:59:30Z", "2026-10-25"),
    (CENTRAL_EUROPE, "2026-10-25T23:00:30Z", "2026-10-26"),
    // A zone nothing can read counts days as UTC does.
    ("No/Such_Zone", "2026-12-20T23:30:00Z", "2026-12-20"),
];

fn days_after(day: &str, n: i64) -> String {
    use jiff::ToSpan;
    let day: jiff::civil::Date = day.parse().expect("a date");
    (day + n.days()).to_string()
}

#[test]
fn a_day_word_is_stored_as_the_local_date() {
    for (i, (tz, now, today)) in DAYS.iter().enumerate() {
        let at = At::new(&format!("entry-{i}"), tz, now);
        for word in ["today", "tomorrow", "yesterday"] {
            at.run(&["add", word, "--due", word]);
        }
        let list = at.json(&["list", "--json"]);
        let due = |title: &str| {
            let tasks = list["tasks"].as_array().expect("tasks");
            let task = tasks.iter().find(|t| t["title"] == title);
            task.expect("the task")["due"].as_str().unwrap().to_string()
        };
        assert_eq!(due("today"), format!("{today}T23:59:59Z"), "{tz} {now}");
        for (word, n) in [("tomorrow", 1), ("yesterday", -1)] {
            let want = format!("{}T00:00:00Z", days_after(today, n));
            assert_eq!(due(word), want, "{word} in {tz} at {now}");
        }
    }
}

/// What was typed as today reads as today, and is in the filters for today, on
/// each screen of the same moment.
#[test]
fn every_screen_calls_the_same_day_today() {
    // Two commands to a zone and a day are enough above; this runs ten.
    for (i, (tz, now, today)) in DAYS.iter().enumerate().skip(1).step_by(2) {
        let at = At::new(&format!("screens-{i}"), tz, now);
        at.run(&["add", "A", "due:today"]);
        at.run(&["add", "B", &format!("due:{today}")]);
        at.run(&["add", "C", "due:tomorrow"]);
        at.run(&["add", "D", "due:yesterday"]);
        let here = format!("{tz} at {now}");

        let list = at.run(&["list"]);
        assert!(list.contains("1 overdue"), "{here}:\n{list}");
        assert!(list.contains("2 due today"), "{here}:\n{list}");
        let row = |title: &str| {
            let of = |l: &&str| l.split_whitespace().any(|w| w == title);
            list.lines().find(of).expect("a row").trim_end().to_string()
        };
        for (title, day) in [("A", "today"), ("B", "today"), ("C", "tomorrow")] {
            assert!(row(title).ends_with(day), "{title} in {here}:\n{list}");
        }
        assert!(row("D").ends_with("yesterday"), "{here}:\n{list}");

        assert_eq!(at.titles("due.before:tomorrow"), ["A", "B", "D"], "{here}");
        assert_eq!(at.titles("due.after:today"), ["C"], "{here}");
        assert_eq!(at.overdue(), 1, "{here}");

        let agenda = at.run(&["agenda"]);
        let find = |word: &str| {
            agenda
                .find(word)
                .unwrap_or_else(|| panic!("{word}: {agenda}"))
        };
        assert!(
            find("Overdue") < find("Today ·") || !agenda.contains('·'),
            "{agenda}"
        );
        assert!(find("Today") < find("Tomorrow"), "{here}:\n{agenda}");

        let dashboard = at.json(&["dashboard", "--json"]);
        assert_eq!(dashboard["today"], json!(today), "{here}");
        assert_eq!(dashboard["status"]["overdue"], json!(1), "{here}");

        let html = at.run(&["report", "--html"]);
        assert!(html.contains("overdue by"), "{here}: the standup");
    }
}

/// A date is late when the local day is over; a typed clock at its instant.
#[test]
fn a_deadline_is_late_when_the_local_day_is_over() {
    for (tz, last, next) in [
        ("UTC0", "2026-12-21T23:59:58Z", "2026-12-22T00:00:01Z"),
        ("CET-1", "2026-12-21T22:59:58Z", "2026-12-21T23:00:01Z"),
        ("EST5", "2026-12-22T04:59:58Z", "2026-12-22T05:00:01Z"),
        ("IST-5:30", "2026-12-21T18:29:58Z", "2026-12-21T18:30:01Z"),
    ] {
        let mut at = At::new(&format!("late-{}", &tz[..3]), tz, "2026-12-21T12:00:00Z");
        at.run(&["add", "date", "due:2026-12-21"]);
        at.run(&["add", "word", "due:today"]);
        at.run(&["add", "clock", "due:2026-12-21T17:00:00Z"]);
        assert_eq!(at.overdue(), 0, "{tz} at noon");
        at.now = "2026-12-21T17:00:01Z".into();
        assert_eq!(at.overdue(), 1, "{tz}: the clock has passed");
        at.now = last.into();
        assert_eq!(at.overdue(), 1, "{tz}: the day is not over");
        at.now = next.into();
        assert_eq!(at.overdue(), 3, "{tz}: the day is over");
        // The pair of terms the desktop app asks "overdue" with.
        let asked = at.titles("due.before:now (due.before:0d or due.after:0d)");
        assert_eq!(asked, ["clock", "date", "word"], "{tz}");
    }
}

/// A task made in one zone and read in another keeps its date, and is late when
/// the reader's own day is over. A time is one instant for both, on the clock of each.
#[test]
fn a_date_is_the_same_date_on_another_computer() {
    let mut at = At::new("moved", "IST-5:30", "2026-12-21T06:00:00Z");
    at.run(&["add", "date", "due:today"]);
    at.run(&["add", "clock", "--due", "today 17:00"]);
    assert!(at.run(&["list"]).contains("today 17:00"));
    // The day is over in India and not in New York, where 17:00 was half past six
    // in the morning.
    at.now = "2026-12-21T20:00:00Z".into();
    assert_eq!(at.overdue(), 2);
    at.tz = "EST5".into();
    assert_eq!(at.overdue(), 1);
    let list = at.run(&["list"]);
    assert!(list.contains("1 due today"), "{list}");
    at.now = "2026-12-21T11:00:00Z".into();
    assert!(at.run(&["list"]).contains("today 06:30"));
}

#[test]
fn a_wait_ends_and_a_completion_counts_on_the_local_day() {
    let mut at = At::new("wait", "EST5", "2026-12-20T15:00:00Z");
    at.run(&["add", "parked", "wait:tomorrow"]);
    at.run(&["add", "closed"]);
    // Midnight UTC of the 21st, and seven in the evening here.
    at.now = "2026-12-21T00:30:00Z".into();
    assert_eq!(at.titles("status:backlog"), ["parked"]);
    at.run(&["done", "2"]);
    at.now = "2026-12-21T05:00:01Z".into();
    assert_eq!(at.titles("status:pending"), ["parked"]);
    // Yesterday here, today on UTC's calendar.
    let closed = |bound: &str| at.titles(&format!("status:done completed.after:{bound}"));
    assert_eq!(closed("2026-12-20"), ["closed"]);
    assert!(closed("2026-12-21").is_empty());
    let day = |date: &str| {
        let chart = at.json(&["dashboard", "--json"]);
        let series = chart["burndown"]["series"]
            .as_array()
            .expect("series")
            .clone();
        let point = series.iter().find(|p| p["date"] == date);
        point.expect("the day")["remaining"].clone()
    };
    assert_eq!((day("2026-12-19"), day("2026-12-20")), (json!(0), json!(1)));
}

/// The next occurrence comes after the local day, not after UTC's.
#[test]
fn a_repeating_task_moves_to_the_next_local_day() {
    // Half past midnight on the 21st at UTC+1, still the 20th in UTC.
    let at = At::new("repeat", "CET-1", "2026-12-20T23:30:00Z");
    at.run(&["add", "daily", "due:today", "recur:daily"]);
    at.run(&["done", "1"]);
    let next = &at.json(&["list", "--json"])["tasks"][0];
    assert_eq!(next["due"], json!("2026-12-22T23:59:59Z"));
}

#[test]
fn an_agent_and_a_person_mean_the_same_day() {
    let at = At::new("mcp", "CET-1", "2026-12-20T23:30:00Z");
    at.mcp(
        "tasqx_add_task",
        json!({"title": "agent", "due": "tomorrow"}),
    );
    at.run(&["add", "person", "due:tomorrow"]);
    let list = at.json(&["list", "--json"]);
    for task in list["tasks"].as_array().expect("tasks") {
        assert_eq!(task["due"], json!("2026-12-22T00:00:00Z"), "{task}");
    }
    let answer = at.mcp("tasqx_list_tasks", json!({"filter": "due.after:today"}));
    let text = answer.to_string();
    assert!(text.contains("agent") && text.contains("person"), "{text}");
}

/// Chile, where the hour before midnight comes twice on the 4th of April 2026.
const CHILE: &str = "<-04>4<-03>,M9.1.6/24,M4.1.6/24";

/// The day ends after the second 23:59:59, so nothing on it is late or skipped
/// during the first or the second.
#[test]
fn a_day_whose_last_hour_comes_twice_ends_after_the_second() {
    let mut at = At::new("twice", CHILE, "2026-04-03T12:00:00Z");
    at.run(&["add", "Daily", "due:today", "recur:daily"]);
    // The second 23:30 of the 4th.
    at.now = "2026-04-05T03:30:00Z".into();
    at.run(&["done", "1"]);
    let next = &at.json(&["list", "--json"])["tasks"][0];
    assert_eq!(next["due"], json!("2026-04-04T23:59:59Z"));
    assert_eq!(at.overdue(), 0);
    let asked = "status:pending due.before:now (due.before:0d or due.after:0d)";
    assert!(at.titles(asked).is_empty());
    at.now = "2026-04-05T04:00:01Z".into();
    assert_eq!((at.overdue(), at.titles(asked).len()), (1, 1));
}

/// A deadline with a time that has passed leads the agenda as it does the list,
/// also beside a whole day that UTC's calendar puts before it.
#[test]
fn the_agenda_calls_late_what_the_list_calls_late() {
    // Made in UTC: in New York that start would be refused, after the deadline.
    let mut at = At::new("agenda-late", "UTC0", "2026-12-20T23:00:00Z");
    let due = "due:2026-12-21T02:00:00Z";
    let early = "due:2026-12-20T23:30:00Z";
    at.run(&["add", "Both", due, "scheduled:2026-12-21"]);
    at.run(&["add", "Bare", due]);
    at.run(&["add", "Begun", early, "scheduled:2026-12-20"]);
    // Ten in the evening of the 20th.
    at.tz = "EST5".into();
    at.now = "2026-12-21T03:00:00Z".into();
    assert_eq!(at.overdue(), 3);
    let agenda = at.run(&["agenda"]);
    assert!(agenda.contains("Overdue"), "{agenda}");
    for heading in ["Today", "Tomorrow", "tomorrow"] {
        assert!(!agenda.contains(heading), "{heading}:\n{agenda}");
    }
    assert_eq!(agenda.matches("due today 21:00").count(), 2, "{agenda}");
    assert!(agenda.contains("due today 18:30"), "{agenda}");
}

/// Within a day the rows go by the clock here, and each day has one heading.
#[test]
fn the_agenda_orders_a_time_and_a_day_by_the_clock() {
    let at = At::new("agenda-order", "IST-5:30", "2026-12-21T06:00:00Z");
    // Half past midnight on the 22nd there, still the 21st in UTC.
    at.run(&["add", "Night", "due:2026-12-21T19:00:00Z"]);
    at.run(&["add", "Evening", "--due", "today 23:00"]);
    at.run(&["add", "Allday", "due:today"]);
    at.run(&["add", "Next", "due:tomorrow"]);
    let agenda = at.run(&["agenda"]);
    let find = |word: &str| agenda.find(word).expect(word);
    let order = [
        "Today ·",
        "Evening",
        "Allday",
        "Tomorrow ·",
        "Next",
        "Night",
    ]
    .map(find);
    assert!(order.is_sorted(), "{agenda}");
    assert_eq!(agenda.matches(" · ").count(), 2, "{agenda}");
}

/// For a stamp `today` begins where the date and `0d` do. As the end of a report it
/// holds the whole day, and what was finished today is not before today (D387).
#[test]
fn today_as_a_bound_on_stamps_is_the_whole_local_day() {
    let mut at = At::new("bounds", "IST-5:30", "2026-12-20T19:00:00Z");
    at.run(&["add", "closed"]);
    at.now = "2026-12-20T19:25:00Z".into();
    at.run(&["done", "1"]);
    at.now = "2026-12-21T12:00:00Z".into();
    let events = |from: &str| {
        let env = json!({"tasqx":"1","id":"1","method":"event.list","params":{"from":from}});
        let answer = at.feed(&["api"], &[env]);
        answer["result"]["events"].as_array().expect("events").len()
    };
    for day in ["0d", "2026-12-21", "today"] {
        let closed = at.titles(&format!("status:done completed.after:{day}"));
        assert_eq!(closed, ["closed"], "{day}");
        assert_eq!(events(day), 2, "{day}");
        let html = at.run(&["report", "--html", "--since", day]);
        assert!(html.contains("closed"), "{day}");
        let report = at.json(&["report", "--json", "--since", day, "--until", "today"]);
        assert_eq!(report["since"], json!("2026-12-20T18:30:00Z"), "{day}");
        assert_eq!(report["until"], json!("2026-12-21T18:30:00Z"), "{day}");
    }
    assert!(at.titles("status:done completed.before:today").is_empty());
    let tomorrow = "status:done completed.before:tomorrow";
    assert_eq!(at.titles(tomorrow), ["closed"]);
}

/// Yesterday is what falls between its own two midnights here, each day it can be
/// asked on: also on the day of 23 hours and the one of 25 (D387).
#[test]
fn a_completed_filter_can_ask_for_exactly_yesterday() {
    // The instants yesterday and today begin.
    let zones = [
        ("EST5", "2026-12-27T05:00:00Z", "2026-12-28T05:00:00Z"),
        ("IST-5:30", "2026-12-26T18:30:00Z", "2026-12-27T18:30:00Z"),
        (
            CENTRAL_EUROPE,
            "2026-03-28T23:00:00Z",
            "2026-03-29T22:00:00Z",
        ),
        (
            CENTRAL_EUROPE,
            "2026-10-24T22:00:00Z",
            "2026-10-25T23:00:00Z",
        ),
    ];
    for (i, (tz, yesterday, today)) in zones.into_iter().enumerate() {
        let mut at = At::new(&format!("yesterday-{i}"), tz, "2026-03-01T12:00:00Z");
        let after = |start: &str, secs: i64| {
            let start: jiff::Timestamp = start.parse().expect("an instant");
            (start + jiff::SignedDuration::from_secs(secs)).to_string()
        };
        for (title, now) in [
            ("before", after(yesterday, -1)),
            ("first", after(yesterday, 0)),
            ("last", after(today, -1)),
            ("midnight", after(today, 0)),
        ] {
            at.run(&["add", title]);
            at.now = now;
            let id = at.json(&["list", title, "--json"])["tasks"][0]["short_id"].to_string();
            at.run(&["done", &id]);
        }
        at.now = after(today, 36_000);
        let ask = |bounds: &str| at.titles(&format!("status:done {bounds}"));
        let found = ask("completed.after:yesterday completed.before:today");
        assert_eq!(found, ["first", "last"], "{tz} at {today}");
        assert_eq!(ask("completed.after:today"), ["midnight"], "{tz}");
    }
}

/// 28 December 2026 is a Monday.
#[test]
fn a_weekday_in_a_bound_on_the_past_looks_back() {
    let mut at = At::new("weekday", "CET-1", "2026-12-24T12:00:00Z");
    at.run(&["add", "thursday"]);
    at.run(&["done", "1"]);
    at.run(&["add", "open", "due:friday"]);
    at.now = "2026-12-28T12:00:00Z".into();
    let ask = |bound: &str| at.titles(&format!("status:done {bound}"));
    assert_eq!(ask("completed.after:thursday"), ["thursday"]);
    assert!(ask("completed.after:friday").is_empty());
    assert_eq!(ask("completed.before:friday"), ["thursday"]);
    // Its own weekday is a week ago, as `due:monday` is a week ahead.
    assert_eq!(ask("completed.after:monday"), ["thursday"]);
    let report = at.json(&["report", "--json", "--since", "monday"]);
    assert_eq!(report["since"], json!("2026-12-20T23:00:00Z"));
    // A deadline is ahead: the Friday after this Monday.
    assert_eq!(at.titles("due.before:friday"), ["open"]);
}

/// Today is not before today, however it was typed and whatever UTC's date is.
#[test]
fn a_due_bound_is_the_day_it_names() {
    for (i, (tz, now, today)) in DAYS.iter().enumerate().take(8) {
        let at = At::new(&format!("due-bound-{i}"), tz, now);
        at.run(&["add", "word", "due:today"]);
        at.run(&["add", "date", &format!("due:{today}")]);
        at.run(&["add", "early", "--due", "today 00:01"]);
        at.run(&["add", "late", "--due", "today 23:58"]);
        at.run(&["add", "next", "--due", "tomorrow 00:01"]);
        at.run(&["add", "last", "--due", "yesterday 23:58"]);
        let here = format!("{tz} at {now}");
        let all = ["date", "early", "late", "word"];
        for day in ["today", *today, "0d"] {
            assert_eq!(at.titles(&format!("due.before:{day}")), ["last"], "{here}");
        }
        let within = at.titles("due.after:yesterday due.before:tomorrow");
        assert_eq!(within, ["date", "early", "last", "late", "word"], "{here}");
        assert_eq!(at.titles("due.after:today"), ["next"], "{here}");
        let mut held = all.to_vec();
        held.insert(2, "last");
        assert_eq!(at.titles("due.before:eod"), held, "{here}");
    }
}

/// `show` said "in 14 hours" of today and of tomorrow, and the surfaces counted the
/// days a task was late each in its own way (D387).
#[test]
fn every_surface_says_the_same_time_left_or_overdue() {
    let at = At::new("distance", "CET-1", "2026-12-28T09:00:00Z");
    at.run(&["add", "today", "due:today"]);
    at.run(&["add", "tomorrow", "due:tomorrow"]);
    at.run(&["add", "late", "due:2026-12-08"]);
    let card = |id: &str| at.run(&["show", id]);
    assert!(!card("1").contains("hours"), "{}", card("1"));
    assert!(!card("2").contains("hours"), "{}", card("2"));
    assert!(card("3").contains("8 Dec (20 days ago)"), "{}", card("3"));
    assert!(at.run(&["list"]).contains("20d ago"));
    let html = at.run(&["report", "--html"]);
    assert!(html.contains("overdue by 20d"));
    let mcp = |id: &str| at.mcp("tasqx_get_task", json!({"ref": id})).to_string();
    for (id, words) in [
        ("1", "(today)"),
        ("2", "(in 1 day)"),
        ("3", "(20 days ago)"),
    ] {
        assert!(mcp(id).contains(words), "{}", mcp(id));
    }
}

/// The page of a period that ends with today says what is late now, not what
/// will be when today is over.
#[test]
fn a_report_until_today_does_not_call_today_late() {
    let at = At::new("until", "EST5", "2026-12-21T12:00:00Z");
    at.run(&["add", "word", "due:today"]);
    at.run(&["add", "clock", "due:2026-12-21T20:00:00Z"]);
    let html = at.run(&["report", "--html", "--until", "today"]);
    let from = html.find(">Overdue<").expect("the figure");
    let figure: String = html[from..].chars().take(120).collect();
    assert!(figure.contains(">0<"), "{figure}");
}

/// Midnight UTC is a moment for what happened then, not a day (D377).
#[test]
fn a_stamp_on_midnight_utc_is_the_moment_it_says() {
    let mut at = At::new("stamp", "EST5", "2026-12-21T00:00:00Z");
    at.run(&["add", "edge"]);
    at.run(&["done", "1"]);
    at.now = "2026-12-21T01:00:00Z".into();
    let view = json!({"ref": "1", "view": "markdown"});
    for text in [
        at.mcp("tasqx_get_task", view).to_string(),
        at.run(&["show", "1"]),
    ] {
        assert!(text.contains("1 hour ago"), "{text}");
        assert!(!text.contains("in 4 hours"), "{text}");
    }
}

/// `today` and today's date are one deadline, so equally late.
#[test]
fn the_standup_counts_the_days_since_the_date() {
    let mut at = At::new("standup", "EST5", "2026-12-20T18:00:00Z");
    at.run(&["add", "date", "due:2026-12-20"]);
    at.run(&["add", "word", "due:today"]);
    at.now = "2026-12-21T07:00:00Z".into();
    let html = at.run(&["report", "--html"]);
    assert!(html.contains("overdue by 1d"));
    assert!(!html.contains("overdue by 2h"));
}

/// Late today is hours or minutes, also on the day of 25 hours (D387).
#[test]
fn the_standup_never_calls_a_time_today_a_day_late() {
    let mut at = At::new("standup-25", CENTRAL_EUROPE, "2026-10-24T22:00:00Z");
    at.run(&["add", "long", "--due", "today 00:10"]);
    at.run(&["add", "short", "--due", "today 23:20"]);
    at.now = "2026-10-25T22:50:00Z".into();
    let html = at.run(&["report", "--html"]);
    for late in ["overdue by 25h", "overdue by 30m"] {
        assert!(html.contains(late), "{late}");
    }
    assert!(!html.contains("overdue by 1d"));
}

/// A stamp is a moment also here: a task made on midnight UTC is as old as it is.
#[test]
fn a_task_made_on_midnight_utc_is_not_younger_for_it() {
    let mut at = At::new("age", "EST5", "2026-12-21T00:00:00Z");
    at.run(&["add", "edge"]);
    at.now = "2026-12-31T00:00:00Z".into();
    let why = at.json(&["why", "1", "--json"]);
    let age = why["urgency_breakdown"]["age"].as_f64();
    assert_eq!(age, Some(0.1), "ten days: {why}");
}

/// The overlay of a task counts its days from the first one of the store, and a
/// deadline can be before that.
#[test]
fn a_deadline_before_the_store_began_is_in_the_report() {
    let at = At::new("before", "UTC0", "2026-12-21T12:00:00Z");
    at.run(&["add", "Old", "--due", "2026-12-20"]);
    at.run(&["add", "None"]);
    let page = at.run(&["report", "--html"]);
    let from = page.find("<div id=\"ix\" hidden>").expect("the index") + 20;
    let index = &page[from..from + page[from..].find("</div>").expect("its end")];
    let index: Value = serde_json::from_str(index).expect("JSON");
    let due = |row: usize| index["t"][row][7].clone();
    assert_eq!((due(0), due(1)), (json!(-1), Value::Null), "{index}");
    assert!(
        page.contains("n === null"),
        "and the page tells the two apart"
    );
}

/// A daemon that ends with the test, also when an assertion fails.
struct Daemon(std::process::Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A daemon refuses a pinned clock, so this reads the real one, in the zone
/// whose date is never UTC's at this hour. The asker says it is in UTC: a filter
/// is read by the daemon, on the day of the daemon's machine.
#[test]
fn a_daemon_counts_days_in_its_own_zone() {
    use jiff::ToSpan;
    let now = || tasqx_core::clock::now().to_zoned(jiff::tz::TimeZone::UTC);
    let (tz, ahead) = match now().hour() {
        0..=11 => ("WEST12", -12),
        _ => ("EAST-12", 12),
    };
    let day_there = || (&now() + ahead.hours()).date().to_string();
    let w = world::world("local-day");
    let db = w.daemon_db.to_string_lossy().into_owned();
    let mut c = common::raw_bin(&w.config_dir, &w.env_db);
    c.env("TZ", tz)
        .args(["daemon", "--socket", &w.sock, "--db", &db])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let _daemon = Daemon(c.spawn().expect("spawn the daemon"));
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while tasqx_core::daemon::try_connect(&w.sock).is_none() {
        assert!(std::time::Instant::now() < until, "no daemon at {}", w.sock);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    let ask = |args: &[&str]| {
        let mut c = world::via_daemon(&w);
        let out = c.env("TZ", "UTC0").args(args).output().expect("run tasqx");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {err}");
        String::from_utf8(out.stdout).expect("UTF-8")
    };
    let today = day_there();
    ask(&["add", "today", &format!("due:{today}")]);
    ask(&["add", "tomorrow", &format!("due:{}", days_after(&today, 1))]);
    let list = ask(&["list", "due.before:tomorrow", "--json"]);
    let tasks: Value = serde_json::from_str(&list).expect("JSON");
    // Midnight there can pass in between; then the day it was says nothing.
    if day_there() == today {
        assert_eq!(tasks["count"], json!(1), "{tz}: {list}");
        assert_eq!(tasks["tasks"][0]["title"], json!("today"), "{tz}");
    }
}
