//! What a key does: quit, reach a panel, open a row, ask the loop for something.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};

use super::{
    all_panels, all_text, app, caps, dash, draw_at, harbor, harbor_app, key, settle, task_rows,
};
use crate::tui::dashboard::chrome::rule_label;
use crate::tui::dashboard::model::{self, PanelId};
use crate::tui::dashboard::{Action, App, WINDOW_CHOICES};

#[test]
fn q_and_esc_and_ctrl_c_all_quit_but_help_closes_first() {
    let mut a = app();
    assert_eq!(a.on_key(key(KeyCode::Char('q'))), Some(Action::Quit));

    let mut a = app();
    a.on_key(key(KeyCode::Char('?')));
    assert!(a.help_open());
    assert_eq!(a.on_key(key(KeyCode::Esc)), None, "Esc closes help first");
    assert!(!a.help_open());
    assert_eq!(a.on_key(key(KeyCode::Esc)), Some(Action::Quit));

    // Ctrl-C is never "close the overlay".
    let mut a = app();
    a.on_key(key(KeyCode::Char('?')));
    let ctrl_c = KeyEvent {
        code: KeyCode::Char('c'),
        modifiers: KeyModifiers::CONTROL,
        kind: KeyEventKind::Press,
        state: KeyEventState::NONE,
    };
    assert_eq!(a.on_key(ctrl_c), Some(Action::Quit));
}

/// Windows crossterm sends a Release for every Press. Invisible on Linux CI,
/// which is exactly why it is pinned — `pick` and `settings` have each shipped
/// this bug once.
#[test]
fn a_key_release_is_not_a_second_key_press() {
    let mut a = app();
    a.observe(&all_panels(), false);
    let release = KeyEvent {
        code: KeyCode::Char('?'),
        modifiers: KeyModifiers::NONE,
        kind: KeyEventKind::Release,
        state: KeyEventState::NONE,
    };
    assert_eq!(a.on_key(release), None);
    assert!(!a.help_open(), "a Release must not toggle help");
    a.on_key(key(KeyCode::Char('?')));
    assert!(a.help_open(), "the following Press still counts");
}

/// D58: on a narrow screen a digit PLACES its panel in the one rectangle
/// rather than merely focusing something that is not drawn (D313).
#[test]
fn a_digit_places_its_panel_into_the_narrow_rectangle() {
    let mut a = app();
    let screen = a.screen(80, 24).unwrap();
    let placed: Vec<PanelId> = screen.panels.iter().map(|p| p.id).collect();
    a.observe(&placed, screen.has_slot());
    assert!(screen.has_slot(), "80x24 uses the slot");

    a.on_key(key(KeyCode::Char('2')));
    assert_eq!(a.focus(), PanelId::Projects);
    let buf = draw_at(&a, 80, 24, &caps());
    assert!(
        all_text(&buf).contains("PROJECTS"),
        "6 must put PROJECTS in the slot:\n{}",
        all_text(&buf)
    );

    a.on_key(key(KeyCode::Char('3')));
    assert_eq!(a.focus(), PanelId::Burndown);
    let buf = draw_at(&a, 80, 24, &caps());
    let text = all_text(&buf);
    assert!(text.contains("BURNDOWN"), "7 must swap the slot:\n{text}");
    assert!(
        !text.contains("PROJECTS"),
        "and the previous occupant must be gone:\n{text}"
    );
}

/// A panel that cannot be reached at this size says so rather than moving focus
/// somewhere invisible.
#[test]
fn a_digit_for_an_unreachable_panel_reports_instead_of_moving_focus() {
    let mut a = app();
    // A wide frame that had room for the list and PROJECTS and dropped the
    // metrics band, which is what a short wide terminal does.
    a.observe(&[PanelId::Tasks, PanelId::Projects], false);

    let before = a.focus();
    assert_eq!(a.on_key(key(KeyCode::Char('3'))), None);
    assert_eq!(a.focus(), before, "focus must not move to a hidden panel");

    // The reason is the SIZE, and the footer has to say so: BURNDOWN is
    // configured, it just has nowhere to go on this rung. Growing the terminal
    // is what fixes it.
    let text = all_text(&draw_at(&a, 56, 14, &caps()));
    assert!(
        text.contains("does not fit"),
        "an excluded-by-size panel must blame the size:\n{text}"
    );
}

/// The screen opens on the list wherever the reader listed it, and on the
/// first panel they named when the list is not one of them (D313).
#[test]
fn the_screen_opens_on_the_list_or_on_the_first_configured_panel() {
    let a = App::new(dash(), vec![PanelId::Projects, PanelId::Tasks], 7, true);
    assert_eq!(a.focus(), PanelId::Tasks);

    let a = App::new(dash(), vec![PanelId::Pulse, PanelId::Projects], 7, true);
    assert_eq!(a.focus(), PanelId::Pulse);
    let text = all_text(&draw_at(&a, 80, 24, &caps()));
    assert!(
        text.contains("PULSE") && !text.contains("BURNDOWN"),
        "the screen must draw the configured panel and not an excluded one:\n{text}"
    );
}

/// The same key, the other reason — and the other failure.
///
/// `reachable` waved through EVERY slot member as soon as a slot existed, so
/// `7` placed BURNDOWN into it even with `burndown` left out of
/// `dashboard.panels`: a key that overrode the configuration rather than
/// reporting against it. And the report it should have made was the wrong one,
/// because "does not fit at this size" sends the reader off resizing a window
/// that was never the problem. No terminal is ever big enough to bring back a
/// panel nobody configured; only the setting is.
#[test]
fn a_digit_for_an_unconfigured_panel_neither_places_it_nor_blames_the_size() {
    let order = vec![
        PanelId::Tasks,
        PanelId::Tasks,
        PanelId::Tasks,
        PanelId::Projects,
    ];
    let mut a = App::new(dash(), order, 7, true);
    let screen = a.screen(80, 24).unwrap();
    let placed: Vec<PanelId> = screen.panels.iter().map(|p| p.id).collect();
    a.observe(&placed, screen.has_slot());
    assert!(
        screen.has_slot(),
        "PROJECTS is configured, so there is a slot"
    );

    let before = a.focus();
    assert_eq!(a.on_key(key(KeyCode::Char('3'))), None);
    assert_eq!(
        a.focus(),
        before,
        "focus must not move to a panel nobody asked for"
    );

    let text = all_text(&draw_at(&a, 80, 24, &caps()));
    // The RULE, not the bare word: the footer message names BURNDOWN on
    // purpose, and a plain `contains` cannot tell the panel that must not be
    // there from the message that must.
    assert!(
        !text.contains(&rule_label(PanelId::Burndown, false, true)),
        "an unconfigured panel must not be drawn by a keypress:\n{text}"
    );
    assert!(
        text.contains(&rule_label(PanelId::Tasks, true, true)),
        "and the panel that was focused must still be the one drawn:\n{text}"
    );
    assert!(
        text.contains("dashboard.panels"),
        "the message must name the setting that would bring it back:\n{text}"
    );
    assert!(
        !text.contains("does not fit"),
        "and must not blame the terminal size, which cannot fix this:\n{text}"
    );
}

/// Tab only stops where something is drawn.
#[test]
fn tab_visits_only_reachable_panels_and_wraps() {
    let mut a = app();
    a.observe(&[PanelId::Tasks, PanelId::Tasks], false);
    a.on_key(key(KeyCode::Tab));
    assert_eq!(a.focus(), PanelId::Tasks);
    a.on_key(key(KeyCode::Tab));
    assert_eq!(a.focus(), PanelId::Tasks, "Tab wraps");
    a.on_key(key(KeyCode::BackTab));
    assert_eq!(a.focus(), PanelId::Tasks, "BackTab walks the other way");
}

/// `w` must re-read, because the window changes which events are fetched
/// (D59's `from`). A `w` that only relabelled the axis would lie.
#[test]
fn cycling_the_window_asks_for_a_refresh() {
    let mut a = app();
    assert_eq!(a.window_days(), 7);
    assert_eq!(a.on_key(key(KeyCode::Char('w'))), Some(Action::Refresh));
    assert_eq!(a.window_days(), 14);
    a.on_key(key(KeyCode::Char('w')));
    assert_eq!(a.window_days(), 30);
    a.on_key(key(KeyCode::Char('w')));
    assert_eq!(a.window_days(), 7, "the window cycles");
}

/// The scope `p` carries.
fn scope_of(action: Option<Action>) -> Vec<String> {
    match action {
        Some(Action::Pick(ask)) => ask.filter,
        other => panic!("p asked for {other:?}"),
    }
}

#[test]
fn the_intents_the_loop_has_to_act_on_are_returned_not_swallowed() {
    let mut a = app();
    // `Now` has no natural scope, so both intents carry an empty filter.
    assert_eq!(
        scope_of(a.on_key(key(KeyCode::Char('p')))),
        Vec::<String>::new()
    );
    assert_eq!(
        a.on_key(key(KeyCode::Char('l'))),
        Some(Action::List(vec![]))
    );
    assert_eq!(a.on_key(key(KeyCode::Char('r'))), Some(Action::Refresh));
    assert_eq!(a.on_key(key(KeyCode::Char('N'))), Some(Action::Notes));
    // R toggles locally and must NOT ask the loop to do anything.
    assert_eq!(a.on_key(key(KeyCode::Char('R'))), None);
    assert!(!a.auto_refresh());
}

/// `l` and `p` from the PROJECTS panel used to throw the cursor's project away
/// and answer for the whole store — the plumbing exists on both sides (`list`
/// takes the filter DSL, `pick` takes exactly this filter from the command
/// line), so the cursor's project must ride along.
#[test]
fn l_and_p_from_the_projects_panel_carry_the_row_under_the_cursor() {
    let mut a = app();
    a.observe(&all_panels(), false);
    a.on_key(key(KeyCode::Char('2'))); // PROJECTS is digit 2
    assert_eq!(a.focus, PanelId::Projects);

    assert_eq!(
        a.on_key(key(KeyCode::Char('l'))),
        Some(Action::List(vec!["project:\"work\"".to_string()])),
        "l from PROJECTS must scope to the row under the cursor"
    );
    assert_eq!(
        scope_of(a.on_key(key(KeyCode::Char('p')))),
        vec!["project:\"work\"".to_string()],
        "p from PROJECTS must scope to the row under the cursor"
    );
}

/// What `enter` on this row asks the loop for.
fn opens(t: &model::Task) -> Action {
    Action::Detail {
        short_id: t.short_id,
        id: t.id.clone(),
    }
}

/// `⏎` on the cursor's row must reach the event loop.
///
/// D58 said the blocked-panel cause "is fetched lazily for the focused row
/// only" and then never made the call; `task.get` appears nowhere under
/// `tui/dashboard`. #197 built the row. This is the key that acts on it.
#[test]
fn enter_asks_the_loop_for_the_row_under_the_cursor() {
    let mut a = app();
    a.observe(&all_panels(), false);
    a.on_key(key(KeyCode::Char('1')));
    a.on_key(key(KeyCode::Char('j')));
    let want = opens(task_rows(a.dash())[1]);
    assert_eq!(
        a.on_key(key(KeyCode::Enter)),
        Some(want),
        "enter must name the row the cursor is on, not the panel's first"
    );
}

/// `⏎` where there is nothing to open says so.
///
/// The digit refusals already answer an impossible request by naming it; a key
/// advertised in the footer that silently does nothing is the silent-drop shape
/// this repository keeps paying for.
///
/// BURNDOWN, not NOW or PROJECTS: PROJECTS answers its own `⏎` now (#204, see
/// `enter_on_projects_asks_the_loop_to_list_that_project`), and NOW answers
/// its own `⏎` too as of #228.13 (see `enter_on_now_opens_the_running_tasks_detail`)
/// whenever a task is actually running. BURNDOWN has no selectable row at all
/// (`model::row_count`), which is what this test means to cover.
#[test]
fn enter_on_a_panel_without_rows_names_the_refusal() {
    let mut a = app();
    a.observe(&all_panels(), false);
    a.on_key(key(KeyCode::Char('3')));
    assert_eq!(a.on_key(key(KeyCode::Enter)), None);
    assert!(
        a.status_line().contains("BURNDOWN"),
        "the refusal must name the panel, got {:?}",
        a.status_line()
    );
}

/// #228.13: the running task is reachable with Enter like any other row.
///
/// It used to be the one row that was not. NOW was its own panel, carried no
/// cursor, and so was the only row-bearing thing on the screen Enter could not
/// open — the row looked at most, and the one it did nothing on. D80 folded the
/// card into the list, which settles it by construction: the running task is a
/// row, marked `▶`, and Enter opens rows.
#[test]
fn enter_reaches_the_running_task_like_any_other_row() {
    let mut a = app();
    a.observe(&all_panels(), false);
    a.on_key(key(KeyCode::Char('1')));
    assert_eq!(a.focus(), PanelId::Tasks);

    let running = task_rows(a.dash())
        .iter()
        .position(|t| t.active_since.is_some())
        .expect("the fixture has a running task");
    for _ in 0..running {
        a.on_key(key(KeyCode::Char('j')));
    }
    let want = opens(task_rows(a.dash())[running]);
    assert_eq!(
        a.on_key(key(KeyCode::Enter)),
        Some(want),
        "Enter on the running row must open its detail"
    );
}

/// The `w` cycle and the `dashboard.window` vocabulary are one list written
/// twice. `WINDOW_CHOICES`' own comment has promised this assertion since the
/// screen landed; until now it was a promise with nothing behind it.
#[test]
fn the_window_vocabulary_matches_the_registry() {
    let s = crate::config::find("dashboard.window").expect("registered");
    let crate::config::Choices::OneOf(vocab) = s.choices else {
        panic!(
            "dashboard.window must carry a closed vocabulary, got {:?}",
            s.choices
        );
    };
    let cycled: Vec<&str> = WINDOW_CHOICES.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        cycled, vocab,
        "`w` cycles a different set than `config set dashboard.window` accepts"
    );
    assert!(
        vocab.contains(&s.default),
        "the default is not in its own vocabulary"
    );
}

/// `PANEL_NAMES` is hand-written because a `&[&str]` cannot be sliced out of an
/// enum at const time. This is what keeps it honest: every name maps to a panel,
/// every panel but `Slot` has a name, and the two lists are the same length.
#[test]
fn the_panel_vocabulary_round_trips() {
    for name in model::PANEL_NAMES {
        let id = PanelId::from_slug(name)
            .unwrap_or_else(|| panic!("PANEL_NAMES has {name:?}, which names no panel"));
        assert_eq!(id.slug(), Some(*name), "{name:?} does not round-trip");
    }
    for id in all_panels() {
        let slug = id
            .slug()
            .unwrap_or_else(|| panic!("{id:?} is configurable but has no name"));
        assert!(
            model::PANEL_NAMES.contains(&slug),
            "{id:?} is a panel the config vocabulary cannot name"
        );
    }
    assert_eq!(model::PANEL_NAMES.len(), all_panels().len());
    assert_eq!(PanelId::Slot.slug(), None, "the slot is not configurable");
    assert!(PanelId::from_slug("slot").is_none());
}

/// #204: `⏎` on PROJECTS used to answer `None` on every row (`row_at` is a
/// `Task` reader and a project is not one) even though the panel draws a row
/// cursor and `?` promises `enter` for every panel. D62's scope strip is the
/// eventual fix; until it lands, `⏎` here leaves the dashboard and prints the
/// working set filtered to the row under the cursor — the same
/// leave-and-print shape `Action::List` already uses for `l`.
#[test]
fn enter_on_projects_asks_the_loop_to_list_that_project() {
    let mut a = app();
    a.observe(&all_panels(), false);
    a.on_key(key(KeyCode::Char('2')));
    assert_eq!(
        a.on_key(key(KeyCode::Enter)),
        Some(Action::List(vec![r#"project:"work""#.to_string()])),
        "enter on a real PROJECTS row must ask the loop to filter to it, not silently do nothing"
    );
}

#[test]
fn projects_enter_lists_and_p_picks_in_that_project_and_coming_back_keeps_the_row() {
    let mut a = harbor_app();
    settle(&mut a, 56, 16);
    for _ in 0..3 {
        a.on_key(key(KeyCode::Char('j')));
    }
    let row = task_rows(a.dash())[a.cursor_of(PanelId::Tasks)].short_id;
    a.on_key(key(KeyCode::Char('2')));
    let scope = vec![format!("project:{}", tasqx_core::filter::quote("harbor"))];
    assert_eq!(
        a.on_key(key(KeyCode::Enter)),
        Some(Action::List(scope.clone()))
    );
    assert_eq!(scope_of(a.on_key(key(KeyCode::Char('p')))), scope);
    // Back from pick the loop reads the store again and hands the new data in.
    a.replace(harbor());
    a.on_key(key(KeyCode::Char('1')));
    assert_eq!(
        task_rows(a.dash())[a.cursor_of(PanelId::Tasks)].short_id,
        row,
        "the list keeps the task it was on"
    );
}

#[test]
fn every_panel_number_and_tab_reach_every_configured_panel_at_every_size() {
    for (w, h) in [(120u16, 36u16), (80, 24), (60, 20), (56, 16)] {
        let mut a = harbor_app();
        settle(&mut a, w, h);
        for (d, id) in (1u8..).zip(all_panels()) {
            a.on_key(key(KeyCode::Char((b'0' + d) as char)));
            settle(&mut a, w, h);
            assert_eq!(a.focus(), id, "{d} at {w}x{h}: {}", a.status_line());
        }
        a.on_key(key(KeyCode::Char('1')));
        let mut seen = vec![a.focus()];
        for _ in 1..all_panels().len() {
            a.on_key(key(KeyCode::Tab));
            settle(&mut a, w, h);
            seen.push(a.focus());
        }
        assert_eq!(seen, all_panels(), "tab at {w}x{h}");
        a.on_key(key(KeyCode::BackTab));
        assert_eq!(a.focus(), PanelId::Tokens, "shift-tab at {w}x{h}");
    }
    // A resize between the keys: focus survives and stays reachable.
    let mut a = harbor_app();
    settle(&mut a, 120, 36);
    a.on_key(key(KeyCode::Char('4')));
    settle(&mut a, 56, 16);
    let text = all_text(&draw_at(&a, 56, 16, &caps()));
    assert!(text.contains("PULSE"), "PULSE survives the resize:\n{text}");
    a.on_key(key(KeyCode::Tab));
    assert_eq!(a.focus(), PanelId::Effort);
}

#[test]
fn configured_panels_keep_their_numbers_and_only_theirs() {
    let order = vec![PanelId::Tasks, PanelId::Pulse];
    for (w, h) in [(120u16, 36u16), (56, 16)] {
        let mut a = App::new(harbor(), order.clone(), 7, true);
        settle(&mut a, w, h);
        a.on_key(key(KeyCode::Char('4')));
        assert_eq!(a.focus(), PanelId::Pulse, "4 at {w}x{h}");
        a.on_key(key(KeyCode::Char('2')));
        assert_eq!(a.focus(), PanelId::Pulse, "2 is not configured at {w}x{h}");
        a.on_key(key(KeyCode::Tab));
        assert_eq!(a.focus(), PanelId::Tasks, "tab wraps at {w}x{h}");
    }
}
