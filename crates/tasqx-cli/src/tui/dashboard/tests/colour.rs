//! Which signal takes which colour, and where a word must not be faint.

use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::KeyCode;
use ratatui::Terminal;

use super::{all_panels, all_text, app, caps, draw_at, ferry_queue, harbor, key, rgb, slate_at};
use crate::theme;
use crate::theme::{Caps, ColorDepth};
use crate::tui::dashboard::{render, App};

/// Where `needle` starts on the screen, as `(x, y)` in cells.
fn find_cell(buf: &Buffer, needle: &str) -> (u16, u16) {
    let area = buf.area();
    for y in 0..area.height {
        let row: Vec<String> = (0..area.width)
            .map(|x| buf[(x, y)].symbol().to_string())
            .collect();
        for x in 0..row.len() {
            if row[x..].concat().starts_with(needle) {
                return (x as u16, y);
            }
        }
    }
    panic!("{needle:?} is not on the screen:\n{}", all_text(buf))
}

/// Task #153: on the default theme the dashboard was one grey with a mint
/// band. Every panel title is mint now, the rules recede behind them, a
/// row's priority letter is in colour, and the
/// selected task's context line keeps its urgency and tag colours on its
/// band.
#[test]
fn the_default_theme_puts_each_signal_in_its_own_colour() {
    use ratatui::style::Modifier;
    let th = theme::builtin("slate").unwrap();
    let fg = |role: &str| rgb(th.role(role).fg.unwrap());
    // The ferry task, third by urgency, selected.
    let buf = slate_at(ferry_queue(false), 2, 120, 36, &caps());

    // Panel titles: every one in mint, the focused one bold too; the rule
    // they sit in is the frame grey, not the title's colour.
    for title in ["TASKS", "PROJECTS", "BURNDOWN", "PULSE", "EFFORT"] {
        let (x, y) = find_cell(&buf, title);
        assert_eq!(buf[(x, y)].fg, fg("accent"), "{title}");
    }
    let (x, y) = find_cell(&buf, "TASKS");
    assert!(
        buf[(x, y)].modifier.contains(Modifier::BOLD),
        "focused title"
    );
    let (x, y) = find_cell(&buf, "PROJECTS");
    assert!(
        !buf[(x, y)].modifier.contains(Modifier::BOLD),
        "unfocused title"
    );
    // `──2─ PROJECTS`: the label starts five cells before its title, and the
    // rule runs up to it.
    assert_eq!(buf[(x - 6, y)].fg, fg("card.frame"), "the rule recedes");

    // The group heading names its project in the project colour.
    let (x, y) = find_cell(&buf, "harbor —");
    assert_eq!(buf[(x, y)].fg, fg("project"));

    // An unselected row: its priority letter in colour, its ID quiet.
    let (x, y) = find_cell(&buf, "#38 H ");
    assert_eq!(buf[(x + 4, y)].fg, fg("priority.H"), "the priority letter");
    assert_eq!(buf[(x, y)].fg, fg("muted"), "#38's ID");
    let (x, y) = find_cell(&buf, "#53 M ");
    assert_eq!(buf[(x + 4, y)].fg, fg("priority.M"));

    // The selected task's context line, on its band.
    let band = rgb(th.role("surface.context").bg.unwrap());
    let on = |role: &str| rgb(th.role_on(role, "surface.context").fg.unwrap());
    let (x, y) = find_cell(&buf, "13.5  ·  2h");
    assert_eq!(buf[(x, y)].bg, band);
    let urgency = th.ramp_on(13.5 / 12.0, "surface.context").fg.unwrap();
    assert_eq!(buf[(x, y)].fg, rgb(urgency), "urgency");
    let (x, y) = find_cell(&buf, "+mobile");
    assert_eq!(buf[(x, y)].fg, on("tag"), "tags");
    assert_eq!(buf[(x, y)].bg, band);
    let (x, y) = find_cell(&buf, "2h estimate");
    assert_eq!(buf[(x, y)].fg, fg("surface.context"), "the rest");
}

/// Task #153: at 16 colours the selected title was bold over the band, and
/// a terminal draws bold black as dark grey, so on the light-grey band the
/// title all but vanished. The band drops its bold there (D301), and so does
/// every word laid on it.
#[test]
fn the_selected_title_is_not_bold_on_a_16_colour_band() {
    use ratatui::style::Modifier;
    let c16 = Caps {
        depth: ColorDepth::Ansi16,
        ..caps()
    };
    let buf = slate_at(ferry_queue(false), 2, 80, 24, &c16);
    let (x, y) = find_cell(&buf, "Keep the last");
    for dx in 0..13 {
        let c = &buf[(x + dx, y)];
        assert!(
            !c.modifier.contains(Modifier::BOLD),
            "({},{y}) is bold",
            x + dx
        );
        assert_eq!(c.fg, ratatui::style::Color::Indexed(0), "({},{y})", x + dx);
    }
}

/// Task #153: `mono`'s rules are faint, and a word laid on one kept the
/// faint of the cells under it, so the header, the cues and the range stayed
/// at half brightness although no word's role is faint.
#[test]
fn no_word_on_a_rule_is_faint() {
    use ratatui::style::Modifier;
    let th = theme::builtin("mono").unwrap();
    let panels = all_panels();
    let mut a = App::new(harbor(), panels.clone(), 7, true);
    a.observe(&panels, false);
    for (w, h) in [(120, 36), (80, 24), (60, 20)] {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| render(&a, &th, &caps(), f)).unwrap();
        let buf = term.backend().buffer().clone();
        for y in 0..h {
            for x in 0..w {
                let c = &buf[(x, y)];
                assert!(
                    !c.modifier.contains(Modifier::DIM)
                        || !c.symbol().chars().any(char::is_alphanumeric),
                    "{w}x{h}: {:?} at ({x},{y}) is faint:\n{}",
                    c.symbol(),
                    all_text(&buf)
                );
            }
        }
    }
}

/// Task #153: the focused panel's title took its bold after the theme had
/// been turned into terminal colours, so at 16 colours slate-light drew it
/// bold black, which a terminal shows as dark grey on white (4.0:1). The
/// bold goes through the theme now: kept where it reads, dropped where it
/// would not, and the `▸` marks the focus either way.
#[test]
fn the_focused_title_keeps_its_bold_only_where_it_reads() {
    use ratatui::style::Modifier;
    let panels = all_panels();
    let mut a = App::new(harbor(), panels.clone(), 7, true);
    a.observe(&panels, false);
    let c16 = Caps {
        depth: ColorDepth::Ansi16,
        ..caps()
    };
    for (name, caps, bold) in [
        ("slate-light", &c16, false),
        ("slate-light", &caps(), true),
        ("slate", &caps(), true),
        ("mono", &caps(), true),
    ] {
        let th = theme::builtin(name).unwrap();
        let mut term = Terminal::new(TestBackend::new(80, 24)).unwrap();
        term.draw(|f| render(&a, &th, caps, f)).unwrap();
        let buf = term.backend().buffer().clone();
        let (x, y) = find_cell(&buf, "▸TASKS");
        assert_eq!(
            buf[(x + 1, y)].modifier.contains(Modifier::BOLD),
            bold,
            "{name} at {:?}",
            caps.depth
        );
    }
}

/// Task #153: PULSE drew `slower` in the running timer's mint. A slowdown is
/// a warning, no change is nothing to look at, and only `faster` is good news.
#[test]
fn pulse_colours_the_trend_by_what_it_means() {
    let th = theme::builtin("slate").unwrap();
    for (recent, word, role) in [
        (15.5, "slower", "warn"),
        (10.0, "steady", "muted"),
        (5.0, "faster", "timer.active"),
    ] {
        let mut d = harbor();
        // Work finished before the fortnight, or there is no trend to colour.
        d.pulse.cycle_earlier = true;
        d.pulse.cycle_days = Some(10.0);
        d.pulse.cycle_days_recent = Some(recent);
        let buf = slate_at(d, 0, 200, 36, &caps());
        let (x, y) = find_cell(&buf, word);
        assert_eq!(buf[(x, y)].fg, rgb(th.role(role).fg.unwrap()), "{word}");
    }
}

/// Task #153: a theme that paints no band keeps the context line's plain
/// words in its muted colour, as D301 promised those themes their look; only
/// the signals on the line take a colour.
#[test]
fn a_theme_without_a_band_keeps_its_context_words_muted() {
    let panels = all_panels();
    let mut a = App::new(ferry_queue(false), panels.clone(), 7, true);
    a.observe(&panels, false);
    a.on_key(key(KeyCode::Char('j')));
    a.on_key(key(KeyCode::Char('j')));
    let buf = draw_at(&a, 120, 36, &caps());
    let nord = theme::builtin("nord").unwrap();
    let (x, y) = find_cell(&buf, "2h estimate");
    assert_eq!(buf[(x, y)].fg, rgb(nord.role("muted").fg.unwrap()));
    let (x, y) = find_cell(&buf, "+mobile");
    assert_eq!(buf[(x, y)].fg, rgb(nord.role("tag").fg.unwrap()));
}

/// Task #153: the header's `6 open` named no colour, so it took the colour of
/// the rule it is drawn over. That was the muted grey until the rules receded
/// into the frame grey, which no text is held to 4.5:1 in. No word of the
/// header or on a rule is drawn in the frame's colour, wide or narrow.
#[test]
fn no_word_on_a_rule_takes_the_rules_own_colour() {
    let frame = rgb(theme::builtin("slate")
        .unwrap()
        .role("card.frame")
        .fg
        .unwrap());
    for (w, h) in [(120, 36), (80, 24), (60, 20)] {
        let buf = slate_at(ferry_queue(false), 0, w, h, &caps());
        for y in 0..h {
            for x in 0..w {
                let c = &buf[(x, y)];
                assert!(
                    c.fg != frame || !c.symbol().chars().any(char::is_alphanumeric),
                    "{w}x{h}: {:?} at ({x},{y}) is in the frame grey:\n{}",
                    c.symbol(),
                    all_text(&buf)
                );
            }
        }
    }
}

/// D301: under slate the dashboard sits on the canvas, the TASKS cursor row
/// on the mint band across its panel, and the key legend on its strip — the
/// selection and the warnings beside it read together, as task #64 asks.
#[test]
fn under_slate_the_cursor_row_is_the_band_and_the_legend_a_strip() {
    let a = app();
    let th = theme::load("slate", None);
    let mut term = Terminal::new(TestBackend::new(120, 36)).unwrap();
    term.draw(|f| render(&a, &th, &caps(), f)).unwrap();
    let buf = term.backend().buffer().clone();
    // The cursor glyph, not the focus mark in the TASKS rule: the one
    // followed by a task id.
    let row = |y: u16| (0..120).map(|x| buf[(x, y)].symbol()).collect::<String>();
    let y = (0..36)
        .find(|&y| row(y).contains("\u{25b8} #"))
        .expect("a cursor row");
    let x = (0..120)
        .find(|&x| buf[(x, y)].symbol() == "\u{25b8}")
        .unwrap();
    let footer = a.screen(120, 36).unwrap().footer_y;
    crate::tui::testing::assert_slate_ground(&buf, y, x..x + 30, footer);
}

/// Task #160: a `surface.context` whose two colours are one, or become one at
/// 256 or 16 colours, still reads. At truecolor it is drawn in the terminal's
/// own colours, and the words kept the ones picked for the band that was not
/// drawn, light on a light terminal among them.
#[test]
fn a_context_band_of_one_colour_leaves_its_words_readable() {
    for (pair, depth) in crate::tui::tests::ONE_COLOUR_BANDS {
        let th = crate::tui::tests::slate_with(&format!("surface.context = {pair}\n"));
        let mut a = App::new(ferry_queue(false), all_panels(), 7, true);
        a.observe(&all_panels(), false);
        for _ in 0..2 {
            a.on_key(key(KeyCode::Char('j')));
        }
        let caps = Caps { depth, ..caps() };
        let mut term = Terminal::new(TestBackend::new(120, 36)).unwrap();
        term.draw(|f| render(&a, &th, &caps, f)).unwrap();
        let buf = term.backend().buffer().clone();
        let (x, y) = find_cell(&buf, "13.5  ·  2h");
        for x in x..x + 50 {
            let c = &buf[(x, y)];
            assert!(
                c.symbol() == " " || crate::tui::tests::is_readable(c),
                "{pair} at {depth:?}: {c:?} at {x}"
            );
        }
    }
}
