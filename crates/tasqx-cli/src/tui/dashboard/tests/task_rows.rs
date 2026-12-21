//! D312: the selected task's room, and the running clock (#65, #71).

use ratatui::crossterm::event::KeyCode;

use super::{all_panels, caps, cell_text, draw_at, ferry_queue, key, FERRY};
use crate::render;
use crate::theme::Caps;
use crate::tui::dashboard::chrome::interior;
use crate::tui::dashboard::model::{Dashboard, PanelId};
use crate::tui::dashboard::App;

/// The TASKS panel's body at `w`×`h`, one string per line, with the cursor
/// `down` rows from the top, under the configured panels or TASKS alone.
fn tasks_body_at(d: Dashboard, down: usize, w: u16, h: u16, caps: &Caps) -> Vec<String> {
    tasks_body_in(d, all_panels(), down, w, h, caps)
}

fn tasks_body_in(
    d: Dashboard,
    panels: Vec<PanelId>,
    down: usize,
    w: u16,
    h: u16,
    caps: &Caps,
) -> Vec<String> {
    let mut a = App::new(d, panels.clone(), 7, true);
    a.observe(&panels, false);
    for _ in 0..down {
        a.on_key(key(KeyCode::Char('j')));
    }
    let buf = draw_at(&a, w, h, caps);
    let screen = a.screen(w, h).unwrap();
    // On the narrow rung (D313) the list is drawn in the one slot.
    let list = screen
        .placement(PanelId::Tasks)
        .or_else(|| screen.placement(PanelId::Slot))
        .expect("the list is placed");
    let r = interior(list);
    cell_text(&buf, r.x, r.y, r.width, r.height)
        .lines()
        .map(|l| l.trim_end().to_string())
        .collect()
}

/// #65: at all three reference sizes the selected ferry task shows every
/// word of its title and the whole `today 17:00`, followed by one context
/// line with its priority, urgency, estimate and tags, while an unselected
/// long title stays on one line, cut with an ellipsis.
#[test]
fn the_selected_task_shows_its_whole_title_deadline_and_context() {
    for (w, h) in [(120, 36), (80, 24), (60, 20)] {
        // The ferry task is the third row by urgency.
        let body = tasks_body_at(ferry_queue(false), 2, w, h, &caps());
        let at = body
            .iter()
            .position(|l| l.contains("#42"))
            .unwrap_or_else(|| panic!("{w}x{h}: no ferry row:\n{}", body.join("\n")));
        assert!(body[at].contains('▸'), "{w}x{h}: {}", body[at]);
        assert!(body[at].ends_with("today 17:00"), "{w}x{h}: {}", body[at]);
        // In cells, not bytes: the cursor glyph is three bytes wide.
        let title_col = body[at].chars().position(|c| c == 'K').unwrap();
        let mut words = String::new();
        let mut next = at;
        for line in &body[at..] {
            let rest: String = line.chars().skip(title_col).collect();
            let rest = rest.trim();
            if rest.starts_with("13.5  ") {
                break;
            }
            words.push_str(rest.trim_end_matches("today 17:00").trim());
            words.push(' ');
            next += 1;
        }
        assert_eq!(
            words.trim(),
            FERRY,
            "{w}x{h}: the selected title is not whole:\n{}",
            body.join("\n")
        );
        let context = &body[next];
        assert!(
            context.trim_start().starts_with("13.5  ·  2h"),
            "{w}x{h}: {context}"
        );
        // Whole where the full-width list (D313) has room, cut with an
        // ellipsis where it has not, and on one line either way.
        let long = body.iter().position(|l| l.contains("#53")).unwrap();
        assert!(
            body[long].ends_with("prices") || body[long].ends_with('…'),
            "{w}x{h}: {}",
            body[long]
        );
        assert!(
            body.get(long + 1).is_none_or(|l| {
                let l = l.trim_start();
                l.is_empty() || l.starts_with('#') || l.starts_with('▍') || l.starts_with('…')
            }),
            "{w}x{h}: an unselected long title must stay on one line:\n{}",
            body.join("\n")
        );
    }
}

/// #65: every unselected row is one line, IDs and titles start in the same
/// columns, and the right edge holds a whole deadline or state word.
#[test]
fn unselected_rows_align_and_keep_their_right_edge_whole() {
    let body = tasks_body_in(ferry_queue(false), vec![PanelId::Tasks], 1, 80, 24, &caps());
    let row = |id: &str| {
        body.iter()
            .find(|l| l.contains(id))
            .unwrap_or_else(|| panic!("no {id}:\n{}", body.join("\n")))
    };
    assert!(row("#38").ends_with("! overdue"), "{}", row("#38"));
    assert!(row("#48").ends_with("blocked"), "{}", row("#48"));
    let ids: Vec<usize> = ["#38", "#37", "#48", "#53"]
        .iter()
        .map(|id| render::width(&row(id)[..row(id).find(id).unwrap()]))
        .collect();
    assert!(ids.windows(2).all(|p| p[0] == p[1]), "{ids:?}");
    let ends: Vec<usize> = ["#38", "#48"]
        .iter()
        .map(|id| render::width(row(id)))
        .collect();
    assert_eq!(
        ends[0],
        ends[1],
        "the edge is not one column:\n{}",
        body.join("\n")
    );
}

/// #71: the running row carries its marker and THIS run's clock — 12
/// minutes from 11:48 to 12:00, not the five hours tracked before — and the
/// clock stays on its row as the cursor moves past it.
#[test]
fn the_running_clock_is_this_runs_and_stays_with_its_task() {
    for down in [0, 2, 4] {
        let body = tasks_body_in(
            ferry_queue(true),
            vec![PanelId::Tasks],
            down,
            120,
            36,
            &caps(),
        );
        let ferry: Vec<&String> = body.iter().filter(|l| l.contains("#42")).collect();
        assert_eq!(ferry.len(), 1, "{}", body.join("\n"));
        assert!(
            ferry[0].ends_with("▶ 12m"),
            "cursor {down}: the clock left its task:\n{}",
            body.join("\n")
        );
        assert!(
            !body.iter().any(|l| l.contains("5h")),
            "cursor {down}: the tracked total is not this run's clock:\n{}",
            body.join("\n")
        );
        assert_eq!(
            body.iter().filter(|l| l.contains('▸')).count(),
            1,
            "one selection marker:\n{}",
            body.join("\n")
        );
    }
    // Selected, the running task says this run's length, when it began, its
    // deadline and its estimate: the full-width list (D313) has room for all
    // four; a narrower one drops the start first (`task_row`'s own tests).
    let body = tasks_body_in(ferry_queue(true), vec![PanelId::Tasks], 2, 120, 36, &caps());
    assert!(
        body.iter().any(|l| l.trim_start()
            == "Running 12m  ·  since 11:48 UTC  ·  due today 17:00  ·  2h"),
        "{}",
        body.join("\n")
    );
}

/// #71 in monochrome: the clock, the overdue word and the cursor are three
/// different shapes, with no colour at all.
#[test]
fn running_overdue_and_the_cursor_differ_without_colour() {
    let body = tasks_body_in(
        ferry_queue(true),
        vec![PanelId::Tasks],
        1,
        80,
        24,
        &Caps::PLAIN,
    );
    let line = |id: &str| body.iter().find(|l| l.contains(id)).unwrap().clone();
    assert!(line("#42").ends_with("* 12m"), "{}", line("#42"));
    assert!(line("#38").ends_with("! overdue"), "{}", line("#38"));
    assert!(
        line("#51").trim_start().starts_with("> #51"),
        "{}",
        line("#51")
    );
}
