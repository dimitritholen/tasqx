//! The driver, on a recording terminal and a store in memory.

mod fresh;
mod reader;
mod refresh;

use super::*;
use serde_json::{json, Value};

/// The working set, with no task to keep selected.
const NO_ASK: tui::pick::Ask = tui::pick::Ask {
    filter: Vec::new(),
    task: None,
    say_missing: true,
};

/// #1124: the one pager hands each page the base params plus its own
/// `offset`, follows `next_offset` to the end, and stops on a page that
/// does not advance rather than looping.
/// Review round 1: at 39x11 the picker showed only the size warning, and
/// `s` there started the task under the hidden cursor. Every key but the
/// way out does nothing until the window is big enough again; the store
/// is the proof.
#[test]
fn under_the_floor_a_hidden_s_starts_nothing() {
    use crate::tui::testing::{Recording, Script};
    let mut be = Backend::Local(tasqx_core::Engine::open_in_memory().expect("store"));
    be.call("task.add", &json!({ "title": "hidden" })).unwrap();
    let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
    let mut term = ratatui::Terminal::new(Recording::new(39, 11)).unwrap();
    let mut input = Script::new().ch('s').ch('q');
    let (body, _) = pick_on(&mut term, &mut input, &mut be, &ctx, NO_ASK)
        .expect("terminal")
        .expect("store");
    assert!(body["short_id"].is_null(), "{body}");
    let task = be.call("task.get", &json!({ "ref": "1" })).unwrap();
    assert_eq!(task["status"], "pending", "a hidden s started the task");
    assert_eq!(input.remaining(), 0);
}

/// Round 2 of the review: the gate read the size BEFORE the draw, so a
/// window shrunk between that read and the draw showed the warning while
/// the keys still acted on the full screen. The gate now follows the
/// frame that was drawn. Size queries: 1 is `Terminal::new`, 2 the
/// loop's own read, 3 the draw's.
#[test]
fn a_resize_between_the_size_read_and_the_draw_still_gates_keys() {
    use crate::tui::testing::{Recording, Script};
    let mut be = Backend::Local(tasqx_core::Engine::open_in_memory().expect("store"));
    be.call("task.add", &json!({ "title": "hidden" })).unwrap();
    let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
    let backend = Recording::new(80, 24).resized_at_query(3, 39, 11);
    let mut term = ratatui::Terminal::new(backend).unwrap();
    let mut input = Script::new().ch('s').ch('q');
    let (body, _) = pick_on(&mut term, &mut input, &mut be, &ctx, NO_ASK)
        .expect("terminal")
        .expect("store");
    assert_eq!(term.get_frame().area().width, 39, "the shrink never landed");
    assert!(body["short_id"].is_null(), "{body}");
    let task = be.call("task.get", &json!({ "ref": "1" })).unwrap();
    assert_eq!(
        task["status"], "pending",
        "a key under the warning started the task"
    );
}

/// Review round 1: pick and the work chooser read the clock once, as
/// they opened, so a run's clock stood still while the reader moved. The
/// run here was started by an earlier process: the store is closed and
/// opened again, and the screen reads only what it persisted. Each
/// redraw measures `now - active_since` at the instant it is drawn.
#[test]
fn a_running_clock_read_from_a_reopened_store_moves_at_every_redraw() {
    use crate::tui::testing::{Recording, Script};
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("tasks.db");
    let db = db.to_str().unwrap();
    let since = {
        let mut be = Backend::Local(tasqx_core::Engine::open(db).expect("store"));
        be.call("task.add", &json!({ "title": "ferry timetable" }))
            .unwrap();
        be.call("task.start", &json!({ "ref": "1" })).unwrap();
        let t = be.call("task.get", &json!({ "ref": "1" })).unwrap();
        t["active_since"]
            .as_str()
            .unwrap()
            .parse::<jiff::Timestamp>()
            .unwrap()
    };
    let mut be = Backend::Local(tasqx_core::Engine::open(db).expect("reopened"));
    let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
    let at = |mins: i64| since + jiff::SignedDuration::from_mins(mins);
    let shown = |app: &tui::pick::App| {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
        term.draw(|f| tui::pick::render(app, f)).unwrap();
        let buf = term.backend().buffer().clone();
        (0..buf.area().height)
            .map(|y| (0..80).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let mut app = open_pick(&mut be, &ctx, &[], None, at(12)).expect("candidates");
    assert!(shown(&app).contains("* 12m"), "{}", shown(&app));

    // Two frames: one before `j`, one before `q`, each a minute apart.
    let mut ticks = vec![at(16), at(17)].into_iter();
    let mut read = 0;
    let mut clock = || {
        read += 1;
        ticks.next().expect("a frame read the clock twice")
    };
    let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
    let mut input = Script::new().ch('j').ch('q');
    let chosen =
        pick_loop_at(&mut term, &mut input, &mut be, &mut app, &mut clock).expect("terminal");
    assert_eq!(chosen, None);
    assert_eq!(read, 2, "the clock is read once per frame");
    let text = shown(&app);
    assert!(text.contains("* 17m"), "{text}");
    let task = be.call("task.get", &json!({ "ref": "1" })).unwrap();
    assert_eq!(task["active_since"], json!(since.to_string()), "{task}");
}

/// A store where #2 is the next `water the plants`, the successor its
/// completion made.
pub(crate) fn with_a_successor() -> Backend {
    let mut be = Backend::Local(tasqx_core::Engine::open_in_memory().expect("store"));
    be.call(
        "task.add",
        &json!({ "title": "water the plants", "recurrence": "daily", "due": "2026-09-01" }),
    )
    .unwrap();
    be.call("task.done", &json!({ "ref": "1" })).unwrap();
    let two = be.call("task.get", &json!({ "ref": "2" })).unwrap();
    assert_eq!(two["title"], "water the plants");
    be
}

/// What can happen behind an open screen: the completion is undone, which
/// takes #2 back, and an import brings a task that takes the number.
pub(crate) fn hand_two_to_another_task(be: &mut Backend) {
    be.call("event.revert", &json!({})).unwrap();
    be.call(
        "store.import",
        &json!({ "tasks": [{
            "id": "0197f000-0000-7000-8000-000000000002",
            "short_id": 2,
            "title": "wipe the disk",
        }] }),
    )
    .unwrap();
    untouched(be);
}

/// #2 is the other task, and nothing was done to it.
pub(crate) fn untouched(be: &mut Backend) {
    let two = be.call("task.get", &json!({ "ref": "2" })).unwrap();
    assert_eq!(two["title"], "wipe the disk");
    assert_eq!(two["status"], "pending", "{two}");
    assert!(two["claimed_by"].is_null(), "{two}");
}

/// The screen as `app` would draw it.
pub(crate) fn text_of(app: &tui::pick::App, w: u16, h: u16) -> String {
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
    term.draw(|f| tui::pick::render(app, f)).unwrap();
    let buf = term.backend().buffer().clone();
    (0..h)
        .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Review of D320: the screen read and started by short id, so a number
/// that passed to another task while it was open had that task's card
/// shown and its clock started. It goes by the UUID now, and a task that
/// is gone is said to be, with nothing done.
#[test]
fn a_number_that_passed_to_another_task_is_neither_read_nor_started() {
    use crate::tui::testing::{Recording, Script};
    use ratatui::crossterm::event::KeyCode;
    const NOW: std::time::Duration = std::time::Duration::ZERO;
    let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
    let filter = ["@working".to_string()];
    let open = |be: &mut Backend| {
        let app = open_pick(be, &ctx, &filter, None, crate::clock::now()).unwrap();
        assert_eq!(app.selected().unwrap().short_id, 2);
        app
    };
    let drive = |be: &mut Backend, app: &mut tui::pick::App, mut keys: Script| {
        let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
        let chosen = pick_loop(&mut term, &mut keys, be, app).unwrap();
        assert_eq!(keys.remaining(), 0);
        chosen
    };
    // Left with ctrl-c rather than q, so what the last key said stands.
    // From the list: Enter, then `s`.
    for (key, said) in [
        (KeyCode::Enter, "#2 no longer exists; nothing opened"),
        (KeyCode::Char('s'), "#2 no longer exists; nothing started"),
    ] {
        let mut be = with_a_successor();
        let mut app = open(&mut be);
        hand_two_to_another_task(&mut be);
        let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
        let mut keys = Script::new().key(NOW, key);
        let end = pick_loop(&mut term, &mut keys, &mut be, &mut app);
        assert!(end.is_err(), "the screen closed: {end:?}");
        let text = text_of(&app, 80, 24);
        assert!(text.contains(said), "{text}");
        assert!(!text.contains("wipe the disk"), "{text}");
        untouched(&mut be);
    }
    // From a card that was read before the number passed on.
    let mut be = with_a_successor();
    let mut app = open(&mut be);
    let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
    let mut keys = Script::new().key(NOW, KeyCode::Enter).ch('j');
    assert!(pick_loop(&mut term, &mut keys, &mut be, &mut app).is_err());
    assert!(text_of(&app, 80, 24).contains("water the plants"));
    hand_two_to_another_task(&mut be);
    assert!(pick_loop(&mut term, &mut Script::new().ch('s'), &mut be, &mut app).is_err());
    let text = text_of(&app, 80, 24);
    assert!(text.contains("nothing started"), "{text}");
    untouched(&mut be);
    // After the choice, before the start.
    let mut be = with_a_successor();
    let mut app = open(&mut be);
    let chosen = drive(&mut be, &mut app, Script::new().ch('s'));
    assert_eq!(chosen.as_ref().map(|c| c.short_id), Some(2));
    hand_two_to_another_task(&mut be);
    let e = finish_pick(&mut be, &ctx, None, &app, chosen).unwrap_err();
    assert_eq!(e.message, "#2 no longer exists; nothing started");
    assert_eq!(e.code, ErrorCode::NotFound);
    untouched(&mut be);
}

/// Review of #180: the start's answer names the task by the number and
/// title it has when it starts, not by the row it was chosen on. A number
/// that moved on sent a script that follows it to another task.
#[test]
fn the_start_reports_the_number_and_title_the_task_has_now() {
    let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
    let mut be = with_a_successor();
    let app = open_pick(&mut be, &ctx, &[], None, crate::clock::now()).unwrap();
    let id = app.selected().unwrap().id.clone();
    renumber(&mut be, 2, 50);
    let title = json!({ "ref": 50, "set": { "title": "water the ferns" } });
    be.call("task.modify", &title).unwrap();
    let other = json!({ "id": "0197f000-0000-7000-8000-000000000002", "short_id": 2,
        "title": "wipe the disk" });
    be.call("store.import", &json!({ "tasks": [other] }))
        .unwrap();
    let chosen = Some(Chosen { short_id: 2, id });
    let (body, text) = finish_pick(&mut be, &ctx, None, &app, chosen).unwrap();
    assert_eq!(body["short_id"], 50, "{body}");
    assert_eq!(body["title"], "water the ferns", "{body}");
    assert!(text.contains("water the ferns"), "{text}");
    assert!(!text.contains("wipe the disk"), "{text}");
    untouched(&mut be);
}

/// Give task `from` the number `to`, which a merge from another machine can
/// do: the same UUID under another number. No call does it, so the store is
/// written directly.
pub(crate) fn renumber(be: &mut Backend, from: i64, to: i64) {
    let Backend::Local(engine) = be else {
        panic!("a store in memory")
    };
    let sql = format!("UPDATE tasks SET short_id = {to} WHERE short_id = {from};");
    engine.conn().execute_batch(&sql).expect("renumbered");
    let moved = be.call("task.get", &json!({ "ref": to })).unwrap();
    assert!(moved["short_id"] == to, "{moved}");
}

/// In `pick` Enter reads, so it is never refused (D320): a quick second
/// press opens the card, on a terminal without releases too. Held on, it
/// opens that card and does nothing more.
#[test]
fn enter_after_a_search_opens_the_card_at_once_and_held_does_no_more() {
    use crate::tui::testing::{Recording, Script};
    use ratatui::crossterm::event::KeyCode::Enter;
    let ms = std::time::Duration::from_millis;
    let mut be = Backend::Local(tasqx_core::Engine::open_in_memory().expect("store"));
    be.call("task.add", &json!({ "title": "ferry fares" }))
        .unwrap();
    let before = be.call("task.get", &json!({ "ref": "1" })).unwrap();
    let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
    for presses in [2, 40] {
        let mut keys = "/ferry".chars().fold(Script::new(), Script::ch);
        for _ in 0..presses {
            keys = keys.key(ms(33), Enter);
        }
        let mut app = open_pick(&mut be, &ctx, &[], None, crate::clock::now()).unwrap();
        let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
        let end = pick_loop(&mut term, &mut keys, &mut be, &mut app);
        assert!(end.is_err(), "the screen closed: {end:?}");
        assert_eq!(keys.remaining(), 0);
        let text = text_of(&app, 80, 24);
        assert_eq!(app.mode(), tui::list::Mode::Detail, "{text}");
        assert!(text.contains("ferry fares"), "{text}");
    }
    let after = be.call("task.get", &json!({ "ref": "1" })).unwrap();
    assert_eq!(after, before);
}

#[test]
fn the_pager_walks_next_offset_and_stops_when_it_does_not_advance() {
    let mut seen: Vec<Value> = Vec::new();
    let pages = task_list_pages(
        |p| {
            seen.push(p.clone());
            Ok(match p["offset"].as_u64().unwrap() {
                0 => json!({ "tasks": [1], "next_offset": 2 }),
                2 => json!({ "tasks": [2], "next_offset": 2 }),
                _ => unreachable!("a stalled page must end the walk"),
            })
        },
        json!({ "filter": "@working", "limit": 2 }),
    )
    .unwrap();
    assert_eq!(pages.len(), 2);
    assert_eq!(
        seen[0],
        json!({ "filter": "@working", "limit": 2, "offset": 0 })
    );
    assert_eq!(seen[1]["offset"], 2);
    assert_eq!(seen[1]["filter"], "@working");
}
