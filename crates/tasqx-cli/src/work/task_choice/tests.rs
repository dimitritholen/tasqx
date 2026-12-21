use tasqx_core::Engine;

use super::super::launch::launch;
use super::super::launch_decided;
use super::super::questions::{decide, AgentQuestion, Target};
use super::*;

/// Task #72: from the key presses to the launch, with a stub where the
/// agent would start. The ID on the marked row is the one handed over,
/// once; Enter in the search, a query that matches nothing and leaving
/// hand over nothing.
#[test]
fn the_chooser_launches_the_id_it_shows_exactly_once_or_nothing() {
    use crate::tui::testing::{Recording, Script};
    use ratatui::crossterm::event::KeyCode::{Down, Enter, Esc};
    let ms = std::time::Duration::from_millis;
    let mut be = Backend::Local(Engine::open_in_memory().unwrap());
    for t in ["ferry fares", "tide tables", "ferry deck", "boarding ramp"] {
        be.call("task.add", &json!({ "title": t })).unwrap();
    }
    let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
    // The keys, and whether a launch is due at the end of them.
    // Each Enter is let go, and the first comes after the one that ran the
    // command has been.
    let scripts = [
        (vec![Enter], true),
        (vec![Down, Down, Enter], true),
        (vec![Down, Enter, Enter], true),
        (vec![Enter, Enter], true),
        (vec![Enter, Esc, Esc], false),
        (vec![Esc], false),
    ];
    for (search, scripts) in [
        ("", [&scripts[0], &scripts[1], &scripts[5]]),
        ("/ferry", [&scripts[2], &scripts[3], &scripts[4]]),
    ] {
        for (keys, due) in scripts {
            let mut app = chooser(&mut be, &ctx).unwrap();
            let mut script = search.chars().fold(Script::new(), Script::ch);
            script = script.up(ms(40), Enter);
            for k in keys {
                script = script.tap(ms(90), *k);
            }
            let (got, shown) = drive(&mut be, &mut app, script);
            assert_eq!(got.len(), usize::from(*due), "{search} {keys:?}: {got:?}");
            if *due {
                assert_eq!(got[0], shown, "{search} {keys:?}");
            }
        }
    }
    // Nothing matches: Enter, however often, reaches no launch.
    let mut app = chooser(&mut be, &ctx).unwrap();
    let mut script = "/zzqx".chars().fold(Script::new(), Script::ch);
    for k in [Enter, Enter, Enter] {
        script = script.tap(ms(90), k);
    }
    let (got, _) = drive(&mut be, &mut app, script.ch('q'));
    assert_eq!(got, Vec::<String>::new());

    /// The refs the stub was launched with, and the ID on the marked row
    /// of the screen as it was left.
    fn drive(
        be: &mut Backend,
        app: &mut tui::pick::App,
        mut keys: Script,
    ) -> (Vec<String>, String) {
        let mut term = ratatui::Terminal::new(Recording::new(56, 16)).unwrap();
        let question = AgentQuestion {
            flag: Some("claude"),
            remembered: None,
            installed: &["claude"],
            interactive: true,
        };
        let decided = decide(
            be,
            None,
            question,
            |be| Ok(pick_loop(&mut term, &mut keys, be, app).unwrap()),
            |_| panic!("the flag settles the agent"),
        )
        .unwrap();
        // A launch or a way out acts on the press, before its release.
        assert!(keys.remaining() <= 1, "the chooser closed early");
        let mut launched = Vec::new();
        launch_decided(be, decided, |_, r, _| {
            let Target::Shown(c) = r else {
                panic!("not the chooser's: {r:?}");
            };
            launched.push(c.short_id.to_string());
            Ok((Value::Null, String::new()))
        })
        .unwrap();
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(56, 16)).unwrap();
        term.draw(|f| tui::pick::render(app, f)).unwrap();
        let buf = term.backend().buffer().clone();
        let shown = (0..16)
            .map(|y| (0..56).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .find_map(|l| l.trim_start().strip_prefix("> #").map(str::to_string))
            .and_then(|l| l.split_whitespace().next().map(str::to_string))
            .unwrap_or_default();
        (launched, shown)
    }
}

/// Review of D320: the launch went by short id, so a number that passed to
/// another task while the chooser was open, or between the choice and the
/// launch, started an agent on a task the reader never saw.
#[test]
fn a_number_that_passed_to_another_task_launches_nothing() {
    use crate::tui::pick_screen::tests::{
        hand_two_to_another_task, text_of, untouched, with_a_successor,
    };
    use crate::tui::testing::{Recording, Script};
    use ratatui::crossterm::event::KeyCode::Enter;
    let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
    let press = || Script::new().key(std::time::Duration::from_secs(2), Enter);
    let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();

    let mut be = with_a_successor();
    let mut app = chooser(&mut be, &ctx).unwrap();
    hand_two_to_another_task(&mut be);
    let end = pick_loop(&mut term, &mut press(), &mut be, &mut app);
    assert!(end.is_err(), "the chooser closed: {end:?}");
    let text = text_of(&app, 80, 24);
    assert!(
        text.contains("#2 no longer exists; nothing launched"),
        "{text}"
    );
    untouched(&mut be);

    let mut be = with_a_successor();
    let mut app = chooser(&mut be, &ctx).unwrap();
    let chosen = pick_loop(&mut term, &mut press(), &mut be, &mut app)
        .unwrap()
        .expect("a choice");
    hand_two_to_another_task(&mut be);
    let e = launch(&mut be, &ctx, &Target::Shown(chosen), "claude").unwrap_err();
    assert_eq!(e.message, "#2 no longer exists; nothing launched");
    untouched(&mut be);
}

/// Review of D320: `/ferry` and a held Enter launched an agent on the best
/// match. However long it is held, and from whichever Enter on, nothing is
/// launched until it is let go and pressed.
#[test]
fn a_held_enter_launches_nothing() {
    use crate::tui::pick_screen::tests::text_of;
    use crate::tui::testing::{Recording, Script};
    use ratatui::crossterm::event::KeyCode::Enter;
    let ms = std::time::Duration::from_millis;
    let mut be = Backend::Local(Engine::open_in_memory().unwrap());
    be.call("task.add", &json!({ "title": "ferry fares" }))
        .unwrap();
    let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
    for query in ["", "/ferry"] {
        // Whether a release follows every repeat, as some terminals make up.
        for made_up in [false, true] {
            for (w, said) in [
                (80, "Wait a moment, then press enter again to launch #1"),
                (40, "Wait a moment, then press enter again "),
            ] {
                let mut keys = query.chars().fold(Script::new(), Script::ch);
                for n in 0..40 {
                    keys = keys.key(ms(if n == 1 { 500 } else { 33 }), Enter);
                    if made_up {
                        keys = keys.up(ms(0), Enter);
                    }
                }
                let mut app = chooser(&mut be, &ctx).unwrap();
                let mut term = ratatui::Terminal::new(Recording::new(w, 12)).unwrap();
                let end = pick_loop(&mut term, &mut keys, &mut be, &mut app);
                assert!(end.is_err(), "{query} {made_up}: launched {end:?}");
                let text = text_of(&app, w, 12);
                assert!(text.contains(said), "{text}");
                let mut again = Script::new().key(ms(1300), Enter);
                let end = pick_loop(&mut term, &mut again, &mut be, &mut app).unwrap();
                assert_eq!(end.map(|c| c.short_id), Some(1), "{query} {made_up}");
            }
        }
    }
}

/// Round 2 of the review: with Enter still down, `j` and the next Enter
/// launched. On a terminal that reports releases only letting go counts,
/// and there the message says so. A release that never came (the window
/// lost the focus) costs a refusal, not the chooser.
#[test]
fn another_key_does_not_free_an_enter_that_is_still_down() {
    use crate::tui::pick_screen::tests::text_of;
    use crate::tui::testing::{Recording, Script};
    use ratatui::crossterm::event::KeyCode::{Char, Enter};
    let ms = std::time::Duration::from_millis;
    let mut be = Backend::Local(Engine::open_in_memory().unwrap());
    for t in ["ferry fares", "ferry deck"] {
        be.call("task.add", &json!({ "title": t })).unwrap();
    }
    let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
    let mut app = chooser(&mut be, &ctx).unwrap();
    let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
    let mut keys = "/ferry"
        .chars()
        .fold(Script::new(), |s, c| s.tap(ms(90), Char(c)))
        .key(ms(90), Enter)
        .tap(ms(90), Char('j'))
        .key(ms(90), Enter);
    let end = pick_loop(&mut term, &mut keys, &mut be, &mut app);
    assert!(end.is_err(), "launched {end:?}");
    let text = text_of(&app, 80, 24);
    let said = "Let go of enter, then press it again to launch #";
    assert!(text.contains(said), "{text}");
    // That release is lost too: the next press after a pause launches.
    let mut again = Script::new().key(ms(1300), Enter);
    let end = pick_loop(&mut term, &mut again, &mut be, &mut app).unwrap();
    assert!(end.is_some());
}

/// The chooser offers only what the launch can claim and start: no task
/// another holder has claimed, and no task whose clock is already running.
#[test]
fn the_chooser_offers_only_tasks_the_launch_can_claim() {
    let mut be = Backend::Local(Engine::open_in_memory().unwrap());
    for t in ["claimed", "running", "shell's claim", "free"] {
        be.call("task.add", &json!({ "title": t })).unwrap();
    }
    be.call("task.claim", &json!({ "ref": "1", "actor": "builder-2" }))
        .unwrap();
    be.call("task.start", &json!({ "ref": "2" })).unwrap();
    be.call("task.claim", &json!({ "ref": "3" })).unwrap();
    let listed = work_candidates(&mut be).unwrap();
    let ids: Vec<i64> = listed["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["short_id"].as_i64())
        .collect();
    assert_eq!(ids, [4]);
}
