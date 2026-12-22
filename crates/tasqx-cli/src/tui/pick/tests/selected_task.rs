//! D312: the selected task's room, and the running clock (#65, #71).

use ratatui::crossterm::event::KeyCode;

use super::{all_text, caps, draw, harbor, line_at, press, FERRY};
use crate::theme::Caps;
use crate::tui::pick::App;

/// The list's lines: the frame less its header (which names the running
/// task too) and the blank line under it.
fn lines_at(app: &mut App, w: u16, h: u16) -> Vec<String> {
    app.observe(w, h);
    all_text(&draw(app, w, h))
        .lines()
        .skip(2)
        .map(str::to_string)
        .collect()
}

/// #65 in pick: at all three reference sizes the selected ferry task shows
/// every word of its title and the whole `today 17:00`, then one context line
/// with priority, urgency, estimate and tags; an unselected long title stays
/// on one line, cut with an ellipsis.
#[test]
fn the_selected_task_shows_its_whole_title_deadline_and_context() {
    for (w, h) in [(120, 36), (80, 24), (60, 20)] {
        let mut a = harbor(false, caps());
        a.on_key(press(KeyCode::Char('j')));
        a.on_key(press(KeyCode::Char('j')));
        let text = lines_at(&mut a, w, h);
        let at = text
            .iter()
            .position(|l| l.contains("#42"))
            .unwrap_or_else(|| panic!("{w}x{h}: no ferry row:\n{}", text.join("\n")));
        assert!(text[at].contains('▸'), "{w}x{h}: {}", text[at]);
        assert!(text[at].ends_with("today 17:00"), "{w}x{h}: {}", text[at]);
        let col = text[at].chars().position(|c| c == 'K').unwrap();
        let mut words = String::new();
        let mut next = at;
        for line in &text[at..] {
            let rest: String = line.chars().skip(col).collect();
            if rest.starts_with("13.5  ") {
                break;
            }
            words.push_str(rest.trim_end_matches("today 17:00").trim());
            words.push(' ');
            next += 1;
        }
        assert_eq!(words.trim(), FERRY, "{w}x{h}:\n{}", text.join("\n"));
        assert!(
            text[next].trim_start().starts_with("13.5  ·  2h"),
            "{w}x{h}: {}",
            text[next]
        );
        assert!(
            text.iter()
                .any(|l| l.contains("#53") && l.contains('…') && !l.contains("price list")),
            "{w}x{h}:\n{}",
            text.join("\n")
        );
        assert!(
            text.iter()
                .any(|l| l.contains("#38") && l.ends_with("! overdue")),
            "{w}x{h}:\n{}",
            text.join("\n")
        );
    }
}

/// #71 in pick: the running row carries its marker and THIS run's clock — 12
/// minutes since 11:48, not the five hours tracked before — on its own row
/// wherever the cursor is, and selected it keeps its deadline and estimate.
#[test]
fn the_running_clock_is_this_runs_and_stays_with_its_task() {
    for down in 0..4 {
        let mut a = harbor(true, caps());
        for _ in 0..down {
            a.on_key(press(KeyCode::Char('j')));
        }
        let text = lines_at(&mut a, 120, 36);
        let ferry: Vec<&String> = text.iter().filter(|l| l.contains("#42")).collect();
        assert_eq!(ferry.len(), 1, "{}", text.join("\n"));
        assert!(
            ferry[0].ends_with("▶ 12m"),
            "cursor {down}:\n{}",
            text.join("\n")
        );
        assert!(
            !text.iter().any(|l| l.contains("5h")),
            "cursor {down}: the tracked total is not this run's clock:\n{}",
            text.join("\n")
        );
        assert_eq!(
            text.iter().filter(|l| l.contains('▸')).count(),
            1,
            "{}",
            text.join("\n")
        );
    }
    let mut a = harbor(true, caps());
    a.on_key(press(KeyCode::Char('j')));
    a.on_key(press(KeyCode::Char('j')));
    let text = lines_at(&mut a, 120, 36);
    assert!(
        text.iter().any(|l| l
            .trim_start()
            .starts_with("Running 12m  ·  since 11:48 UTC  ·  due today 17:00  ·  2h")),
        "{}",
        text.join("\n")
    );
}

/// #71 in monochrome: clock, overdue word and cursor are three shapes.
#[test]
fn running_overdue_and_the_cursor_differ_without_colour() {
    let mut a = harbor(true, Caps::PLAIN);
    a.on_key(press(KeyCode::Char('j')));
    let text = lines_at(&mut a, 80, 24);
    let line = |id: &str| text.iter().find(|l| l.contains(id)).unwrap().clone();
    assert!(line("#42").ends_with("* 12m"), "{}", line("#42"));
    assert!(line("#38").ends_with("! overdue"), "{}", line("#38"));
    assert!(
        line("#51").trim_start().starts_with("> #51"),
        "{}",
        line("#51")
    );
}

/// Review round 1: pick read the clock once, on entry, so a run started at
/// 11:48 still said 12m after any number of keys. Every redraw measures the
/// run again from its `active_since`, at the one instant that frame is
/// drawn at.
#[test]
fn the_running_clock_moves_on_from_active_since_at_every_redraw() {
    let mut a = harbor(true, caps());
    a.observe(120, 36);
    assert!(all_text(&draw(&a, 120, 36)).contains("▶ 12m"));
    a.retime("2026-09-16T12:05:00Z".parse().unwrap());
    a.on_key(press(KeyCode::Char('j')));
    let text = all_text(&draw(&a, 120, 36));
    assert!(text.contains("▶ 17m"), "{text}");
    assert!(!text.contains("12m"), "{text}");
    // Hours later the row still ends on its last cell.
    a.retime("2026-09-16T15:30:00Z".parse().unwrap());
    a.on_key(press(KeyCode::Char('k')));
    let buf = draw(&a, 120, 36);
    let ferry = (3..36)
        .map(|y| line_at(&buf, y))
        .find(|l| l.contains("#42"))
        .unwrap();
    assert!(ferry.ends_with("▶ 3h42"), "{ferry:?}");
    assert_eq!(ferry.chars().count(), 119, "{ferry:?}");
}

/// Task #160 in pick: every word on a context band whose two colours are one
/// can be read.
#[test]
fn a_context_band_of_one_colour_leaves_its_words_readable() {
    for (pair, depth) in crate::tui::tests::ONE_COLOUR_BANDS {
        let mut a = harbor(false, Caps { depth, ..caps() });
        a.theme = crate::tui::tests::slate_with(&format!("surface.context = {pair}\n"));
        a.on_key(press(KeyCode::Char('j')));
        a.on_key(press(KeyCode::Char('j')));
        a.observe(120, 36);
        let buf = draw(&a, 120, 36);
        let (y, x) = super::find(&buf, "13.5  ·  2h");
        for x in x..x + 50 {
            let c = &buf[(x, y)];
            assert!(
                c.symbol() == " " || crate::tui::tests::is_readable(c),
                "{pair} at {depth:?}: {c:?} at {x}"
            );
        }
    }
}
