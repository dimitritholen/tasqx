//! The checklist, at every size.

use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::Terminal;

use super::app::{Row, KEYS};
use super::body::state;
use super::context::{context, Part};
use super::*;
use crate::setup::{Item, Status, ITEMS};
use crate::theme::Caps;

mod ascii;

fn app() -> App {
    App::new(
        vec![
            (&ITEMS[0], Status::NotInstalled, String::new()),
            (&ITEMS[1], Status::Differs, String::new()),
            (&ITEMS[2], Status::Current, String::new()),
        ],
        "~".into(),
    )
}

fn press(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn names(a: &App) -> Vec<&'static str> {
    a.ticked().map(|i| i.name).collect()
}

#[test]
fn only_what_is_not_installed_starts_ticked() {
    assert_eq!(names(&app()), ["mcp"]);
}

#[test]
fn space_toggles_the_row_under_the_cursor_and_the_cursor_clamps() {
    let mut a = app();
    assert_eq!(a.on_key(press(KeyCode::Char(' '))), None);
    assert!(names(&a).is_empty());
    a.on_key(press(KeyCode::Up));
    assert_eq!(a.cursor, 0);
    for _ in 0..5 {
        a.on_key(press(KeyCode::Char('j')));
    }
    assert_eq!(a.cursor, 2);
    a.on_key(press(KeyCode::Char(' ')));
    assert_eq!(names(&a), ["retro"]);
    let mut release = press(KeyCode::Char(' '));
    release.kind = KeyEventKind::Release;
    a.on_key(release);
    assert_eq!(names(&a), ["retro"], "a release is not a second press");
}

#[test]
fn enter_installs_and_q_esc_ctrl_c_quit() {
    let mut a = app();
    assert_eq!(a.on_key(press(KeyCode::Enter)), Some(Action::Install));
    assert_eq!(a.on_key(press(KeyCode::Char('q'))), Some(Action::Quit));
    assert_eq!(a.on_key(press(KeyCode::Esc)), Some(Action::Quit));
    let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert_eq!(a.on_key(ctrl_c), Some(Action::Quit));
}

/// The seven items of a machine with all three clients.
fn all(statuses: [Status; 7]) -> App {
    let row = |(i, st): (&'static Item, Status)| {
        let target = match i.skill {
            None => format!("~/{}.json", i.tool.id),
            Some(_) => format!("~/{}/skills/{}/SKILL.md", i.tool.dir, i.base),
        };
        (i, st, target)
    };
    App::new(ITEMS.iter().zip(statuses).map(row).collect(), "~".into())
}

fn mixed() -> App {
    use Status::*;
    all([
        NotInstalled,
        Differs,
        Current,
        Differs,
        NotInstalled,
        Installed,
        NotInstalled,
    ])
}

/// The screen with no colour, no emphasis and no Unicode: what is left
/// when meaning may rest on words and markers alone.
fn plain(a: &App, w: u16, h: u16) -> Vec<String> {
    let th = crate::theme::load("mono", None);
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|f| render(a, &th, &Caps::PLAIN, f)).unwrap();
    let buf = term.backend().buffer().clone();
    (0..h)
        .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect()
}

/// The text with its wrapping undone.
fn prose(lines: &[String]) -> String {
    let words: Vec<&str> = lines.iter().flat_map(|l| l.split_whitespace()).collect();
    words.join(" ")
}

/// Task #79: the item under the cursor says what Enter does with it, which
/// access it grants and where it goes, and says it anew when Space changes
/// the answer.
#[test]
fn the_focused_item_says_its_effect_its_access_and_its_target() {
    let mut a = mixed();
    let says = |a: &App, wants: &[&str]| {
        let text = prose(&plain(a, 80, 24));
        for want in wants {
            assert!(text.contains(want), "no {want:?} in:\n{text}");
        }
    };
    says(
        &a,
        &[
            "Enter registers the MCP server with Claude Code.",
            "Write access to every project: Claude Code can add, change and delete tasks, \
                 notes and memory.",
            "Goes to ~/claude.json, through `claude mcp add`.",
        ],
    );
    a.on_key(press(KeyCode::Char(' ')));
    says(
        &a,
        &[
            "Not checked: Enter leaves it out.",
            "If checked, write access to every project",
        ],
    );
    a.on_key(press(KeyCode::Down));
    says(
        &a,
        &["your SKILL.md stays", "Grants no access", "tasqx-workflow"],
    );
    a.on_key(press(KeyCode::Char(' ')));
    says(&a, &["Enter overwrites your SKILL.md", "No backup."]);
    a.on_key(press(KeyCode::Down));
    says(&a, &["Already in place: Enter changes nothing."]);
    a.on_key(press(KeyCode::Down));
    says(
        &a,
        &["your own tasqx registration stays", "`codex mcp add`"],
    );
    a.on_key(press(KeyCode::Char(' ')));
    says(&a, &["Enter replaces your tasqx registration"]);
    a.on_key(press(KeyCode::Down));
    a.on_key(press(KeyCode::Down));
    says(&a, &[". Write access to every project: Gemini can"]);
}

/// Space changes the checks and the count, and nothing else.
#[test]
fn space_changes_only_the_check_and_the_count() {
    let mut a = mixed();
    let count = |a: &App| plain(a, 80, 24)[22].trim().to_string();
    assert_eq!(count(&a), "3 of 7 checked - 3 to install");
    a.on_key(press(KeyCode::Down));
    assert_eq!(a.on_key(press(KeyCode::Char(' '))), None);
    assert_eq!(count(&a), "4 of 7 checked - 1 to replace - 3 to install");
    a.on_key(press(KeyCode::Down));
    a.on_key(press(KeyCode::Char(' ')));
    assert_eq!(
        count(&a),
        "5 of 7 checked - 1 to replace - 3 to install - 1 already in place"
    );
    assert_eq!(a.cursor, 2);
    // The replacement is what a narrow window keeps.
    assert!(plain(&a, 40, 12)[10].contains("5 of 7 checked - 1 to replace"));
}

/// A config nobody could read is never an offer to install: it says so in
/// words, starts unchecked, cannot be checked, and says what to do.
#[test]
fn an_unreadable_config_cannot_be_checked_and_says_what_to_do() {
    use Status::*;
    let mut a = all([
        Unreadable("why".into()),
        NotInstalled,
        Current,
        Installed,
        Current,
        Unreadable("why".into()),
        Current,
    ]);
    assert_eq!(names(&a), ["tasqx-workflow"]);
    for (w, h, rows) in [(56, 16, 1), (80, 24, 2)] {
        let text = prose(&plain(&a, w, h));
        assert_eq!(text.matches("! unreadable").count(), rows, "{text}");
        assert!(
            text.contains("Claude Code's config cannot be read, so setup leaves it alone."),
            "{text}"
        );
    }
    assert!(prose(&plain(&a, 80, 24)).contains("Fix ~/claude.json, then run setup again."));
    assert_eq!(a.on_key(press(KeyCode::Char(' '))), None);
    assert_eq!(names(&a), ["tasqx-workflow"]);
    assert!(plain(&a, 40, 12)[9].contains("Config unreadable: fix it first."));
}

/// What Enter would do is asked about again when it is no longer what the
/// rows say; a change to a row that is not checked asks nothing.
#[test]
fn a_checked_row_that_changed_is_shown_and_asked_about_again() {
    use Status::*;
    let start = [
        NotInstalled,
        NotInstalled,
        Current,
        Installed,
        Current,
        Installed,
        Current,
    ];
    let now = |changed: usize, to: &Status| {
        let mut states = start.clone();
        states[changed] = to.clone();
        move |i: &Item| {
            let at = ITEMS.iter().position(|x| x.name == i.name).unwrap();
            states[at].clone()
        }
    };
    let mut a = all(start.clone());
    assert!(a.still_true(now(0, &NotInstalled)));
    assert!(a.still_true(now(3, &Differs)), "nobody checked that one");
    for to in [Differs, Unreadable("why".into()), Installed] {
        let mut a = all(start.clone());
        a.cursor = 6;
        assert!(!a.still_true(now(0, &to)));
        assert_eq!((a.cursor, names(&a)), (0, vec!["tasqx-workflow"]), "{to:?}");
        assert!(plain(&a, 40, 12)[9].contains("Changed on disk, nothing written."));
        assert!(plain(&a, 56, 16)[13].contains("Check, then Enter."));
    }
}

/// What the screen says about the last key never takes the count's place: at
/// every size it still says how many are checked and which rows are out of
/// sight, or Enter would install one nobody saw. The focused row keeps all
/// it says as well.
#[test]
fn a_message_leaves_the_count_and_the_range_visible() {
    use Status::*;
    for to in [Differs, Unreadable("why".into()), Installed] {
        let mut a = all([const { NotInstalled }; 7]);
        let mcp = |i: &Item| (i.name == "mcp").then(|| to.clone());
        assert!(!a.still_true(|i| mcp(i).unwrap_or(NotInstalled)));
        for w in [40, 56, 80, 120] {
            for h in [12, 13, 14, 16, 18, 20, 22, 24, 30, 36] {
                let lines = plain(&a, w, h);
                let all = format!("{to:?} {w}x{h}\n{}", lines.join("\n"));
                let h = h as usize;
                assert!(lines[h - 3].contains("Changed on disk"), "{all}");
                assert!(lines[h - 2].contains("6 of 7 checked"), "{all}");
                let boxes = |l: &&String| l.contains("[x]") || l.contains("[ ]");
                let shown = lines.iter().filter(boxes).count();
                let range = [format!("1-{shown}/7"), format!("rows 1-{shown} of 7")];
                let says = range.iter().any(|r| lines[h - 2].contains(r));
                assert_eq!(says, shown < 7, "{all}");
                let text = prose(&lines);
                for (part, line) in context(&a.rows[0], false, w as usize, false) {
                    assert!(
                        part == Part::Target || text.contains(line.trim()),
                        "no {line:?}: {all}"
                    );
                }
            }
        }
    }
}

/// Enter with nothing checked left the screen as if it had installed.
#[test]
fn enter_with_nothing_checked_stays_and_says_so() {
    let mut a = all([const { Status::Current }; 7]);
    assert_eq!(a.on_key(press(KeyCode::Enter)), None);
    assert!(prose(&plain(&a, 56, 16)).contains("Nothing is checked. Space checks an item."));
    a.on_key(press(KeyCode::Down));
    assert!(prose(&plain(&a, 56, 16)).contains("0 of 7 checked"));
}

/// At every size from the floor up, for every row and both answers: one
/// cursor, the focused row with its box and its whole state, what Enter
/// does and what it grants, the count and the way out.
#[test]
fn every_size_keeps_the_focused_row_its_state_and_its_consequence() {
    for w in [40, 48, 56, 60, 72, 80, 100, 120] {
        for h in [12, 13, 14, 16, 18, 20, 22, 24, 30, 36] {
            for cursor in 0..7 {
                for ticked in [true, false] {
                    let mut a = mixed();
                    a.cursor = cursor;
                    a.rows[cursor].ticked = ticked;
                    let lines = plain(&a, w, h);
                    let all = format!("{w}x{h} row {cursor}\n{}", lines.join("\n"));
                    let at: Vec<&String> = lines.iter().filter(|l| l.starts_with("> ")).collect();
                    assert_eq!(at.len(), 1, "{all}");
                    let r = &a.rows[cursor];
                    assert!(at[0].contains(r.item.base), "{all}");
                    assert!(at[0].contains(if ticked { "[x]" } else { "[ ]" }), "{all}");
                    assert!(at[0].trim_end().ends_with(&state(&r.status)), "{all}");
                    let text = prose(&lines);
                    for (part, line) in context(r, ticked, w as usize, false) {
                        assert!(
                            part == Part::Target || text.contains(line.trim()),
                            "no {line:?}: {all}"
                        );
                    }
                    let count = &lines[h as usize - 2];
                    assert!(count.contains("of 7 checked"), "{all}");
                    // Every choice is on screen, or the count says which.
                    let boxes = |l: &&String| l.contains("[x]") || l.contains("[ ]");
                    let hidden = lines.iter().filter(boxes).count() < 7;
                    let range = count.contains("/7") || count.contains("rows ");
                    assert_eq!(hidden, range, "{all}");
                    let lost = |r: &Row| r.ticked && r.status == Status::Differs;
                    let says = count.contains("to replace");
                    assert_eq!(says, a.rows.iter().any(lost), "{all}");
                    assert!(lines[h as usize - 1].contains("q quit"), "{all}");
                }
            }
        }
    }
}

/// The groups stay where they are as the cursor moves above them, and a
/// short window says which rows it shows.
#[test]
fn a_short_window_scrolls_and_says_which_rows_it_shows() {
    let mut a = mixed();
    assert!(!prose(&plain(&a, 80, 24)).contains("rows "));
    let short = plain(&a, 80, 12);
    assert!(short[10].contains("rows 1-"), "{}", short.join("\n"));
    for _ in 0..6 {
        assert!(plain(&a, 80, 24)[2].contains("Claude Code"));
        a.on_key(press(KeyCode::Down));
    }
    assert!(plain(&a, 80, 12)[10].contains("-7 of 7"));
}

/// Under `tui::FLOOR` the screen draws the "window too small" lines and
/// nothing else (owner ruling 2026-12-20).
#[test]
fn under_the_floor_the_screen_says_the_window_is_too_small() {
    let th = crate::theme::load("nord", None);
    let text = |w: u16, h: u16| {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| render(&app(), &th, &Caps::PLAIN, f)).unwrap();
        let buf = term.backend().buffer().clone();
        (0..h)
            .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let small = text(39, 12);
    assert!(
        small.contains("window too small") && small.contains("39x12 - needs 40x12"),
        "{small}"
    );
    assert!(!text(40, 12).contains("too small"));
}

#[test]
fn the_screen_draws_groups_ticks_and_statuses() {
    let caps = Caps {
        depth: crate::theme::ColorDepth::Truecolor,
        ansi: true,
        unicode: true,
    };
    let th = crate::theme::load("nord", None);
    let mut term = Terminal::new(TestBackend::new(72, 12)).unwrap();
    term.draw(|f| render(&app(), &th, &caps, f)).unwrap();
    let buf = term.backend().buffer();
    let text: Vec<String> = (0..buf.area().height)
        .map(|y| {
            (0..buf.area().width)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
        })
        .collect();
    let all = text.join("\n");
    assert!(
        text[0].starts_with("tasqx setup") && text[0].contains("under ~"),
        "{all}"
    );
    let line = |needle: &str| text.iter().find(|l| l.contains(needle)).unwrap();
    assert!(line("Claude Code").trim() == "Claude Code", "{all}");
    assert!(line("mcp").starts_with("▸ [x] mcp") && line("mcp").contains("not installed"));
    assert!(line("tasqx-workflow").contains("[ ]") && line("tasqx-workflow").contains("differs"));
    assert!(line("retro").contains("current"), "{all}");
    assert!(
        all.contains("enter install") && all.contains("q quit"),
        "{all}"
    );
}

/// D301: under slate the cursor row is the mint band and the key bar a
/// strip.
#[test]
fn under_slate_the_cursor_row_is_the_band_and_the_keys_a_strip() {
    let caps = Caps {
        depth: crate::theme::ColorDepth::Truecolor,
        ansi: true,
        unicode: true,
    };
    let th = crate::theme::load("slate", None);
    let mut term = Terminal::new(TestBackend::new(72, 12)).unwrap();
    term.draw(|f| render(&app(), &th, &caps, f)).unwrap();
    let buf = term.backend().buffer().clone();
    let y = (0..12)
        .find(|&y| (0..72).any(|x| buf[(x, y)].symbol() == "\u{25b8}"))
        .expect("a cursor row");
    crate::tui::testing::assert_slate_ground(&buf, y, 0..72, 11);
}

/// D302, #35: the table and `on_key` agree both ways: every key it names
/// does something, and every key it leaves out does nothing.
#[test]
fn the_key_table_and_the_handler_agree() {
    let make = || {
        let mut a = app();
        a.on_key(press(KeyCode::Char('j')));
        a
    };
    let state = |a: &App| (a.cursor, names(a), a.help.is_open());
    crate::tui::testing::assert_table_agrees(
        "setup",
        KEYS,
        crate::tui::testing::Input::Keys,
        &|ev| {
            let mut a = make();
            let before = state(&a);
            let action = a.on_key(ev);
            action.is_some() || state(&a) != before
        },
    );
}

/// `?` opens the help, and the key that closes it installs nothing and
/// leaves the ticks and the cursor as they were.
#[test]
fn closing_the_help_restores_the_screen_behind_it() {
    let mut a = app();
    a.on_key(press(KeyCode::Char('j')));
    let before = (a.cursor, names(&a));
    assert_eq!(a.on_key(press(KeyCode::Char('?'))), None);
    let th = crate::theme::load("nord", None);
    let mut term = Terminal::new(TestBackend::new(60, 20)).unwrap();
    term.draw(|f| render(&a, &th, &Caps::PLAIN, f)).unwrap();
    let buf = term.backend().buffer().clone();
    let text: String = (0..20)
        .map(|y| (0..60).map(|x| buf[(x, y)].symbol()).collect::<String>() + "\n")
        .collect();
    assert!(
        text.contains("tasqx keys") && text.contains("install every checked"),
        "{text}"
    );
    for (i, close) in [KeyCode::Enter, KeyCode::Char(' '), KeyCode::Char('q')]
        .into_iter()
        .enumerate()
    {
        if i > 0 {
            a.on_key(press(KeyCode::Char('?')));
        }
        assert!(a.help.is_open());
        assert_eq!(
            a.on_key(press(close)),
            None,
            "{close:?} acted behind the help"
        );
        assert_eq!((a.cursor, names(&a)), before, "{close:?}");
    }
}
