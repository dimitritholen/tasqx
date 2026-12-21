//! `tasqx work`: the same list, where enter launches.

use ratatui::crossterm::event::KeyCode;

use super::{all_text, app, draw, line_at, press, search};
use crate::tui::pick::{Action, App};

/// D245: `tasqx work`'s chooser opens on `next`'s answer, and Enter picks
/// the task under the cursor instead of opening its card.
#[test]
fn the_chooser_starts_on_the_preselected_task_and_enter_picks_it() {
    let mut a = app().choosing(Some(47));
    assert_eq!(a.selected().map(|r| r.short_id), Some(47));
    assert_eq!(
        a.on_key(press(KeyCode::Enter)),
        Some(Action::Start { short_id: 47 })
    );
    // A preselect that is not listed leaves the cursor on the first row.
    let b = app().choosing(Some(999));
    assert_eq!(b.selected().map(|r| r.short_id), Some(42));
    // The chooser's bar names enter as the launch.
    let mut c = app().choosing(None);
    c.observe(100, 20);
    assert!(all_text(&draw(&c, 100, 20)).contains("launch"));
    c.on_key(press(KeyCode::Char('q')));
}

/// Two screens, one layout, two meanings of Enter: the chooser names the
/// launch above its rows and on its strip, the picker reads (task #72).
#[test]
fn the_chooser_says_launch_before_the_key_and_the_picker_says_read() {
    for w in [56, 80, 120] {
        let screen = |a: &App| {
            let buf = draw(a, w, 16);
            (line_at(&buf, 0), line_at(&buf, 2), line_at(&buf, 15))
        };
        let mut pick = app();
        let mut work = app().choosing(Some(47));
        for kept in [false, true] {
            if kept {
                for a in [&mut pick, &mut work] {
                    search(a, "api");
                    a.on_key(press(KeyCode::Enter));
                }
            }
            let (name, label, strip) = screen(&pick);
            assert!(name.starts_with(" pick"), "{name}");
            assert!(label.starts_with(" TASKS"), "{label}");
            assert!(strip.contains("enter read"), "{w}: {strip}");
            assert!(!strip.contains("launch"), "{strip}");
            let (name, label, strip) = screen(&work);
            assert!(name.starts_with(" work"), "{name}");
            assert!(label.starts_with(" CHOOSE A TASK TO LAUNCH"), "{label}");
            assert!(strip.contains("enter launch"), "{w}: {strip}");
            if kept {
                for s in [screen(&pick).2, strip] {
                    assert!(s.contains("esc clear"), "{w}: {s}");
                }
            }
        }
        // Typing, Enter does neither yet, and the strip says so.
        work.on_key(press(KeyCode::Char('/')));
        let (_, label, strip) = screen(&work);
        assert!(label.starts_with(" CHOOSE A TASK TO LAUNCH"), "{label}");
        assert!(strip.contains("enter done"), "{strip}");
        assert!(!strip.contains("launch"), "{strip}");
    }
}

/// In the chooser Enter ends the search first; only the next one launches,
/// and it launches the task on the marked row.
#[test]
fn enter_in_the_choosers_search_launches_nothing_yet() {
    let mut a = app().choosing(Some(47));
    search(&mut a, "api");
    a.on_key(press(KeyCode::Up));
    let id = a.selected().unwrap().short_id;
    assert_eq!(a.on_key(press(KeyCode::Enter)), None);
    let text = all_text(&draw(&a, 56, 16));
    assert!(text.contains(&format!("▸ #{id}")), "{text}");
    assert_eq!(
        a.on_key(press(KeyCode::Enter)),
        Some(Action::Start { short_id: id })
    );
}
