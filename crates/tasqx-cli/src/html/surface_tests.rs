//! The page, `tasqx chart burndown` and the dashboard over one imported store.

use jiff::{Timestamp, ToSpan};
use serde_json::{json, Value};
use tasqx_core::{dispatch, Engine};

use super::model::Model;
use super::period::{day_of, Period};
use crate::backend::Backend;
use crate::chart;
use crate::tui::dashboard_screen::{burndown_members, dashboard_data, events_since};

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

fn chart_series(engine: &Engine) -> Vec<u32> {
    let today = chart::today();
    let (members, _) = burndown_members(engine, &[]).unwrap();
    let events = events_since(engine, today, DAYS + 1).unwrap();
    let series = chart::burndown(&events, &members, DAYS, today);
    series.iter().map(|p| p.remaining).collect()
}

fn page_series(engine: &Engine, now: Timestamp) -> Vec<u32> {
    let export = dispatch(engine, "store.export", &json!({})).unwrap();
    let members = chart::members_of(&export, day_of(now));
    let none = Default::default();
    let period = Period::new(&Value::Null, now).unwrap();
    let model = Model::new(&export, &members, &none, &none, now, period);
    let all: Vec<usize> = (0..model.tasks.len()).collect();
    (0..DAYS as i64)
        .rev()
        .map(|back| model.open_at(&all, day_of(now) - back.days()) as u32)
        .collect()
}

/// #170: the three draw an imported task's open days, and draw the same ones.
#[test]
fn the_page_the_chart_and_the_dashboard_agree_on_an_imported_store() {
    let now = crate::clock::now();
    let engine = imported_store(now);
    let chart = chart_series(&engine);
    assert_eq!(chart, [0, 2, 2, 2, 2, 1, 1], "six days ago to today");
    assert_eq!(page_series(&engine, now), chart, "the report page");

    let mut backend = Backend::Local(engine);
    let dashboard = dashboard_data(&mut backend, DAYS, now, day_of(now)).unwrap();
    let series = dashboard.burndown.series.iter().map(|p| p.remaining);
    assert_eq!(series.collect::<Vec<_>>(), chart, "the dashboard");
    assert_eq!(dashboard.burndown.scope, [0, 2, 2, 2, 2, 2, 2]);
}
