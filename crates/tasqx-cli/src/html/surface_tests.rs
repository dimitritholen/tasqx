//! The page, `tasqx chart burndown` and the dashboard over one imported store,
//! each through its own entry point.

use jiff::{Timestamp, ToSpan};
use serde_json::json;
use tasqx_core::Engine;

use super::period::day_of;
use super::{generate_at, Options};
use crate::backend::Backend;
use crate::command::ChartKind;
use crate::theme::{self, Ctx};
use crate::tui::dashboard_screen::dashboard_data;
use crate::verbs::run_chart;

const DAYS: usize = 7;

/// A store whose tasks came in without their events: one finished yesterday,
/// one cancelled, one open, all three created five days before `now`.
fn imported_store(now: Timestamp) -> Engine {
    let days_ago = |n: i64| (now - (24 * n).hours()).to_string();
    let task = |n: u8, status: &str, completed: Option<String>| {
        json!({ "id": format!("00000000-0000-7000-8000-{n:012}"), "short_id": n,
                "title": status, "status": status, "created": days_ago(5),
                "modified": days_ago(1), "completed": completed })
    };
    let engine = Engine::open_in_memory().unwrap();
    let tasks = [
        task(1, "done", Some(days_ago(1))),
        task(2, "cancelled", None),
        task(3, "pending", None),
    ];
    engine.store_import(&json!({ "tasks": tasks })).unwrap();
    engine
}

/// `tasqx chart burndown --days 7`, as the verb answers it.
fn chart_series(engine: &Engine) -> Vec<u64> {
    let ctx = Ctx::new(theme::default_theme(), theme::Caps::PLAIN);
    let kind = ChartKind::Burndown {
        filter: Vec::new(),
        project: None,
        days: Some(DAYS),
    };
    let (answer, _) = run_chart(engine, &ctx, Some(kind)).unwrap();
    let points = answer["series"].as_array().unwrap();
    points
        .iter()
        .map(|p| p["remaining"].as_u64().unwrap())
        .collect()
}

/// The open count the report's band gives for the period ending two days ago,
/// the last day the finished task was open.
fn page_open_two_days_ago(engine: &Engine, now: Timestamp) -> bool {
    let th = theme::builtin("nord").unwrap();
    let until = (day_of(now) - 1.day())
        .to_zoned(jiff::tz::TimeZone::UTC)
        .unwrap();
    let params = json!({ "until": until.timestamp().to_string() });
    let doc = generate_at(engine, &th, &params, Options::default(), now).unwrap();
    let band = &doc[doc.find("id=\"band\"").unwrap()..];
    band.contains("open 2")
}

/// #170: the three draw an imported task's open days, and draw the same ones.
#[test]
fn the_page_the_chart_and_the_dashboard_agree_on_an_imported_store() {
    let now = crate::clock::now();
    let engine = imported_store(now);
    let chart = chart_series(&engine);
    assert_eq!(chart, [0, 2, 2, 2, 2, 1, 1], "six days ago to today");
    assert!(page_open_two_days_ago(&engine, now), "the report's band");

    let mut backend = Backend::Local(engine);
    let dashboard = dashboard_data(&mut backend, DAYS, now, day_of(now)).unwrap();
    let series = dashboard.burndown.series.iter();
    let series: Vec<u64> = series.map(|p| u64::from(p.remaining)).collect();
    assert_eq!(series, chart, "the dashboard");
    assert_eq!(dashboard.burndown.scope, [0, 2, 2, 2, 2, 2, 2]);
}

/// #290: a title with a mark that turns the direction of text arrives without
/// it, in the page's own text and in the index its search reads.
#[test]
fn the_page_holds_no_mark_that_turns_text() {
    let now = crate::clock::now();
    let engine = Engine::open_in_memory().unwrap();
    let add = json!({ "title": "pay \u{202e}the\u{2069} bill" });
    engine.task_add(&add).unwrap();
    let th = theme::builtin("nord").unwrap();
    let doc = generate_at(&engine, &th, &json!({}), Options::default(), now).unwrap();
    assert!(doc.contains("pay the bill"));
    assert!(!doc.contains(['\u{202e}', '\u{2069}']));
}
