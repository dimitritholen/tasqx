//! Task #741: `pick` reads its list again when the store changed, as the
//! dashboard does, and stays on the task it was on.

use std::time::Duration;

use ratatui::crossterm::event::KeyCode::{self, Char, Enter};
use serde_json::json;

use super::super::{open_pick, pick_loop};
use crate::backend::Backend;
use crate::tui;
use crate::tui::testing::harbor::{call, harbor, plain, rows_of};
use crate::tui::testing::{Recording, Script, Slow};

/// Past one tick, so the key that follows meets the list as it is now.
const TICK: Duration = Duration::from_secs(6);

/// `pick` over the harbor queue after `keys`.
fn opened(be: &mut Backend, keys: &[KeyCode]) -> tui::pick::App {
    let mut app = open_pick(be, &plain(), &[], None, crate::clock::now()).unwrap();
    let script = |s: Script, k: &KeyCode| s.key(Duration::ZERO, *k);
    drive(be, &mut app, keys.iter().fold(Script::new(), script));
    app
}

/// Run `keys` until the script ends, and give the screen at 80x24.
fn drive(be: &mut Backend, app: &mut tui::pick::App, mut keys: impl tui::Input) -> String {
    let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
    let end = pick_loop(&mut term, &mut keys, be, app);
    assert!(end.is_err(), "the screen closed: {end:?}");
    let mut shown = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    shown.draw(|f| tui::pick::render(app, f)).unwrap();
    rows_of(shown.backend().buffer()).join("\n")
}

/// The screen one tick later, after a key that does nothing.
fn after_a_tick(be: &mut Backend, app: &mut tui::pick::App) -> String {
    let resize = ratatui::crossterm::event::Event::Resize(80, 24);
    drive(be, app, Script::new().event(TICK, resize))
}

#[test]
fn a_change_from_outside_shows_and_the_selection_stays_on_its_task() {
    let mut be = harbor();
    let mut app = opened(&mut be, &[Char('j'), Char('j')]);
    let on = app.selected().unwrap().short_id;
    let first = app.rows()[0].short_id;
    assert_ne!(on, first);
    call(&mut be, "task.done", json!({ "ref": first }));
    call(
        &mut be,
        "task.modify",
        json!({ "ref": on, "set": { "title": "Paint the buoys" } }),
    );
    call(
        &mut be,
        "task.add",
        json!({ "title": "Oil the winch", "project": "harbor" }),
    );

    let shown = after_a_tick(&mut be, &mut app);
    assert!(shown.contains("Paint the buoys"), "{shown}");
    assert!(app.rows().iter().any(|r| r.title == "Oil the winch"));
    assert!(app.rows().iter().all(|r| r.short_id != first), "{shown}");
    assert_eq!(app.selected().unwrap().short_id, on, "{shown}");
}

/// The row that takes its place is another task: that is said before a key
/// can act on it.
#[test]
fn a_selected_task_that_left_the_list_is_named() {
    for keys in [&[Char('j')][..], &[Char('j'), Enter]] {
        let mut be = harbor();
        let mut app = opened(&mut be, keys);
        let on = app.selected().unwrap().short_id;
        call(&mut be, "task.done", json!({ "ref": on }));
        let shown = after_a_tick(&mut be, &mut app);
        assert!(
            shown.contains(&format!("#{on} is no longer in this list")),
            "{shown}"
        );
        assert_eq!(app.mode(), tui::list::Mode::List);
        assert_eq!(app.cursor(), 1, "{shown}");
    }
}

/// An open task is read again too, and a typed search still holds.
#[test]
fn an_open_task_and_a_search_live_through_a_refresh() {
    let mut be = harbor();
    let mut app = opened(
        &mut be,
        &[Char('/'), Char('f'), Char('e'), Char('r'), Enter, Enter],
    );
    let (on, listed) = (app.selected().unwrap().short_id, app.matches().len());
    assert!(listed < app.rows().len());
    call(
        &mut be,
        "annotation.add",
        json!({ "ref": on, "body": "Seen at dawn." }),
    );
    let shown = after_a_tick(&mut be, &mut app);
    assert!(shown.contains("Seen at dawn."), "{shown}");
    assert_eq!(app.matches().len(), listed);
    assert_eq!(app.selected().unwrap().short_id, on);
}

/// The wait for a key is cut in ticks: the chooser must still see one long
/// wait, or it takes a fresh Enter for a held one and does nothing (D320).
#[test]
fn an_enter_after_a_tick_is_a_fresh_press() {
    let mut be = harbor();
    let mut app = open_pick(&mut be, &plain(), &[], None, crate::clock::now())
        .unwrap()
        .choosing(None);
    let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
    let mut keys = Script::new().key(Duration::from_millis(5_100), Enter);
    let chosen = pick_loop(&mut term, &mut keys, &mut be, &mut app).expect("a fresh Enter");
    assert_eq!(chosen.unwrap().short_id, app.rows()[0].short_id);
}

/// `work`'s chooser offers what a launch can claim, also after a refresh: a
/// task that somebody started in the meantime is not one of them.
#[test]
fn the_chooser_still_offers_only_what_it_can_launch() {
    let mut be = harbor();
    let mut app = open_pick(&mut be, &plain(), &[], None, crate::clock::now())
        .unwrap()
        .choosing(None);
    let taken = app.rows()[1].short_id;
    call(&mut be, "task.start", json!({ "ref": taken }));
    let shown = after_a_tick(&mut be, &mut app);
    assert!(app.rows().iter().all(|r| r.short_id != taken), "{shown}");
}

/// Sent at the task that left, before the frame that shows another one there.
const QUEUED: Duration = Duration::from_millis(5_001);
/// Slower than a held key repeats, and after the frame.
const FRESH: Duration = Duration::from_secs(2);

/// `pick`, or `work`'s chooser, with its second task done elsewhere.
fn second_task_done(be: &mut Backend, choose: bool) -> (tui::pick::App, i64) {
    let mut app = open_pick(be, &plain(), &[], None, crate::clock::now()).unwrap();
    if choose {
        app = app.choosing(None);
    }
    drive(be, &mut app, Script::new().ch('j'));
    let on = app.selected().unwrap().short_id;
    call(be, "task.done", json!({ "ref": on }));
    (app, on)
}

/// The key was meant for the task that was on the screen. A held key goes on
/// after it, and a queued move does not make the next one the reader's.
#[test]
fn a_key_sent_at_a_task_that_left_does_not_act_on_the_next_one() {
    let repeat = Duration::from_millis(33);
    for (choose, act) in [(false, Char('s')), (true, Enter)] {
        let queued = [
            Script::new().key(QUEUED, act),
            Script::new().key(QUEUED, act).key(repeat, act),
            Script::new()
                .key(QUEUED, Char('j'))
                .key(Duration::ZERO, act),
        ];
        for keys in queued {
            let mut be = harbor();
            let (mut app, on) = second_task_done(&mut be, choose);
            let shown = drive(&mut be, &mut app, keys);
            // `drive` has seen that nothing started; the screen says why. The
            // chooser has its own sentence for an Enter that is held (D320).
            let why = format!("#{on} is no longer in this list");
            let held = choose && shown.contains("then press enter again to launch");
            assert!(shown.contains(&why) || held, "{shown}");
        }
        let fresh = [
            Script::new().key(QUEUED, act).key(FRESH, act),
            Script::new().key(QUEUED + FRESH, act),
        ];
        for mut keys in fresh {
            let mut be = harbor();
            let (mut app, _) = second_task_done(&mut be, choose);
            let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
            let chosen = pick_loop(&mut term, &mut keys, &mut be, &mut app).expect("a fresh key");
            assert_eq!(
                chosen.unwrap().short_id,
                app.selected().unwrap().short_id,
                "{act:?}"
            );
        }
    }
}

/// A search that found nothing gets its first match in a refresh: a key from
/// before that was sent at no task at all.
#[test]
fn a_key_sent_at_an_empty_search_does_not_act_on_its_first_match() {
    for (choose, act) in [(false, Char('s')), (true, Enter)] {
        for (wait, starts) in [(QUEUED, false), (QUEUED + FRESH, true)] {
            let mut be = harbor();
            let mut app = open_pick(&mut be, &plain(), &[], None, crate::clock::now()).unwrap();
            if choose {
                app = app.choosing(None);
            }
            let search = "/zeppelin".chars().fold(Script::new(), Script::ch);
            drive(&mut be, &mut app, search.key(FRESH, Enter));
            assert_eq!(app.mode(), tui::list::Mode::List);
            assert!(app.selected().is_none());
            let added = json!({ "title": "Moor the zeppelin", "project": "harbor" });
            call(&mut be, "task.add", added);
            let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
            let mut keys = Script::new().key(wait, act);
            let end = pick_loop(&mut term, &mut keys, &mut be, &mut app);
            assert_eq!(app.selected().unwrap().title, "Moor the zeppelin");
            assert_eq!(end.is_ok(), starts, "{act:?} after {wait:?}: {end:?}");
        }
    }
}

/// The same when `s` itself finds that the task is gone: the second press of
/// two quick ones was meant for that task too.
#[test]
fn a_second_s_does_not_start_the_task_that_moved_up() {
    let mut be = harbor();
    // #15 is done, which made #16: undoing that takes #16 back out.
    let daily = json!({ "title": "sweep the quay", "recurrence": "daily", "due": "2026-07-26" });
    call(&mut be, "task.add", daily);
    call(&mut be, "task.done", json!({ "ref": 15 }));
    let mut app = opened(&mut be, &[]);
    assert_eq!(app.selected().unwrap().short_id, 16);
    call(&mut be, "event.revert", json!({}));
    let shown = drive(&mut be, &mut app, Script::new().ch('s').ch('s'));
    assert_eq!(app.selected().unwrap().short_id, 1);
    assert!(shown.contains("#16 no longer exists"), "{shown}");
}

/// The search still remembers the task it began on. A better match that comes
/// in does not take the place of the one that is selected now.
#[test]
fn a_better_match_does_not_displace_the_selected_one() {
    let mut be = harbor();
    // Off the first row, then a word that only other tasks have.
    let mut app = opened(&mut be, &[Char('j'), Char('/')]);
    let begun = app.selected().unwrap().short_id;
    drive(
        &mut be,
        &mut app,
        Script::new().ch('m').ch('o').ch('o').ch('r'),
    );
    let on = app.selected().unwrap().short_id;
    assert_ne!(on, begun);
    let better = json!({ "title": "moor", "priority": "H", "project": "harbor" });
    call(&mut be, "task.add", better);
    let shown = after_a_tick(&mut be, &mut app);
    let first = app.matches()[0];
    assert_eq!(app.rows()[first].title, "moor", "{shown}");
    assert_eq!(app.selected().unwrap().short_id, on, "{shown}");
    assert!(!shown.contains("no longer in this list"), "{shown}");
}

/// A store that takes longer than a tick to fail: the next check is a tick
/// after the end of this one, so keys are read in between.
#[test]
fn a_store_that_times_out_does_not_take_the_keys() {
    let keys = Script::new().key(TICK, Char('q'));
    let (mut keys, mut be) = Slow::over(harbor(), TICK, keys);
    let mut app = open_pick(&mut be, &plain(), &[], None, crate::clock::now()).unwrap();
    keys.down.set(true);
    let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
    let left = pick_loop(&mut term, &mut keys, &mut be, &mut app).expect("the q");
    assert!(left.is_none());
    assert_eq!(keys.marks(), 1);
}

/// The warning goes when the store answers, not at the next key: it stands
/// where the key bar is.
#[test]
fn a_read_that_works_again_takes_its_warning_away() {
    let resize = || {
        let event = ratatui::crossterm::event::Event::Resize(80, 24);
        Script::new().event(TICK, event)
    };
    let (keys, mut be) = Slow::over(harbor(), Duration::ZERO, resize());
    let mut app = open_pick(&mut be, &plain(), &[], None, crate::clock::now()).unwrap();
    let bar = drive(&mut be, &mut app, keys.clone());
    keys.down.set(true);
    keys.then(resize());
    let shown = drive(&mut be, &mut app, keys.clone());
    assert!(shown.contains("could not be read again"), "{shown}");
    keys.down.set(false);
    keys.then(resize());
    assert_eq!(drive(&mut be, &mut app, keys), bar);
}

/// Why a key did nothing does not hide that the list is no longer read.
#[test]
fn a_failed_read_shows_over_an_earlier_refusal() {
    let (keys, mut be) = Slow::over(harbor(), Duration::ZERO, Script::new().ch('s'));
    let mut app = open_pick(&mut be, &plain(), &[], None, crate::clock::now()).unwrap();
    let on = app.selected().unwrap().short_id;
    call(&mut be, "task.done", json!({ "ref": on }));
    let refused = drive(&mut be, &mut app, keys.clone());
    assert!(!refused.contains("could not be read again"), "{refused}");
    keys.down.set(true);
    let resize = ratatui::crossterm::event::Event::Resize(80, 24);
    keys.then(Script::new().event(TICK, resize));
    let shown = drive(&mut be, &mut app, keys);
    assert_ne!(refused.lines().last(), shown.lines().last());
    assert!(shown.contains("could not be read again"), "{shown}");
}

/// One read says whether the store moved and is what the list is kept at.
#[test]
fn a_refresh_reads_the_mark_once() {
    let resize = ratatui::crossterm::event::Event::Resize(80, 24);
    let keys = Script::new().event(TICK, resize);
    let (keys, mut be) = Slow::over(harbor(), Duration::ZERO, keys);
    let mut app = open_pick(&mut be, &plain(), &[], None, crate::clock::now()).unwrap();
    let before = keys.marks();
    drive(&mut be, &mut app, keys.clone());
    assert_eq!(keys.marks() - before, 1);
}
