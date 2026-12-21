//! The help, and that an open overlay takes every key.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};

use super::{all_panels, all_text, app, blocked_card, caps, draw_at, key};
use crate::tui::dashboard::keys::DETAIL_KEYS;
use crate::tui::dashboard::model::{self, PanelId};
use crate::tui::dashboard::{Action, App, KEYS};

/// Every binding the screen answers to appears in the help, and every help line
/// names a binding that works. The docs-drift idiom, inside the TUI.
#[test]
fn every_binding_is_documented_in_the_help_overlay() {
    let documented: String = KEYS.iter().map(|k| k.keys).collect::<Vec<_>>().join(" ");
    for probe in [
        "1-7", "tab", "j / k", "g / G", "r", "R", "w", "p", "N", "l", "?", "q", "ctrl-c",
    ] {
        assert!(
            documented.contains(probe),
            "{probe:?} is answered by on_key but missing from KEYS"
        );
    }
    // And the overlay really draws them.
    let mut a = app();
    a.on_key(key(KeyCode::Char('?')));
    let text = all_text(&draw_at(&a, 96, 28, &caps()));
    for k in KEYS {
        assert!(
            text.contains(k.keys),
            "help overlay is missing {:?}:\n{text}",
            k.keys
        );
    }
}

/// Every line the help screen shows at `w`x`h`, scrolled from top to bottom
/// with `j`, which is how a reader sees a help taller than the window.
fn help_pages(a: &mut App, w: u16, h: u16) -> Vec<String> {
    a.on_key(key(KeyCode::Char('?')));
    let mut pages = Vec::new();
    for _ in 0..200 {
        let text = all_text(&draw_at(a, w, h, &caps()));
        if pages.last() == Some(&text) {
            break;
        }
        pages.push(text);
        a.on_key(key(KeyCode::Char('j')));
        if !a.help_open() {
            break;
        }
    }
    pages
}

/// D302: `?` gives the whole frame to the help, and every binding is on it
/// whole: its keys and its sentence, read from the one table the strip draws.
/// It used to be a box over the dashboard, which cut its own tail at 56x14.
#[test]
fn the_help_takes_the_frame_and_shows_every_binding_whole() {
    let mut a = app();
    let pages = help_pages(&mut a, 120, 36);
    let first = &pages[0];
    assert!(
        !first.contains("TASKS") || first.contains("tasqx keys"),
        "nothing of the dashboard shows behind the help:\n{first}"
    );
    assert!(
        first.lines().next().unwrap().contains("tasqx keys"),
        "{first}"
    );
    let text = pages.join("\n");
    for k in KEYS.iter().chain(DETAIL_KEYS) {
        assert!(
            text.contains(k.keys),
            "help is missing the key {:?}",
            k.keys
        );
        assert!(
            text.contains(k.help),
            "help does not show {:?}'s description {:?} whole:\n{text}",
            k.keys,
            k.help
        );
    }
    // The two meanings of `s`, and what Enter does where.
    let pick_s = crate::tui::pick::LIST_KEYS
        .iter()
        .find(|k| k.keys == "s")
        .unwrap();
    assert!(text.contains(pick_s.help), "{text}");
    assert!(text.contains("IN PICK"), "{text}");
    let s_rows = text
        .lines()
        .filter(|l| l.trim_start().starts_with("s "))
        .count();
    assert_eq!(s_rows, 2, "one s sorts, the other starts:\n{text}");
    // At the supported 120x36 the whole of it fits on one page.
    assert_eq!(pages.len(), 1, "{text}");
    for topic in ["panels", "moving", "refresh", "enter"] {
        assert!(
            text.lines().any(|l| l.trim_start().starts_with(topic)),
            "the help never explains {topic}:\n{text}"
        );
    }
}

/// At the dashboard's floor (56x14, `model::MIN_WIDTH`/`MIN_HEIGHT`) the
/// help is taller than the window. Its strip still says how to close it, and
/// scrolling reaches every line, the close keys included.
#[test]
fn the_help_never_hides_its_own_close_instructions() {
    use model::{MIN_HEIGHT, MIN_WIDTH};

    for h in [MIN_HEIGHT, MIN_HEIGHT + 2, MIN_HEIGHT + 4, 30] {
        let mut a = app();
        let pages = help_pages(&mut a, MIN_WIDTH, h);
        for page in &pages {
            let strip = page.lines().last().unwrap();
            assert!(
                strip.contains("q close") || strip.contains("any key closes help"),
                "at {MIN_WIDTH}x{h} the strip must say how to close:\n{page}"
            );
        }
        let ctrl_c = KEYS.iter().find(|k| k.keys == "ctrl-c").unwrap().help;
        let words = pages
            .join(" ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            words.contains(ctrl_c),
            "at {MIN_WIDTH}x{h} the close instructions must be reachable: {words}"
        );
    }
}

/// The help's strip makes a promise; this is what keeps it true.
#[test]
fn the_help_only_claims_what_the_state_machine_does() {
    let mut a = app();
    let pages = help_pages(&mut a, 100, 70);
    assert_eq!(pages.len(), 1, "a help that fits does not scroll");
    assert!(
        pages[0].contains("any key closes help"),
        "the help must say how to dismiss it:\n{}",
        pages[0]
    );
    assert!(!a.help_open(), "and any key did close it");
}

/// Closing the help puts the reader back where they were: same focus, same
/// cursor, the card still open, and nothing acted on behind it.
#[test]
fn closing_the_help_restores_the_screen_behind_it() {
    let mut a = app();
    let screen = a.screen(120, 40).unwrap();
    let placed: Vec<PanelId> = screen.panels.iter().map(|p| p.id).collect();
    a.observe(&placed, screen.has_slot());
    a.on_key(key(KeyCode::Char('2')));
    a.on_key(key(KeyCode::Char('1')));
    a.on_key(key(KeyCode::Char('j')));
    let before = (
        a.focus(),
        a.cursor_of(PanelId::Tasks),
        a.status_line().to_string(),
    );
    for close in [
        KeyCode::Char('s'),
        KeyCode::Enter,
        KeyCode::Char('p'),
        KeyCode::Esc,
    ] {
        a.on_key(key(KeyCode::Char('?')));
        assert!(a.help_open());
        assert_eq!(
            a.on_key(key(close)),
            None,
            "{close:?} acted behind the help"
        );
        assert!(!a.help_open(), "{close:?} closes the help");
        let after = (
            a.focus(),
            a.cursor_of(PanelId::Tasks),
            a.status_line().to_string(),
        );
        assert_eq!(
            after, before,
            "{close:?} changed the screen behind the help"
        );
    }
    a.show_detail(blocked_card());
    a.on_key(key(KeyCode::Char('?')));
    assert!(
        a.help_open() && a.detail_open(),
        "? opens the help over the card"
    );
    a.on_key(key(KeyCode::Char('q')));
    assert!(
        !a.help_open() && a.detail_open(),
        "q closes the help, not the card"
    );
}

/// Both overlays are modal: any key closes them, and no key reaches the screen
/// behind them.
///
/// Both halves were false for `?`. Only `?`, `q` and `esc` closed it — while
/// its own last line said "any key closes this" — and every other key fell
/// through and acted: `2` moved a focus nobody could see, `j` scrolled a hidden
/// panel, `p` opened the picker over the top of the help text, and `l` left the
/// dashboard from behind a modal the reader was still looking at.
///
/// The detail card makes the same promise on its own last line, so it is held
/// to it by the same sweep rather than by a second one. Two modals under one
/// assertion is the point: a third would join the loop, not copy it.
#[test]
fn an_open_overlay_is_modal_and_no_key_reaches_behind_it() {
    // Every key the screen answers to, plus a few it does not.
    const KEYS_SWEPT: [KeyCode; 21] = [
        KeyCode::Char('1'),
        KeyCode::Char('4'),
        KeyCode::Tab,
        KeyCode::BackTab,
        KeyCode::Char('j'),
        KeyCode::Char('k'),
        KeyCode::Char('g'),
        KeyCode::Char('G'),
        KeyCode::Char('r'),
        KeyCode::Char('R'),
        KeyCode::Char('w'),
        KeyCode::Enter,
        KeyCode::Char('p'),
        KeyCode::Char('N'),
        KeyCode::Char('l'),
        KeyCode::Char('?'),
        KeyCode::Char('q'),
        KeyCode::Esc,
        KeyCode::Char('z'),
        KeyCode::Down,
        KeyCode::Char('1'),
    ];

    for modal in ["help", "detail"] {
        for k in KEYS_SWEPT {
            let mut a = app();
            a.observe(&all_panels(), false);
            if modal == "help" {
                a.on_key(key(KeyCode::Char('?')));
            } else {
                a.show_detail(blocked_card());
            }
            let open = |a: &App| {
                if modal == "help" {
                    a.help_open()
                } else {
                    a.detail_open()
                }
            };
            assert!(open(&a), "the fixture must have the {modal} overlay open");

            let (focus, scroll, window, auto) = (
                a.focus(),
                a.cursor_of(PanelId::Tasks),
                a.window_days(),
                a.auto_refresh(),
            );

            let action = a.on_key(key(k));
            // D302: `?` on the card opens the help over it, and the card
            // stays open underneath (`closing_the_help_restores_...`).
            if modal == "detail" && k == KeyCode::Char('?') {
                assert!(a.help_open() && a.detail_open() && action.is_none());
                continue;
            }

            // #228.11: the detail overlay stopped promising "any key closes
            // this" — `j`/`k`/`Down` now scroll it instead, so only esc and
            // `q` actually leave (ctrl-c always does, tested separately).
            // The help overlay's promise is unchanged.
            let must_close = modal == "help" || matches!(k, KeyCode::Esc | KeyCode::Char('q'));
            assert_eq!(
                !open(&a),
                must_close,
                "{modal}: {k:?} disagreed with its own close-key contract"
            );
            assert_eq!(
                action, None,
                "{modal}: {k:?} must not reach the screen behind the overlay"
            );
            assert_eq!(
                a.focus(),
                focus,
                "{modal}: {k:?} moved focus from behind the overlay"
            );
            assert_eq!(
                a.cursor_of(PanelId::Tasks),
                scroll,
                "{modal}: {k:?} scrolled from behind it"
            );
            assert_eq!(
                a.window_days(),
                window,
                "{modal}: {k:?} changed the window from behind it"
            );
            assert_eq!(
                a.auto_refresh(),
                auto,
                "{modal}: {k:?} toggled auto-refresh from behind it"
            );
            // Whichever overlay is now open — this one still, if it did not
            // close, or neither, if it did — the OTHER one must never be the
            // one open: `?` closing the card by opening the help would
            // satisfy every assertion above.
            let other_open = if modal == "help" {
                a.detail_open()
            } else {
                a.help_open()
            };
            assert!(
                !other_open,
                "{modal}: {k:?} swapped one overlay for another"
            );
        }
    }
}

/// Ctrl-C is the one exception, and it closes the PROGRAM rather than the
/// overlay — an interrupt that only dismissed a help box would read as ignored.
#[test]
fn ctrl_c_still_quits_from_behind_the_help_overlay() {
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

/// The help overlay and the key handler say the same thing, in both directions.
///
/// The overlay is the ONLY place these keys are written down — there is no man
/// page for a TUI — so a promise it makes that `on_key` does not keep is a
/// reader pressing a dead key and concluding the screen is broken. The reverse
/// is quieter and worse: a key that works and is not listed is a feature nobody
/// finds. Every other table in this repo that a reader depends on is gated
/// against its implementation (`VERBS`, `METHODS`, `GLOBAL_FLAGS`, `CLEARABLE`);
/// this one was not.
///
/// "Does something" is measured, not declared: press the key on a prepared app
/// and see whether ANY observable — the returned action, focus, slot, scroll,
/// help, detail, window, auto-refresh or the status line — moved. That makes the second
/// direction possible at all, by sweeping every key `tui::testing` knows (the
/// printable ones, the arrows, the page keys, the ctrl-letters) and asking
/// which ones the screen answers to.
#[test]
fn the_help_overlay_and_the_key_handler_agree() {
    /// Everything a reader could notice about a keypress.
    fn snapshot(a: &App) -> String {
        let scrolls: Vec<usize> = all_panels().iter().map(|id| a.cursor_of(*id)).collect();
        format!(
            "{:?}|{scrolls:?}|{}|{}|{}|{}|{}",
            a.focus(),
            a.help_open(),
            a.detail_open(),
            a.window_days(),
            a.auto_refresh(),
            a.status_line()
        )
    }

    // TWO starting states, because a key is allowed to be a no-op in the state
    // it already describes: `1` cannot move a focus that is already on panel 1,
    // and `g` cannot scroll a panel already at the top. The question is whether
    // the screen answers to the key AT ALL, so it is asked from a state where
    // the key has somewhere to go.
    //
    // THREE of them, and each exists because a different key has nowhere to go
    // without it. Focus opens on panel one, so `1` only moves from a state
    // focused elsewhere. `k` only moves a cursor that is not already at the
    // top, and the only panel in this fixture with rows to spare is the list —
    // which is panel one. No single state satisfies both.
    let prepared = |state: u8| {
        let mut a = app();
        let screen = a.screen(120, 40).unwrap();
        let placed: Vec<PanelId> = screen.panels.iter().map(|p| p.id).collect();
        a.observe(&placed, screen.has_slot());
        match state {
            1 => {
                a.on_key(key(KeyCode::Char('2')));
            }
            2 => {
                a.on_key(key(KeyCode::Char('j')));
                a.on_key(key(KeyCode::Char('j')));
            }
            _ => {}
        }
        a
    };

    // Both directions, and every key the shared sweep presses: the arrows,
    // home/end, the page keys and the ctrl-letters as well as the printable
    // ones (D302).
    crate::tui::testing::assert_table_agrees(
        "dashboard",
        KEYS,
        crate::tui::testing::Input::Keys,
        &|ev| {
            (0u8..=2).any(|state| {
                let mut a = prepared(state);
                let before = snapshot(&a);
                let action = a.on_key(ev);
                action.is_some() || snapshot(&a) != before
            })
        },
    );
}

/// #229 item 10: the `?` overlay promises "ctrl-c close, always", but the
/// picker `p` opens (`crate::tui::pick`) treats ctrl-c exactly like Esc —
/// cancel the picker, not quit the program — and that is `pick`'s own,
/// deliberately tested contract (its "ctrl-n/ctrl-p move ... ctrl-c leaves"
/// test), not a bug in `pick` to be changed here. So the promise is false in
/// the one state a user is most likely to reach for it from: nested inside
/// the picker. This test pins BOTH halves — the picker's real ctrl-c
/// behaviour and the overlay's own wording about it — so neither can drift
/// out of sync with the other again.
#[test]
fn the_ctrl_c_help_text_does_not_overclaim_against_the_pickers_own_cancel_contract() {
    use crate::tui::pick;

    let ctx = crate::theme::Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
    let mut picker = pick::App::new(
        vec![pick::Row::new(
            serde_json::json!({ "short_id": 1, "title": "a task" }),
        )],
        &ctx,
        "@working",
        jiff::Timestamp::UNIX_EPOCH,
    );
    let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert_eq!(
        picker.on_key(ctrl_c),
        Some(pick::Action::Cancel),
        "the picker's ctrl-c must still cancel (not quit the whole program) — \
         if this ever changes, the dashboard's ctrl-c help text can go back \
         to promising \"always\""
    );

    let entry = KEYS
        .iter()
        .find(|k| k.keys == "ctrl-c")
        .expect("KEYS must document ctrl-c");
    assert!(
        !entry.help.contains("always"),
        "ctrl-c does not always close the dashboard — pressed inside the \
         picker it only cancels the picker (asserted above), so the help \
         text must not claim \"always\": {:?}",
        entry.help
    );
}

/// D124: `p` opens `pick`, and what the dashboard says about it must be what
/// `pick` does — Enter reads, and the key that starts is the one `pick`'s own
/// table names. It said "pick a task and start it" when Enter started, and a
/// help line nobody re-read would keep saying so.
#[test]
fn the_p_help_names_the_keys_pick_itself_reads_and_starts_with() {
    use crate::tui::pick;
    let p = KEYS
        .iter()
        .find(|k| k.keys == "p")
        .expect("p is documented");
    let start = pick::LIST_KEYS
        .iter()
        .find(|k| k.help.contains("start"))
        .expect("pick has a start key");
    let enter = pick::LIST_KEYS
        .iter()
        .find(|k| k.keys == "enter")
        .expect("pick has enter");
    assert!(
        p.help.contains(&format!("{} start", start.keys)),
        "the dashboard's p help does not name pick's start key `{}`: {:?}",
        start.keys,
        p.help
    );
    assert!(
        p.help.contains("enter reads") && enter.help.contains("read"),
        "the dashboard and pick disagree about enter: {:?} / {:?}",
        p.help,
        enter.help
    );
}
