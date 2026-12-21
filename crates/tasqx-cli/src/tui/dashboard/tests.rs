//! Tests for the dashboard screen: the state machine, and the three assertions
//! that bind `render` to `layout`.
//!
//! The binding tests exist because of a failure `pick.rs` records against
//! itself — a pure geometry function can be right while `render` quietly
//! ignores it, and that is what shipped there once. A `contains` over the whole
//! buffer does not catch it: it is satisfied by a panel drawn one row off, in
//! the wrong column, or by a task whose title happens to read "BLOCKED on
//! legal". Three assertions are needed, and none of them alone is enough.

use super::*;
use crate::theme::{self, ColorDepth};
use jiff::civil::date;
use model::Sources;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};
use ratatui::Terminal;
use serde_json::json;

// ============================================================================
// Fixtures
// ============================================================================

fn caps() -> Caps {
    Caps {
        depth: ColorDepth::Truecolor,
        ansi: true,
        unicode: true,
    }
}

fn ascii_caps() -> Caps {
    Caps {
        depth: ColorDepth::Ansi16,
        ansi: true,
        unicode: false,
    }
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent {
        code,
        modifiers: KeyModifiers::NONE,
        kind: KeyEventKind::Press,
        state: KeyEventState::NONE,
    }
}

/// A store with enough in it that every panel has something to draw — an empty
/// panel would satisfy a containment test trivially.
fn dash() -> Dashboard {
    let task = |id: i64, title: &str| {
        json!({
            "_rev": 1, "active_since": null, "blocked": false, "completed": null,
            "created": "2026-08-01T09:00:00Z", "due": null, "estimate": null,
            "id": format!("019fd213-0000-7000-8000-{id:012}"),
            "modified": "2026-08-01T09:00:00Z", "priority": "M", "project": "work",
            "recurrence": null, "remind": null, "scheduled": null, "short_id": id,
            "status": "pending", "tags": [], "title": title, "tracked": "PT0S",
            "urgency": id as f64, "wait": null
        })
    };
    let mut running = task(1, "the running one");
    running["status"] = json!("active");
    running["active_since"] = json!("2026-08-05T11:00:00Z");
    let mut blocked = task(2, "the blocked one");
    blocked["blocked"] = json!(true);
    let mut overdue = task(3, "the overdue one");
    overdue["due"] = json!("2026-07-01T00:00:00Z");

    model::build(
        Sources {
            tasks: &json!({ "count": 5, "tasks": [
                running, blocked, overdue, task(4, "a plain one"), task(5, "another")
            ]}),
            summary: &json!({ "groups": [{
                "count": 5, "project": "work", "est_total": "PT4H", "tracked_total": "PT1H",
                "tokens_cache_read": 900, "tokens_cache_creation": 80,
                "tokens_in": 7, "tokens_out": 5
            }]}),
            projects: &json!({ "count": 1, "projects": [{
                "archived": false, "default": true, "description": null,
                "id": "019fd213-0001-7000-8000-000000000001", "name": "work"
            }]}),
            events: &json!({ "count": 0, "events": [] }),
            event_limit: 100,
            days: 7,
        },
        "2026-08-05T12:00:00Z".parse().unwrap(),
        date(2026, 8, 5),
    )
}

/// A store whose DUE panel genuinely overflows: two tasks in each of the four
/// buckets, so twelve body lines behind four bucket names.
fn deadline_heavy() -> Dashboard {
    let due = |id: i64, title: &str, when: &str| {
        json!({
            "_rev": 1, "active_since": null, "blocked": false, "completed": null,
            "created": "2026-08-01T09:00:00Z", "due": when, "estimate": null,
            "id": format!("019fd213-0000-7000-8000-{id:012}"),
            "modified": "2026-08-01T09:00:00Z", "priority": "M", "project": "work",
            "recurrence": null, "remind": null, "scheduled": null, "short_id": id,
            "status": "pending", "tags": [], "title": title, "tracked": "PT0S",
            "urgency": id as f64, "wait": null
        })
    };
    let rows = vec![
        due(1, "overdue one", "2026-08-01T00:00:00Z"),
        due(2, "overdue two", "2026-08-02T00:00:00Z"),
        due(3, "today one", "2026-08-05T00:00:00Z"),
        due(4, "today two", "2026-08-05T00:00:00Z"),
        due(5, "tomorrow one", "2026-08-06T00:00:00Z"),
        due(6, "tomorrow two", "2026-08-06T00:00:00Z"),
        due(7, "this week one", "2026-08-09T00:00:00Z"),
        due(8, "LAST DEADLINE", "2026-08-10T00:00:00Z"),
    ];
    model::build(
        Sources {
            tasks: &json!({ "count": rows.len(), "tasks": rows }),
            summary: &json!({ "groups": [{
                "count": 8, "project": "work", "est_total": "PT4H", "tracked_total": "PT1H",
                "tokens_cache_read": 0, "tokens_cache_creation": 0,
                "tokens_in": 0, "tokens_out": 0
            }]}),
            projects: &json!({ "count": 1, "projects": [{
                "archived": false, "default": true, "description": null,
                "id": "019fd213-0001-7000-8000-000000000001", "name": "work"
            }]}),
            events: &json!({ "count": 0, "events": [] }),
            event_limit: 100,
            days: 7,
        },
        "2026-08-05T12:00:00Z".parse().unwrap(),
        date(2026, 8, 5),
    )
}

/// Every task row the list holds, in draw order — what the cursor walks.
fn task_rows(d: &Dashboard) -> Vec<&model::Task> {
    d.tasks.groups.iter().flat_map(|g| &g.rows).collect()
}

fn all_panels() -> Vec<PanelId> {
    vec![
        PanelId::Tasks,
        PanelId::Projects,
        PanelId::Burndown,
        PanelId::Pulse,
        PanelId::Effort,
        PanelId::Tokens,
        PanelId::Activity,
    ]
}

fn app() -> App {
    App::new(dash(), all_panels(), 7, true)
}

fn draw_at(app: &App, w: u16, h: u16, caps: &Caps) -> Buffer {
    let th = theme::load("nord", None);
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|f| render(app, &th, caps, f)).unwrap();
    term.backend().buffer().clone()
}

fn all_text(buf: &Buffer) -> String {
    (0..buf.area().height)
        .map(|y| {
            (0..buf.area().width)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The text inside one rect, rows joined.
///
/// `pick`'s `line_at` reads a FULL terminal row, which on a three-column
/// dashboard crosses NEXT UP, DUE and BLOCKED at once — every existing
/// assertion idiom in this repo is single-column and does not transfer.
fn cell_text(buf: &Buffer, x: u16, y: u16, w: u16, h: u16) -> String {
    (y..y + h)
        .map(|row| {
            (x..x + w)
                .map(|col| buf[(col, row)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Every rung, plus the floor.
const SIZES: [(u16, u16); 6] = [(160, 44), (120, 32), (96, 28), (80, 24), (60, 16), (56, 14)];

// ============================================================================
// Binding render to layout
// ============================================================================

/// (1) Each panel's rule is at the exact position the layout gave it.
///
/// Equality of a slice at a computed position, not a `contains` over the screen:
/// a substring match is satisfied by a rule drawn at the wrong row or in the
/// wrong column, which is precisely the drift being guarded.
#[test]
fn every_panel_draws_its_rule_where_the_layout_put_it() {
    for (w, h) in SIZES {
        let a = app();
        let buf = draw_at(&a, w, h, &caps());
        let screen = a.screen(w, h).unwrap();
        for p in &screen.panels {
            let id = if p.id == PanelId::Slot {
                a.focus()
            } else {
                p.id
            };
            let label = rule_label(id, id == a.focus(), true);
            let x0 = left_chrome(p) + 1;
            let got = cell_text(&buf, x0, p.y, render::width(&label) as u16, 1);
            assert_eq!(
                got,
                label,
                "{w}x{h}: {:?}'s rule is not at ({x0}, {}):\n{}",
                p.id,
                p.y,
                all_text(&buf)
            );
        }
    }
}

/// (2) Nothing is drawn that the layout did not place — the half (1) is blind
/// to, because a per-placement check never looks at a panel that has no
/// placement.
#[test]
fn no_panel_is_drawn_that_the_layout_did_not_place() {
    for (w, h) in SIZES {
        let a = app();
        let buf = draw_at(&a, w, h, &caps());
        let screen = a.screen(w, h).unwrap();
        for id in all_panels() {
            // Positional, not a free-text census: a hostile task title spelling
            // `──8─ TOKENS ` in a body row would forge a header that a
            // whole-buffer search counts.
            // Both spellings: the focused panel's rule carries the marker, so a
            // needle built only from the unfocused form would miss it and
            // report the focused panel as never drawn.
            let plain = rule_label(id, false, true);
            let marked = rule_label(id, true, true);
            let drawn = screen
                .panels
                .iter()
                .filter(|p| {
                    let row = cell_text(&buf, p.x, p.y, p.w, 1);
                    row.contains(plain.trim_end_matches(['─', ' ']))
                        || row.contains(marked.trim_end_matches(['─', ' ']))
                })
                .count();
            let placed = usize::from(
                screen.placement(id).is_some() || (id == a.focus() && screen.has_slot()),
            );
            assert_eq!(
                drawn,
                placed,
                "{w}x{h}: {id:?} drawn {drawn} times, placed {placed}:\n{}",
                all_text(&buf)
            );
        }
    }
}

/// (3) A panel paints only inside its own rectangle.
///
/// One panel at a time onto a blank buffer. Differential ownership over the
/// finished screen cannot work: a ratatui Buffer records the last writer per
/// cell and not who wrote it, so an overflow is repainted by whatever is drawn
/// next and disappears.
#[test]
fn a_panel_paints_only_inside_its_own_rectangle() {
    let th = theme::load("nord", None);
    for (w, h) in SIZES {
        let a = app();
        let screen = a.screen(w, h).unwrap();
        for p in &screen.panels {
            let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
            term.draw(|f| draw_panel(p, &a, &th, &caps(), f)).unwrap();
            let buf = term.backend().buffer().clone();
            let inner = interior(p);
            for y in 0..h {
                for x in 0..w {
                    if buf[(x, y)].symbol() == " " {
                        continue;
                    }
                    assert!(
                        x >= inner.x
                            && x < inner.x + inner.width
                            && y >= inner.y
                            && y < inner.y + inner.height,
                        "{w}x{h}: {:?} painted ({x},{y}) outside its interior {inner:?}",
                        p.id
                    );
                }
            }
        }
    }
}

/// (4) The body inside each rectangle is the body of the panel the layout put
/// there — not merely *a* body.
///
/// Added after a bite-check found (2) blind to half the drift it claimed to
/// cover: (2) censuses rule labels, and rules are drawn by the chrome pass, so
/// a stray `draw_panel` overwriting a neighbour's body left every other
/// assertion green. Comparing each rect against a solo render of the panel that
/// belongs there is what closes it.
#[test]
fn the_body_in_each_rect_is_the_panel_the_layout_placed_there() {
    let th = theme::load("nord", None);
    for (w, h) in SIZES {
        let a = app();
        let full = draw_at(&a, w, h, &caps());
        let screen = a.screen(w, h).unwrap();
        for p in &screen.panels {
            let mut solo = Terminal::new(TestBackend::new(w, h)).unwrap();
            solo.draw(|f| draw_panel(p, &a, &th, &caps(), f)).unwrap();
            let solo = solo.backend().buffer().clone();
            let inner = interior(p);
            assert_eq!(
                cell_text(&full, inner.x, inner.y, inner.width, inner.height),
                cell_text(&solo, inner.x, inner.y, inner.width, inner.height),
                "{w}x{h}: the body at {:?}'s rect is not what {:?} draws:\n{}",
                p.id,
                p.id,
                all_text(&full)
            );
        }
    }
}

/// The chrome and the layout must agree about where a panel ends, or a seam
/// glyph lands in the middle of a task title on every row.
#[test]
fn every_panel_ends_on_a_seam_or_the_frame_edge() {
    for (w, h) in SIZES {
        let a = app();
        let buf = draw_at(&a, w, h, &caps());
        for p in &a.screen(w, h).unwrap().panels {
            let x = p.x + p.w - 1;
            for y in p.y + 1..p.y + p.h {
                assert_eq!(
                    buf[(x, y)].symbol(),
                    "│",
                    "{w}x{h}: {:?} does not end on a vertical at ({x},{y}):\n{}",
                    p.id,
                    all_text(&buf)
                );
            }
        }
    }
}

/// The junction glyph is a function of BOTH neighbours, which is the whole
/// reason chrome is composited at screen level rather than by each panel.
#[test]
fn a_junction_reflects_the_panels_on_both_sides_of_it() {
    let a = app();
    let buf = draw_at(&a, 160, 44, &caps());
    let screen = a.screen(160, 44).unwrap();
    let burndown = screen.placement(PanelId::Burndown).unwrap();
    let seam = burndown.x + burndown.w - 1;

    // The metrics band's rule: a seam starts under it, so it tees down.
    assert_eq!(
        buf[(seam, burndown.y)].symbol(),
        "┬",
        "the band's rule must tee downward at the seam:\n{}",
        all_text(&buf)
    );
    // The closing rule tees back up.
    assert_eq!(
        buf[(seam, screen.rule_y)].symbol(),
        "┴",
        "the closing rule must tee upward at the seam"
    );
    // The frame's own corners.
    assert_eq!(buf[(0, 0)].symbol(), "┌");
    assert_eq!(buf[(159, 0)].symbol(), "┐");
    assert_eq!(buf[(0, screen.rule_y)].symbol(), "└");
    assert_eq!(buf[(159, screen.rule_y)].symbol(), "┘");
}

/// A rule between two full-width bands meets the frame in a tee at both ends.
#[test]
fn a_rule_between_bands_tees_into_the_frame() {
    let a = app();
    let buf = draw_at(&a, 160, 44, &caps());
    let screen = a.screen(160, 44).unwrap();
    let y = screen.placement(PanelId::Projects).unwrap().y;
    assert_eq!(buf[(0, y)].symbol(), "├", "{}", all_text(&buf));
    assert_eq!(buf[(159, y)].symbol(), "┤", "{}", all_text(&buf));
}

// ============================================================================
// Degradation
// ============================================================================

/// A terminal that cannot draw box glyphs gets ASCII — and the substitutes must
/// actually be there, not merely the originals absent.
#[test]
fn a_non_unicode_terminal_gets_ascii_chrome() {
    let a = app();
    let text = all_text(&draw_at(&a, 80, 24, &ascii_caps()));
    for bad in [
        '─', '│', '├', '┤', '┬', '┴', '┼', '┌', '┐', '└', '┘', '▶', '▸', '█', '▇',
    ] {
        assert!(
            !text.contains(bad),
            "Unicode {bad:?} leaked into ASCII mode:\n{text}"
        );
    }
    assert!(text.contains('+'), "ASCII corners must be drawn:\n{text}");
    assert!(text.contains('-'), "ASCII rules must be drawn");
    assert!(text.contains('|'), "ASCII verticals must be drawn");
}

// ============================================================================
// The state machine
// ============================================================================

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

/// `k` at the top must not underflow. A panic here happens inside a raw-mode
/// alternate screen, where the message is wiped before it can be read.
#[test]
fn the_cursor_clamps_at_both_ends_without_underflowing() {
    let mut a = app();
    a.observe(&all_panels(), false);
    a.on_key(key(KeyCode::Char('1')));
    assert_eq!(a.cursor_of(PanelId::Tasks), 0);
    a.on_key(key(KeyCode::Char('k')));
    assert_eq!(a.cursor_of(PanelId::Tasks), 0, "k at the top is a no-op");

    for _ in 0..50 {
        a.on_key(key(KeyCode::Char('j')));
    }
    let rows = task_rows(a.dash()).len();
    assert_eq!(
        a.cursor_of(PanelId::Tasks),
        rows.saturating_sub(1),
        "j clamps to the last row"
    );
    a.on_key(key(KeyCode::Char('g')));
    assert_eq!(a.cursor_of(PanelId::Tasks), 0);
    a.on_key(key(KeyCode::Char('G')));
    assert_eq!(a.cursor_of(PanelId::Tasks), rows.saturating_sub(1));
}

/// D312: the rows carry no gauge — `list` keeps it, a screen with a cursor
/// spends the cells on the title — and the selected row's context line says
/// its urgency in `list`'s own one-decimal figure.
#[test]
fn the_rows_skip_the_gauge_and_the_selection_says_its_urgency() {
    let a = app();
    let (w, h) = (160, 44);
    let buf = draw_at(&a, w, h, &caps());
    let screen = a.screen(w, h).unwrap();
    let r = interior(screen.placement(PanelId::Tasks).expect("TASKS placed"));
    let body = cell_text(&buf, r.x, r.y, r.width, r.height);
    assert!(
        !body.chars().any(|c| matches!(c, '▁' | '▂' | '▃' | '▄')),
        "a gauge on a task row:\n{body}"
    );
    let at = body
        .lines()
        .position(|l| l.contains("another"))
        .unwrap_or_else(|| panic!("no row for the 5.0 task:\n{body}"));
    let context = body.lines().nth(at + 1).unwrap();
    assert!(context.trim_start().starts_with("5.0"), "{context}");
}

/// Something on the screen must say WHICH row the reader is on.
///
/// Panel focus is drawn in the rule; row focus was drawn nowhere at all. `j`
/// moved an offset and the content slid past a viewport with nothing marked,
/// so "where am I" had no answer. D58 already describes a focused row — this
/// is the mechanism that paragraph assumed. The marker, not colour: `pick`
/// reserves a two-cell column on every row for exactly this reason, and a
/// cursor drawn in colour alone would vanish under `NO_COLOR`.
#[test]
fn the_cursor_marks_the_row_the_reader_is_on() {
    let mut a = app();
    a.observe(&all_panels(), false);
    a.on_key(key(KeyCode::Char('1')));
    a.on_key(key(KeyCode::Char('j')));
    a.on_key(key(KeyCode::Char('j')));

    let (w, h) = (160, 44);
    let buf = draw_at(&a, w, h, &caps());
    let screen = a.screen(w, h).unwrap();
    let p = screen
        .placement(PanelId::Tasks)
        .expect("NEXT UP has its own rectangle at 160x44");
    let r = interior(p);
    let body = cell_text(&buf, r.x, r.y, r.width, r.height);

    let marked: Vec<&str> = body
        .lines()
        .filter(|l| l.trim_start().starts_with('▸'))
        .collect();
    assert_eq!(
        marked.len(),
        1,
        "exactly one row must carry the cursor:\n{body}"
    );
    // The row it sits on has to be the row the state machine says, or the
    // marker is decoration: the row→line mapping is the thing under test.
    let id = format!("#{}", task_rows(a.dash())[2].short_id);
    assert!(
        marked[0].contains(&id),
        "two `j` from the top is row 3, {id}, but the cursor is on:\n{}",
        marked[0]
    );
}

/// The cursor counts TASKS, and DUE is where that distinction bites.
///
/// `due_body` puts its bucket names (`OVERDUE`, `TODAY`, …) and its `…N more`
/// marker in the same `Vec<Line>` as its tasks. A cursor that indexed lines
/// would stop on a heading, and `G` would end on one — a row `Enter` has
/// nothing to open (D58). Every step of `j` must land on a task, and on the
/// task in reading order, whether or not it was on screen before the press.
#[test]
fn the_due_cursor_steps_through_tasks_and_never_onto_a_bucket_name() {
    let mut a = App::new(deadline_heavy(), all_panels(), 7, true);
    a.observe(&all_panels(), false);
    a.on_key(key(KeyCode::Char('1')));

    // The order is the LIST's, not the fixture's: `j` walks the rows as drawn.
    let want: Vec<i64> = task_rows(a.dash()).iter().map(|t| t.short_id).collect();

    let (w, h) = (160, 44);
    for expected in want {
        let buf = draw_at(&a, w, h, &caps());
        let screen = a.screen(w, h).unwrap();
        let p = screen
            .placement(PanelId::Tasks)
            .expect("TASKS has its own rectangle at 160x44");
        let r = interior(p);
        let body = cell_text(&buf, r.x, r.y, r.width, r.height);
        let marked: Vec<&str> = body
            .lines()
            .filter(|l| l.trim_start().starts_with('▸'))
            .collect();
        assert_eq!(
            marked.len(),
            1,
            "task {expected}: exactly one row carries the cursor:\n{body}"
        );
        assert!(
            marked[0].contains(&format!("#{expected}")),
            "the {expected}th `j` must land on #{expected}, not on:\n{}",
            marked[0]
        );
        // A group heading is drawn, not landed on. It opens with `▍` where a
        // row opens with an id, which is the difference the cursor must
        // respect — DUE's bucket names were the original hazard and the
        // per-project headings are the same one.
        for name in ["▍", "more"] {
            assert!(
                !marked[0].contains(name),
                "the cursor landed on {name:?}, which is not a task:\n{}",
                marked[0]
            );
        }
        a.on_key(key(KeyCode::Char('j')));
    }
    // And `j` at the last task stays there rather than walking into the lines
    // below it.
    assert_eq!(a.cursor_of(PanelId::Tasks), 7, "j clamps at the last TASK");

    // Twelve lines fit at 160x44, so the loop above never made the panel
    // scroll. The map from rows to lines is only load-bearing when it does:
    // placed by row index into a list of lines, the viewport is short by one
    // line for every bucket name above the cursor.
    for row in [0usize, 3, 7] {
        let body = panels::body(
            PanelId::Tasks,
            a.dash(),
            ratatui::layout::Size::new(60, 5),
            panels::Cursor { row, shown: true },
            &theme::load("nord", None),
            &caps(),
            true,
        );
        let text = body
            .iter()
            .map(|l| l.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let marked: Vec<&str> = text
            .lines()
            .filter(|l| l.trim_start().starts_with('▸'))
            .collect();
        assert_eq!(
            marked.len(),
            1,
            "row {row} is not on a scrolling panel at all:\n{text}"
        );
        let want = task_rows(a.dash())[row].short_id;
        assert!(
            marked[0].contains(&format!("#{want}")),
            "row {row} is task #{want}, but the cursor is on:\n{}",
            marked[0]
        );
    }
}

/// Every panel the cursor can enter draws it — not just the one that was built
/// first.
///
/// `model::row_count` decides which panels have a cursor at all, and a panel
/// counted there but drawing no marker is the drift this repo organises itself
/// against: the keys work, the state moves, and the screen says nothing. The
/// digits are the ones `KEYS` documents, so the test also fails if a panel
/// stops being reachable.
#[test]
fn every_panel_with_a_cursor_draws_it() {
    let (w, h) = (160, 44);
    for (digit, id) in [('1', PanelId::Tasks), ('2', PanelId::Projects)] {
        let mut a = app();
        a.observe(&all_panels(), false);
        a.on_key(key(KeyCode::Char(digit)));
        assert!(
            model::row_count(a.dash(), id) > 0,
            "{id:?}: the fixture must give this panel a row to sit on"
        );

        let buf = draw_at(&a, w, h, &caps());
        let screen = a.screen(w, h).unwrap();
        let p = screen
            .placement(id)
            .or_else(|| screen.placement(PanelId::Slot))
            .unwrap_or_else(|| panic!("{id:?} is drawn nowhere at {w}x{h}"));
        let r = interior(p);
        let body = cell_text(&buf, r.x, r.y, r.width, r.height);
        let marked = body
            .lines()
            .filter(|l| l.trim_start().starts_with('▸'))
            .count();
        assert_eq!(marked, 1, "{id:?} draws no cursor:\n{body}");
    }
}

/// The viewport follows the cursor. That is the whole trade: `App` gives up
/// storing an offset, and gets it derived from a row index and a height.
///
/// A cursor below the fold with the window left where it was is worse than the
/// offset it replaced — the state moves and the screen does not.
#[test]
fn the_viewport_follows_the_cursor_to_a_row_below_the_fold() {
    let a = app();
    let d = a.dash();
    let rows = task_rows(d).len();
    assert!(rows >= 4, "the fixture must overflow a 3-row viewport");
    let last = rows - 1;

    let body = panels::body(
        PanelId::Tasks,
        d,
        ratatui::layout::Size::new(60, 3),
        panels::Cursor {
            row: last,
            shown: true,
        },
        &theme::load("nord", None),
        &caps(),
        true,
    );
    let text = body
        .iter()
        .map(|l| l.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let id = format!("#{}", task_rows(d)[last].short_id);
    assert!(
        text.contains(&id),
        "the last row, {id}, was not scrolled into view:\n{text}"
    );
    assert_eq!(
        text.lines()
            .filter(|l| l.trim_start().starts_with('▸'))
            .count(),
        1,
        "and it must carry the cursor, not merely be on screen:\n{text}"
    );
}

/// Tab must not move the text sideways.
///
/// The cursor's column is reserved on every row of every list panel, focused or
/// not. Drawn only where the glyph lands, it would reflow the panel on each `j`
/// — the `id_width` defect one column over — and drawn only on focus, every Tab
/// would shift the whole panel by two cells.
#[test]
fn an_unfocused_panel_reserves_the_cursor_column_without_drawing_it() {
    let mut a = app();
    a.observe(&all_panels(), false);
    a.on_key(key(KeyCode::Char('1')));

    let d = a.dash();
    let th = theme::load("nord", None);
    let render_one = |shown: bool| {
        panels::body(
            PanelId::Tasks,
            d,
            ratatui::layout::Size::new(60, 6),
            panels::Cursor { row: 0, shown },
            &th,
            &caps(),
            true,
        )
        .iter()
        .map(|l| l.to_string())
        .collect::<Vec<_>>()
        .join("\n")
    };
    let (away, here) = (render_one(false), render_one(true));
    assert!(
        !away.contains('▸'),
        "an unfocused panel must draw no cursor:\n{away}"
    );
    assert!(here.contains('▸'), "a focused one must:\n{here}");
    assert_eq!(
        away.lines().count(),
        here.lines().count(),
        "focus must not change how many rows a panel draws:\n{away}\n---\n{here}"
    );
    for (l, r) in away.lines().zip(here.lines()) {
        assert_eq!(
            render::width(l),
            render::width(r),
            "focus changed a row's width — the column is not reserved:\n{l}\n{r}"
        );
        // Cells, not bytes: `▸` is three bytes wide and one cell, which is the
        // whole reason the column is measured rather than counted.
        let tail = |s: &str| s.chars().skip(2).collect::<String>();
        assert_eq!(
            tail(l),
            tail(r),
            "everything after the cursor column must sit in the same place"
        );
    }
}

/// The cursor survives a terminal that cannot draw `▸`, and one that cannot
/// draw colour.
///
/// `rt_style` returns an unstyled `Style` under `NO_COLOR`, so a cursor
/// signalled by colour alone is a cursor that does not exist there — the
/// reasoning `rule_label` already records for panel focus, and the reason this
/// is a glyph.
#[test]
fn the_cursor_is_a_glyph_so_it_survives_ascii_and_no_color() {
    let a = app();
    let d = a.dash();
    let body = panels::body(
        PanelId::Tasks,
        d,
        ratatui::layout::Size::new(60, 6),
        panels::Cursor {
            row: 1,
            shown: true,
        },
        &theme::load("nord", None),
        &ascii_caps(),
        true,
    );
    let text = body
        .iter()
        .map(|l| l.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let marked: Vec<&str> = text
        .lines()
        .filter(|l| l.trim_start().starts_with('>'))
        .collect();
    assert_eq!(marked.len(), 1, "no ASCII cursor on any row:\n{text}");
    assert!(
        !text.contains('▸'),
        "and no Unicode glyph on a terminal that cannot draw one:\n{text}"
    );
    assert!(
        marked[0].contains(&format!("#{}", task_rows(d)[1].short_id)),
        "the ASCII cursor is on the wrong row:\n{}",
        marked[0]
    );
}

/// A cursor is a claim about a list, and the list changes under it.
///
/// `replace` swaps the whole `Dashboard` on every auto-refresh tick. A task
/// completed in another terminal shortens a panel, and a stored index past the
/// new end would point at a row nobody has.
#[test]
fn the_cursor_is_clamped_to_data_that_shrank_under_it() {
    let mut a = App::new(deadline_heavy(), all_panels(), 7, true);
    a.observe(&all_panels(), false);
    a.on_key(key(KeyCode::Char('1')));
    a.on_key(key(KeyCode::Char('G')));
    assert_eq!(a.cursor_of(PanelId::Tasks), 7, "G ends on the last task");

    a.replace(dash());
    let rows = model::row_count(a.dash(), PanelId::Tasks);
    assert!(rows > 0 && rows < 8, "the second fixture must be shorter");
    assert_eq!(
        a.cursor_of(PanelId::Tasks),
        rows - 1,
        "the cursor must come back inside the list it now points into"
    );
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

#[test]
fn the_intents_the_loop_has_to_act_on_are_returned_not_swallowed() {
    let mut a = app();
    // `Now` has no natural scope, so both intents carry an empty filter.
    assert_eq!(
        a.on_key(key(KeyCode::Char('p'))),
        Some(Action::Pick(vec![]))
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
        a.on_key(key(KeyCode::Char('p'))),
        Some(Action::Pick(vec!["project:\"work\"".to_string()])),
        "p from PROJECTS must scope to the row under the cursor"
    );
}

/// Cursor and focus survive a refresh; a screen that jumped to the top on every
/// interval would be unreadable with auto-refresh on.
#[test]
fn a_refresh_keeps_focus_and_cursor() {
    let mut a = app();
    a.observe(&all_panels(), false);
    a.on_key(key(KeyCode::Char('1')));
    a.on_key(key(KeyCode::Char('j')));
    let (f, s) = (a.focus(), a.cursor_of(PanelId::Tasks));
    a.replace(dash());
    assert_eq!(a.focus(), f);
    assert_eq!(a.cursor_of(PanelId::Tasks), s);
}

/// #228.9: a refresh must keep the cursor ON THE SAME TASK, not merely at the
/// same row INDEX. The observed defect: focus panel 2 (NEXT UP), move the
/// cursor down to the third row, then have a task ABOVE it (in urgency order)
/// complete elsewhere — the whole list shifts up one and the cursor, keyed
/// only on its index, silently lands on the row that used to be one below it.
#[test]
fn a_refresh_keeps_the_cursor_on_the_same_task_not_the_same_row_index() {
    let build_with = |ids: &[i64]| {
        let tasks: Vec<serde_json::Value> = ids
            .iter()
            .map(|&id| {
                json!({
                    "_rev": 1, "active_since": null, "blocked": false, "completed": null,
                    "created": "2026-08-01T09:00:00Z", "due": null, "estimate": null,
                    "id": format!("019fd213-0000-7000-8000-{id:012}"),
                    "modified": "2026-08-01T09:00:00Z", "priority": "M", "project": "work",
                    "recurrence": null, "remind": null, "scheduled": null, "short_id": id,
                    "status": "pending", "tags": [], "title": format!("task {id}"),
                    "tracked": "PT0S", "urgency": (100 - id) as f64, "wait": null
                })
            })
            .collect();
        model::build(
            Sources {
                tasks: &json!({ "count": tasks.len(), "tasks": tasks }),
                summary: &json!({ "groups": [] }),
                projects: &json!({ "count": 0, "projects": [] }),
                events: &json!({ "count": 0, "events": [] }),
                event_limit: 100,
                days: 7,
            },
            "2026-08-05T12:00:00Z".parse().unwrap(),
            date(2026, 8, 5),
        )
    };

    // Urgency = 100 - id, so ascending ids sort into NEXT UP in that order:
    // #1, #2, #3, #4, #5. The cursor lands on #3, at index 2.
    let mut a = App::new(build_with(&[1, 2, 3, 4, 5]), all_panels(), 7, true);
    a.observe(&all_panels(), false);
    a.on_key(key(KeyCode::Char('1'))); // focus TASKS
    a.on_key(key(KeyCode::Char('j')));
    a.on_key(key(KeyCode::Char('j')));
    assert_eq!(
        model::row_at(a.dash(), PanelId::Tasks, a.cursor_of(PanelId::Tasks)).map(|t| t.short_id),
        Some(3),
        "the cursor must start on #3"
    );

    // #1 completes elsewhere (drops out of NEXT UP entirely): the remaining
    // rows shift up one, so the OLD index 2 now names #4, not #3.
    a.replace(build_with(&[2, 3, 4, 5]));
    let after =
        model::row_at(a.dash(), PanelId::Tasks, a.cursor_of(PanelId::Tasks)).map(|t| t.short_id);
    assert_eq!(
        after,
        Some(3),
        "the cursor must follow #3 to its new index, not silently retarget \
         to whatever row now sits at the old index: got {after:?}"
    );
}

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

/// Relative dates are measured against the model's own `today`, not against a
/// default `Date`.
///
/// This caught a real bug rather than confirming a design: the DUE body built
/// its own `jiff::civil::Date::default()` — 1970 — so every deadline rendered
/// as roughly `+20670d`. Nothing else noticed, because no other assertion looked
/// at the when-cell's TEXT. A date the renderer invents is also a date that can
/// disagree with the buckets it is drawing when a redraw straddles midnight.
#[test]
fn the_due_panel_measures_against_the_models_today() {
    let mut a = app();
    a.observe(&all_panels(), false);
    // The overdue task is the third row; selected, its context line names
    // the date its edge sums up as `! overdue` (D312).
    a.on_key(key(KeyCode::Char('j')));
    a.on_key(key(KeyCode::Char('j')));
    let text = all_text(&draw_at(&a, 96, 28, &caps()));
    // The fixture's overdue task is due 2026-07-01 against a `today` of
    // 2026-08-05: 35 days ago.
    // `35d ago`, the house style's spelling (D117 rule 3), not `-35d`.
    assert!(
        text.contains("due 35d ago"),
        "the overdue task must read as 35 days late:\n{text}"
    );
    assert!(
        !text.contains("-20000d") && !text.contains("+20000d"),
        "a default (1970) date leaked into the when-cell:\n{text}"
    );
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
    let want = task_rows(a.dash())[1].short_id;
    assert_eq!(
        a.on_key(key(KeyCode::Enter)),
        Some(Action::Detail(want)),
        "enter must name the row the cursor is on, not the panel's first"
    );
}

/// `row_at` walks the groups in the order `tasks_body` draws them, and refuses
/// where a row is not a task.
///
/// One map, resolved here and drawn there. A second walk that agreed today is
/// the shape that opens the wrong task the first time a group empties — which
/// is the same hazard DUE's buckets had, one fold later.
#[test]
fn row_at_resolves_a_row_to_the_task_the_reader_can_see() {
    let d = deadline_heavy();
    let want: Vec<i64> = task_rows(&d).iter().map(|t| t.short_id).collect();
    for (idx, expect) in want.iter().enumerate() {
        assert_eq!(
            model::row_at(&d, PanelId::Tasks, idx).map(|t| t.short_id),
            Some(*expect),
            "row {idx} is not #{expect}"
        );
    }
    assert!(
        model::row_at(&d, PanelId::Tasks, 8).is_none(),
        "past the last task there is nothing to open"
    );
    assert!(
        model::row_at(&d, PanelId::Projects, 0).is_none(),
        "a PROJECTS row is a project — opening one is a different decision"
    );
    assert!(
        model::row_at(&d, PanelId::Burndown, 0).is_none(),
        "BURNDOWN has no rows at all"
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
    let id = task_rows(a.dash())[running].short_id;
    assert_eq!(
        a.on_key(key(KeyCode::Enter)),
        Some(Action::Detail(id)),
        "Enter on the running row must open its detail"
    );
}

/// `task.get` brings strings the dashboard has never held before, and every one
/// of them is sanitised where it is constructed (D19).
///
/// Annotation bodies and tag names come back from this call and from no other,
/// so `Task::from_json`'s existing care buys them nothing. A ratatui cell is
/// written to the terminal verbatim: an unsanitised body is a title-rewrite and
/// a cleared screen, the exact defect D19 was raised for on `report --html`.
#[test]
fn the_detail_card_sanitises_every_string_task_get_adds() {
    let hostile = "\u{1b}]0;pwned\u{7}gone\u{1b}[2J";
    let card = model::TaskDetail::from_json(&json!({
        "short_id": 42, "id": "019fd213-0000-7000-8000-000000000042",
        "title": format!("title{hostile}"), "project": format!("proj{hostile}"),
        "status": "pending", "priority": "H", "urgency": 3.5, "blocked": true,
        "created": "2026-08-01T09:00:00Z", "modified": "2026-08-01T09:00:00Z",
        "due": null, "scheduled": null, "wait": null, "remind": null,
        "estimate": "PT2H", "tracked": "PT1H", "recurrence": null,
        "completed": null, "active_since": null, "_rev": 1,
        "depends_on": [7, 9],
        "tags": [format!("tag{hostile}")],
        "annotations": [{
            "created": "2026-08-02T09:00:00Z",
            "body": format!("note{hostile}")
        }],
    }))
    .expect("a full task.get payload must parse");

    let every: String = std::iter::once(card.title().to_string())
        .chain(card.project().map(str::to_string))
        .chain(card.tags().iter().cloned())
        .chain(card.annotations().iter().map(|a| a.body.clone()))
        .collect();
    assert!(
        !every.contains('\u{1b}') && !every.contains('\u{7}'),
        "a control byte survived into a card the terminal draws verbatim: {every:?}"
    );
    assert!(
        every.contains("gone"),
        "sanitising must strip the control bytes, not the text: {every:?}"
    );
    assert_eq!(
        card.depends_on(),
        [7, 9],
        "depends_on is what BLOCKED needs"
    );
}

/// A `task.get` payload for the fixture's blocked task, waiting on two others.
fn blocked_card() -> model::TaskDetail {
    model::TaskDetail::from_json(&json!({
        "short_id": 2, "id": "019fd213-0000-7000-8000-000000000002",
        "title": "the blocked one", "project": "work",
        "status": "pending", "priority": "M", "urgency": 2.0, "blocked": true,
        "created": "2026-08-01T09:00:00Z", "modified": "2026-08-01T09:00:00Z",
        "due": null, "scheduled": null, "wait": null,
        "estimate": "PT2H", "tracked": "PT0S", "recurrence": null,
        "completed": null, "active_since": null,
        "depends_on": [1, 3],
        "unmet_blockers": [
            { "short_id": 1, "title": "the first blocker" },
            { "short_id": 3, "title": "the second blocker" },
        ],
        "tags": ["api"],
        "annotations": [{ "created": "2026-08-02T09:00:00Z", "body": "waiting on the API freeze" }],
    }))
    .expect("the fixture payload must parse")
}

/// BLOCKED can finally answer "why".
///
/// `depends_on` lives on `task.get` alone, so until this overlay the panel
/// could name forty blocked tasks and no cause for any of them. That is what
/// makes it worth a panel.
#[test]
fn the_detail_overlay_answers_why_a_task_is_blocked() {
    let mut a = app();
    a.observe(&all_panels(), false);
    a.on_key(key(KeyCode::Char('1')));
    a.show_detail(blocked_card());

    let text = all_text(&draw_at(&a, 120, 32, &caps()));
    let cause = text
        .lines()
        .find(|l| l.contains("blocked by"))
        .unwrap_or_else(|| panic!("the overlay never says what blocks it:\n{text}"));
    assert!(
        cause.contains("#1") && cause.contains("#3"),
        "both blockers must be named on that line, got {cause:?}"
    );
    for probe in ["#2", "the blocked one", "work", "api", "the API freeze"] {
        assert!(
            text.contains(probe),
            "{probe:?} is missing from the card:\n{text}"
        );
    }
    // #228.11 / D302: how the card closes is on the strip, from the card's
    // own key table, not a line inside the card.
    let bottom = text.lines().last().unwrap_or_default();
    assert!(
        bottom.contains("esc back"),
        "the strip must say how the card actually closes, got {bottom:?}:\n{text}"
    );
}

/// #89 / D145: `blocked` is exactly `unmet_blockers` non-empty, and the
/// overlay must agree — `depends_on` alone keeps every edge a task ever had,
/// done blockers included, so it can never be the source for a red "blocked
/// by" line.
#[test]
fn a_done_task_with_a_satisfied_edge_shows_no_blocked_by() {
    let card = model::TaskDetail::from_json(&json!({
        "short_id": 2, "id": "019fd213-0000-7000-8000-000000000002",
        "title": "the done one", "project": "work",
        "status": "done", "priority": "M", "urgency": 2.0, "blocked": false,
        "created": "2026-08-01T09:00:00Z", "modified": "2026-08-01T09:00:00Z",
        "due": null, "scheduled": null, "wait": null,
        "estimate": "PT2H", "tracked": "PT0S", "recurrence": null,
        "completed": "2026-08-03T09:00:00Z", "active_since": null,
        "depends_on": [1],
        "unmet_blockers": [],
        "tags": [],
        "annotations": [],
    }))
    .expect("the fixture payload must parse");

    let mut a = app();
    a.observe(&all_panels(), false);
    a.show_detail(card);
    let text = all_text(&draw_at(&a, 120, 32, &caps()));
    assert!(
        !text.contains("blocked by"),
        "a done task must not be shown as blocked, even with a recorded edge:\n{text}"
    );
}

/// #89 / D145: an open task whose sole blocker already finished is not
/// blocked either — `blocked` says so, and `unmet_blockers` is empty even
/// though `depends_on` still names the edge.
#[test]
fn an_open_task_whose_blocker_is_done_shows_no_blocked_by() {
    let card = model::TaskDetail::from_json(&json!({
        "short_id": 2, "id": "019fd213-0000-7000-8000-000000000002",
        "title": "waiting on nothing now", "project": "work",
        "status": "pending", "priority": "M", "urgency": 2.0, "blocked": false,
        "created": "2026-08-01T09:00:00Z", "modified": "2026-08-01T09:00:00Z",
        "due": null, "scheduled": null, "wait": null,
        "estimate": "PT2H", "tracked": "PT0S", "recurrence": null,
        "completed": null, "active_since": null,
        "depends_on": [1],
        "unmet_blockers": [],
        "tags": [],
        "annotations": [],
    }))
    .expect("the fixture payload must parse");

    let mut a = app();
    a.observe(&all_panels(), false);
    a.show_detail(card);
    let text = all_text(&draw_at(&a, 120, 32, &caps()));
    assert!(
        !text.contains("blocked by"),
        "a satisfied edge must not read as blocked:\n{text}"
    );
}

/// #89 / D145: the counter-case — an open blocker still must print the red
/// line, so the fix above cannot have been to just stop drawing it.
#[test]
fn an_open_task_with_an_open_blocker_still_shows_blocked_by() {
    let card = model::TaskDetail::from_json(&json!({
        "short_id": 2, "id": "019fd213-0000-7000-8000-000000000002",
        "title": "still waiting", "project": "work",
        "status": "pending", "priority": "M", "urgency": 2.0, "blocked": true,
        "created": "2026-08-01T09:00:00Z", "modified": "2026-08-01T09:00:00Z",
        "due": null, "scheduled": null, "wait": null,
        "estimate": "PT2H", "tracked": "PT0S", "recurrence": null,
        "completed": null, "active_since": null,
        "depends_on": [1],
        "unmet_blockers": [{ "short_id": 1, "title": "the open blocker" }],
        "tags": [],
        "annotations": [],
    }))
    .expect("the fixture payload must parse");

    let mut a = app();
    a.observe(&all_panels(), false);
    a.show_detail(card);
    let text = all_text(&draw_at(&a, 120, 32, &caps()));
    let cause = text
        .lines()
        .find(|l| l.contains("blocked by"))
        .unwrap_or_else(|| panic!("an open blocker must still be named:\n{text}"));
    assert!(
        cause.contains("#1"),
        "the blocker id must be named, got {cause:?}"
    );
}

/// #228.11: an annotation longer than the frame used to be cut with `…`,
/// which is exactly where the answer to "why is this blocked" tended to live
/// (the audit's own repro: a 7-annotation task where every one was cut at 78
/// columns). It must wrap onto more lines instead, in full.
#[test]
fn a_long_annotation_wraps_instead_of_being_cut() {
    let long_body = "one two three four five six seven eight nine ten eleven \
                      twelve thirteen fourteen fifteen sixteen seventeen eighteen";
    let card = model::TaskDetail::from_json(&json!({
        "short_id": 9, "id": "019fd213-0000-7000-8000-000000000009",
        "title": "long note", "project": "work",
        "status": "pending", "priority": "M", "urgency": 2.0, "blocked": false,
        "created": "2026-08-01T09:00:00Z", "modified": "2026-08-01T09:00:00Z",
        "due": null, "scheduled": null, "wait": null,
        "estimate": null, "tracked": "PT0S", "recurrence": null,
        "completed": null, "active_since": null,
        "depends_on": [],
        "tags": [],
        "annotations": [{ "created": "2026-08-02T09:00:00Z", "body": long_body }],
    }))
    .expect("fixture parses");

    let mut a = app();
    a.observe(&all_panels(), false);
    a.show_detail(card);
    let text = all_text(&draw_at(&a, 120, 32, &caps()));
    assert!(
        text.contains("eighteen"),
        "the tail of a long annotation must survive, not be cut with …:\n{text}"
    );
    // Inside the card only: the panels behind it cut their own lines.
    let card_rows: Vec<&str> = text
        .lines()
        .filter(|r| r.contains("2026-08-02") || r.contains("thirteen"))
        .collect();
    assert!(
        card_rows.iter().all(|r| !r.contains('…')),
        "wrapping, not truncation, is the fix — no ellipsis should appear:\n{text}"
    );
}

/// #228.11: `j` inside the detail overlay used to close it — the same
/// slot-sharing mistake as `config edit`'s status line. It must scroll
/// instead, and only esc/`q`/ctrl-c may close it.
#[test]
fn j_and_k_scroll_the_detail_overlay_instead_of_closing_it() {
    let mut a = app();
    a.observe(&all_panels(), false);
    a.show_detail(blocked_card());
    assert_eq!(a.detail_scroll(), 0);

    a.on_key(key(KeyCode::Char('j')));
    assert!(a.detail_open(), "j must not close the overlay");
    assert_eq!(a.detail_scroll(), 1, "j must scroll it down");

    a.on_key(key(KeyCode::Char('k')));
    assert_eq!(a.detail_scroll(), 0, "k must scroll it back up");

    // A floor, not a panic: k at 0 must not underflow.
    a.on_key(key(KeyCode::Char('k')));
    assert_eq!(a.detail_scroll(), 0);

    assert_eq!(a.on_key(key(KeyCode::Esc)), None);
    assert!(!a.detail_open(), "esc must still close it");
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

/// Scrolling stops when the last row is on screen, not at `len - 1`.
///
/// Found by driving the binary, not by a test: with two tasks in a panel with
/// room for four, one `j` pushed the top row off and left a blank line, and `G`
/// parked the final row alone at the top of an empty rect. The bound belongs to
/// the VIEWPORT, so it is clamped where the rows are drawn — `App` is never
/// told the terminal's height.
#[test]
fn a_panel_whose_rows_all_fit_does_not_scroll() {
    let a = app();
    let d = a.dash();
    let rows = task_rows(d).len();
    assert!(rows >= 2, "the fixture must have rows to scroll");

    // A viewport with room to spare: every row is drawn from index 0 wherever
    // the cursor is.
    let tall = panels::body(
        PanelId::Tasks,
        d,
        ratatui::layout::Size::new(60, rows as u16 + 3),
        panels::Cursor {
            row: 99,
            shown: false,
        },
        &theme::load("nord", None),
        &caps(),
        true,
    );
    let text = tall
        .iter()
        .map(|l| l.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    for t in task_rows(d) {
        assert!(
            text.contains(&format!("#{}", t.short_id)),
            "#{} scrolled out of a panel it fits in:\n{text}",
            t.short_id
        );
    }
}

/// A panel that IS scrolling still shows a full screenful at the bottom.
#[test]
fn scrolling_to_the_end_leaves_no_blank_rows() {
    let a = app();
    let d = a.dash();
    let rows = task_rows(d).len();
    assert!(rows >= 4, "the fixture must overflow a small viewport");

    let visible = 3u16;
    let body = panels::body(
        PanelId::Tasks,
        d,
        ratatui::layout::Size::new(60, visible),
        panels::Cursor {
            row: 999,
            shown: false,
        },
        &theme::load("nord", None),
        &caps(),
        true,
    );
    let drawn = body
        .iter()
        .filter(|l| !l.to_string().trim().is_empty())
        .count();
    assert_eq!(
        drawn, visible as usize,
        "scrolled to the end, the panel must still fill its {visible} rows, drew {drawn}"
    );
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

/// While a card is open the strip names the card's keys, not the
/// dashboard's: `p` or `s` would do nothing there.
#[test]
fn the_card_replaces_the_dashboard_keys_on_the_strip() {
    let mut a = app();
    a.observe(&all_panels(), false);
    let strip = |a: &App| {
        let text = all_text(&draw_at(a, 100, 30, &caps()));
        text.lines().last().unwrap().to_string()
    };
    let before = strip(&a);
    assert!(before.contains("p pick"), "{before}");
    a.show_detail(blocked_card());
    let open = strip(&a);
    assert!(
        open.contains("j/k scroll") && open.contains("esc back") && open.contains("? keys"),
        "{open}"
    );
    assert!(
        !open.contains("p pick") && !open.contains("auto-refresh"),
        "{open}"
    );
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

/// A one-row panel shows a task, never just the count of the tasks it is not
/// showing.
///
/// Found by driving the binary: at 80x24 BLOCKED and RECENT each got one body
/// row, spent it on `…3 more` / `…31 more`, and showed no task at ANY scroll
/// position — a panel that had become a counter for its own emptiness.
#[test]
fn a_single_row_panel_spends_its_row_on_data() {
    let a = app();
    let d = a.dash();
    assert!(task_rows(d).len() > 1, "the fixture must overflow one row");

    for scroll in [0, 1, 99] {
        let body = panels::body(
            PanelId::Tasks,
            d,
            ratatui::layout::Size::new(60, 1),
            panels::Cursor {
                row: scroll,
                shown: false,
            },
            &theme::load("nord", None),
            &caps(),
            true,
        );
        let text = body
            .iter()
            .map(|l| l.to_string())
            .collect::<Vec<_>>()
            .join("");
        assert!(
            text.contains('#'),
            "scroll {scroll}: one row must carry a task, got {text:?}"
        );
        assert!(
            !text.trim_start().starts_with('…'),
            "scroll {scroll}: the only row must not be the overflow marker: {text:?}"
        );
    }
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

/// An empty panel prints a sentence. A blank body reads as a hung screen.
#[test]
fn an_empty_panel_says_so_rather_than_drawing_nothing() {
    let empty = model::build(
        Sources {
            tasks: &json!({ "count": 0, "tasks": [] }),
            summary: &json!({ "groups": [] }),
            projects: &json!({ "count": 0, "projects": [] }),
            events: &json!({ "count": 0, "events": [] }),
            event_limit: 100,
            days: 7,
        },
        "2026-08-05T12:00:00Z".parse().unwrap(),
        date(2026, 8, 5),
    );
    let a = App::new(empty, all_panels(), 7, true);
    let text = all_text(&draw_at(&a, 96, 28, &caps()));
    // One list, one sentence. The five panels this replaced each had their own
    // ("no timer running", "nothing actionable", "nothing is blocked"), which
    // on an empty store filled the screen with three ways of saying the same
    // thing.
    assert!(
        text.contains("nothing open"),
        "TASKS must say it is empty:\n{text}"
    );
    assert!(
        text.contains("no projects yet"),
        "PROJECTS must say it is empty:\n{text}"
    );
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

/// `G` reaches the actual bottom of a panel whose body has more lines than it
/// has tasks.
///
/// DUE spends a row on each non-empty bucket name, so four tasks are seven
/// lines. The scroll ceiling counted the TASKS, so `G` stopped three lines
/// short and left the panel reading `…3 more` — the help promises "jump to the
/// bottom" and this was a jump to somewhere near it. Every other list panel has
/// one line per row and hid the mismatch.
#[test]
fn jumping_to_the_bottom_reaches_it_on_a_panel_with_section_headers() {
    let (w, h) = (80u16, 24u16);
    // Its own fixture: the shared one has a single deadline, so DUE fits in
    // whatever it is given and the scroll ceiling never matters. Eight tasks
    // across all four buckets is twelve body lines against the two or three
    // rows this size affords.
    let mut a = App::new(deadline_heavy(), all_panels(), 7, true);
    let screen = a.screen(w, h).unwrap();
    let placed: Vec<PanelId> = screen.panels.iter().map(|p| p.id).collect();
    a.observe(&placed, screen.has_slot());

    // The fixture must actually have more body lines than tasks, or this
    // proves nothing about the mismatch. DUE's bucket names were the original
    // cause; the list's per-project group headings are the same hazard, which
    // is why this test survived the fold that removed DUE.
    let lines = model::demand(a.dash(), PanelId::Tasks, false);
    let tasks = a.dash().tasks.total;
    assert!(
        lines as usize > tasks,
        "TASKS must have group headings for this test to mean anything: \
         {lines} lines for {tasks} tasks"
    );

    a.on_key(key(KeyCode::Char('1')));
    assert_eq!(a.focus(), PanelId::Tasks);
    a.on_key(key(KeyCode::Char('G')));

    // Read the panel's OWN rectangle, not the screen: a whole-buffer search
    // can find a title drawn somewhere else entirely, which is how this
    // assertion first passed against a scroll that stopped four lines short.
    let laid_out = a.screen(w, h).unwrap();
    let tasks_panel = laid_out
        .placement(PanelId::Tasks)
        .or_else(|| laid_out.placement(PanelId::Slot))
        .expect("TASKS is placed at this size");
    let buf = draw_at(&a, w, h, &caps());
    let (bx, by, bw, bh) = tasks_panel.body();
    let panel = cell_text(&buf, bx, by, bw, bh);

    let binding = task_rows(a.dash());
    let last = binding.last().expect("the fixture has rows");
    assert!(
        panel.contains(last.title()),
        "G must reach the last row ({}) inside the panel itself:\n{panel}",
        last.title()
    );
    assert!(
        !panel.contains("more"),
        "and at the bottom nothing may still be hidden below:\n{panel}"
    );
}

/// The PROJECTS panel measures the summary beside a name in cells, not bytes.
///
/// The summary was built around `·` (U+00B7: two bytes, one cell), and the
/// room left for the name was counted in bytes, so every separator over-counted
/// by one and the name was cut shorter than the space it had. It never
/// overflowed, which is why nothing caught it: the panel quietly dropped the
/// last characters of a name that fitted. The separators are gone (D318); the
/// `…` a cut name ends in is three bytes and one cell, and holds the rule.
///
/// The assertion pins the RULE rather than asking whether a name fits — an
/// off-by-one in a truncation is invisible to "does it appear", and this one is
/// exactly one cell per separator.
#[test]
fn a_project_name_is_measured_against_its_summary_in_cells_not_bytes() {
    let mut d = model::build(
        Sources {
            tasks: &json!({ "count": 0, "tasks": [] }),
            summary: &json!({ "groups": [{
                "count": 9, "project": "NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN",
                "est_total": "PT4H", "tracked_total": "PT1H",
                "tokens_cache_read": 0, "tokens_cache_creation": 0,
                "tokens_in": 0, "tokens_out": 0
            }]}),
            projects: &json!({ "count": 1, "projects": [{
                "archived": false, "default": true, "description": null,
                "id": "019fd213-0001-7000-8000-000000000001",
                // Longer than any body this test draws into, so the cut LENGTH
                // is what the assertion reads rather than "did it fit".
                "name": "NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN"
            }]}),
            events: &json!({ "count": 0, "events": [] }),
            event_limit: 100,
            days: 7,
        },
        "2026-08-05T12:00:00Z".parse().unwrap(),
        date(2026, 8, 5),
    );
    assert_eq!(
        d.projects.rows.len(),
        1,
        "two rows would put a second run of Ns on screen and the count below \
         would stop meaning the truncation"
    );
    // The last column is kept for this whether it is there or not.
    d.projects.rows[0].overdue = 1;

    let mut a = App::new(d, vec![PanelId::Projects], 7, true);
    a.on_key(key(KeyCode::Char('2')));
    let (w, h) = (100u16, 24u16);
    let laid_out = a.screen(w, h).unwrap();
    // Its own rectangle where there is room, the analytics slot where there is
    // not — either way it is the rectangle PROJECTS draws into.
    let p = laid_out
        .placement(PanelId::Projects)
        .or_else(|| laid_out.placement(PanelId::Slot))
        .expect("PROJECTS is drawn, in its own rectangle or in the slot");
    assert_eq!(
        a.focus(),
        PanelId::Projects,
        "and it is the slot's occupant"
    );
    let buf = draw_at(&a, w, h, &caps());
    let (bx, by, bw, bh) = p.body();
    let panel = cell_text(&buf, bx, by, bw, bh);

    // The tail as the panel builds it, rebuilt here from the model so the
    // expected room is derived rather than copied.
    let tail = format!(
        "{} open  {}/{}  1 overdue",
        a.dash().projects.rows[0].open,
        tasqx_core::markdown::dur_compact(a.dash().projects.rows[0].tracked_secs),
        tasqx_core::markdown::dur_compact(a.dash().projects.rows[0].est_secs)
    );
    assert!(
        panel.contains(&tail),
        "the fixture no longer produces the tail this test derives ({tail:?}):\n{panel}"
    );

    // The panel's own rectangle spans the chrome columns, so the text lives
    // between them. Reading the whole row is how the first version of this
    // assertion ended up measuring the borders as content.
    let first = panel.lines().next().expect("PROJECTS drew a row");
    let inner: String = first
        .chars()
        .skip(1)
        .take(first.chars().count().saturating_sub(2))
        .collect();

    // The tell is a line that does not reach the right edge. The name is longer
    // than any room this size offers, so the row must be packed solid: star,
    // name cut to the last cell that fits, a space, then the summary flush
    // against the border. Over-counting leaves exactly that many cells empty at
    // the end — a gap no reader would read as a bug, and the name shorter than
    // it had room for.
    // The summary is the last thing on the row either way; what moves is how
    // much empty space follows it.
    assert!(
        inner.trim_end().ends_with(&tail),
        "the row does not end with the summary, so this test is reading \
         something other than the layout it means to:\n[{inner}]"
    );
    let gap = inner.len() - inner.trim_end().len();
    assert_eq!(
        gap, 1,
        "PROJECTS leaves one cell before its rule (D318), not {gap}: the summary \
         ({tail:?}) or the name was not measured in cells:\n[{inner}]"
    );
}

/// The footer row, which is the last one the dashboard draws.
fn footer_text(app: &App, w: u16, h: u16) -> String {
    let buf = draw_at(app, w, h, &caps());
    (0..w).map(|x| buf[(x, h - 1)].symbol()).collect()
}

/// A terminal wide enough leaves no binding out of the footer.
///
/// This is the guard the doc comment above `draw_help` already claimed and did
/// not have. The overlay read `KEYS` — twelve rows — while the footer built
/// from a `hints` literal of eight, so `w`, `R` and `g`/`G` were reachable only
/// through `?`: a burndown window nothing on the screen ever mentioned, and a
/// reader who never pressed `?` had no way to learn it existed (D62).
#[test]
fn the_footer_advertises_every_binding_that_fits() {
    let mut a = app();
    a.observe(&all_panels(), false);
    let text = footer_text(&a, 200, 40);
    // Derived from the table, not listed again beside it. A literal here is a
    // second list of the footer's words, which is the exact thing deleting the
    // `hints` literal was for: a hint added to `KEYS` and forgotten here would
    // leave this guard green while the footer withheld it.
    let words: Vec<&str> = KEYS
        .iter()
        .filter_map(|k| k.footer.as_ref())
        .map(|h| h.word)
        .collect();
    assert!(
        words.len() > 10,
        "the table produced almost nothing, so this proves nothing: {words:?}"
    );
    for word in words {
        assert!(
            text.contains(word),
            "the footer withholds {word:?} at 200 columns:\n{text}"
        );
    }
}

/// A footer too narrow for the whole table keeps the three a reader cannot do
/// without, and keeps them because the table ranked them — not because a
/// `Rung::Xs` arm held a second list of strings saying so.
#[test]
fn a_narrow_footer_keeps_the_three_that_matter() {
    let mut a = app();
    a.observe(&all_panels(), false);
    let text = footer_text(&a, 56, 14);
    for word in ["keys", "close", "pick"] {
        assert!(
            text.contains(word),
            "a 56-column footer dropped {word:?}:\n{text}"
        );
    }
    // And it is not simply drawing all of them anyway.
    assert!(
        !text.contains("refresh"),
        "56 columns cannot hold every hint, so this proves nothing:\n{text}"
    );
}

/// #228.10: pressing `R` used to write its confirmation into the SAME slot
/// the key legend draws in, so the legend — the only always-visible
/// discoverability the screen has — never returned once the reader had used
/// the toggle at all, because nothing else ever cleared it. The state now
/// lives in its own always-drawn corner, so the legend is never displaced by
/// it, and the state is visible again on the very next frame, not just for
/// the one keypress that changed it.
#[test]
fn toggling_auto_refresh_leaves_the_legend_intact_and_the_state_visible() {
    let mut a = app();
    a.observe(&all_panels(), false);
    assert!(a.auto_refresh(), "the fixture starts with auto-refresh on");

    a.on_key(key(KeyCode::Char('R')));
    assert!(!a.auto_refresh(), "R must toggle the flag");
    assert!(
        a.status_line().is_empty(),
        "R must not write into the transient status slot: {:?}",
        a.status_line()
    );

    let text = footer_text(&a, 200, 40);
    for word in ["keys", "close", "pick"] {
        assert!(
            text.contains(word),
            "the legend must survive toggling auto-refresh, missing {word:?}:\n{text}"
        );
    }
    // The state sits on the list's rule (D313), not in the legend.
    let screen = all_text(&draw_at(&a, 200, 40, &caps()));
    assert!(
        screen.contains("auto-refresh off"),
        "the current state must be visible on the very next frame:\n{screen}"
    );

    // And it stays visible with no further keypress at all — the bug was
    // exactly this: nothing else ever ran to bring the legend back.
    let text = footer_text(&a, 200, 40);
    let screen = all_text(&draw_at(&a, 200, 40, &caps()));
    assert!(screen.contains("auto-refresh off"), "{screen}");
    for word in ["keys", "close", "pick"] {
        assert!(
            text.contains(word),
            "missing {word:?} on a later frame:\n{text}"
        );
    }
}

/// Two hints at the same rank make "which survives a narrow footer" a question
/// the table cannot answer, so the order would fall to `sort_by_key`'s
/// stability rather than to a decision anybody made.
#[test]
fn every_footer_hint_has_a_rank_of_its_own() {
    let mut ranks: Vec<u8> = KEYS
        .iter()
        .filter_map(|k| k.footer.as_ref())
        .map(|h| h.rank)
        .collect();
    let total = ranks.len();
    ranks.sort_unstable();
    ranks.dedup();
    assert_eq!(
        ranks.len(),
        total,
        "two footer hints share a rank: {ranks:?}"
    );
}

/// #200/D62: the header must not set a project name beside counts that are
/// store-wide. `tasqx work · 5 open` on a store with more than one project
/// reads as a claim about `work` when `open` sums every project's tasks — and
/// the PROJECTS panel, built from the same snapshot, gives `work` a different
/// number of open tasks than the header's whole-store total.
#[test]
fn the_header_does_not_pair_a_project_name_with_store_wide_counts() {
    let a = app();
    let text = all_text(&draw_at(&a, 120, 40, &caps()));
    let header = text
        .lines()
        .next()
        .expect("the header is the buffer's first row");
    assert!(
        !header.contains("work"),
        "the header must not name the default project beside store-wide counts:\n{header}"
    );
    assert!(
        header.contains("open"),
        "the header must still show the open count:\n{header}"
    );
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

/// A resize below the layout floor must not blank the frame (#201). The
/// initial `dashboard_refusal` only guards the FIRST frame; a SIGWINCH after
/// the alternate screen is already entered lands here instead, and an empty
/// frame with the keyboard still live reads as a hang rather than a small
/// window.
#[test]
fn a_frame_under_the_floor_draws_a_message_instead_of_blanking() {
    let a = app();
    let text = all_text(&draw_at(&a, 40, 10, &caps()));
    assert!(
        text.contains("40x10"),
        "the message must name the terminal's actual size:\n{text}"
    );
    assert!(
        text.contains("56x14"),
        "the message must name the floor the terminal fell under:\n{text}"
    );
    assert!(
        !text.trim().is_empty(),
        "the frame must not be entirely blank"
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

/// D238: the header counts what waits in triage, apart from the open work it
/// is not yet part of the ranking of.
#[test]
fn the_header_counts_the_proposals_in_triage() {
    let mut d = dash();
    let base = d.status.triage;
    assert_eq!(base, 0, "the fixture holds no proposal");
    let row = |id: i64, status: &str| {
        json!({
            "_rev": 1, "active_since": null, "blocked": false, "completed": null,
            "created": "2026-08-01T09:00:00Z", "due": null, "estimate": null,
            "id": format!("019fd213-0000-7000-8000-{id:012}"),
            "modified": "2026-08-01T09:00:00Z", "priority": null, "project": "work",
            "recurrence": null, "remind": null, "scheduled": null, "short_id": id,
            "status": status, "tags": [], "title": "a proposal", "tracked": "PT0S",
            "urgency": 0.0, "wait": null
        })
    };
    let mut blocked_proposal = row(1, "triage");
    blocked_proposal["blocked"] = json!(true);
    d = model::build(
        Sources {
            tasks: &json!({ "count": 2, "tasks": [blocked_proposal, row(2, "pending")] }),
            summary: &json!({ "groups": [] }),
            projects: &json!({ "count": 0, "projects": [] }),
            events: &json!({ "count": 0, "events": [] }),
            event_limit: 100,
            days: 7,
        },
        "2026-08-05T12:00:00Z".parse().unwrap(),
        date(2026, 8, 5),
    );
    assert_eq!(d.status.triage, 1);
    assert_eq!(
        d.status.blocked, 0,
        "a blocked proposal counts under triage only"
    );
    let th = theme::load("nord", None);
    let text: String = panels::status_line(&d, 200, &th, &caps())
        .iter()
        .map(|s| s.content.to_string())
        .collect();
    assert!(text.contains("1 triage"), "{text}");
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

/// D302: the card's table, which the strip shows while a card is open,
/// agrees with what the card answers, both ways.
#[test]
fn the_card_s_key_table_and_its_handler_agree() {
    let make = || {
        let mut a = app();
        a.show_detail(blocked_card());
        a.on_key(key(KeyCode::Char('j')));
        a
    };
    let state = |a: &App| (a.detail_open(), a.detail_scroll, a.help_open());
    crate::tui::testing::assert_table_agrees(
        "card",
        DETAIL_KEYS,
        crate::tui::testing::Input::Keys,
        &|ev| {
            let mut a = make();
            let before = state(&a);
            let action = a.on_key(ev);
            action.is_some() || state(&a) != before
        },
    );
}

/// D302: the card leaves the bottom row to the key strip. A card whose
/// annotations ran past the window used to draw over it, hiding `? keys` and
/// `esc back`, and a short one carried its own `esc/q` line beside the strip's.
#[test]
fn a_tall_card_leaves_the_key_strip_on_the_bottom_row() {
    let notes: Vec<_> = (0..30)
        .map(|i| json!({ "created": "2026-08-02T09:00:00Z", "body": format!("note number {i}") }))
        .collect();
    let tall = model::TaskDetail::from_json(&json!({
        "short_id": 9, "id": "019fd213-0000-7000-8000-000000000009",
        "title": "many notes", "project": "work",
        "status": "pending", "priority": "M", "urgency": 2.0, "blocked": false,
        "created": "2026-08-01T09:00:00Z", "modified": "2026-08-01T09:00:00Z",
        "due": null, "scheduled": null, "wait": null,
        "estimate": null, "tracked": "PT0S", "recurrence": null,
        "completed": null, "active_since": null,
        "depends_on": [], "tags": [], "annotations": notes,
    }))
    .expect("fixture parses");
    // Scrolling stops at the last line the window can show: one `k` from
    // there moves the card at once, however many `j`s came first.
    {
        let mut a = app();
        a.observe(&all_panels(), false);
        a.show_detail(tall.clone());
        draw_at(&a, 60, 20, &caps());
        for _ in 0..40 {
            a.on_key(key(KeyCode::Char('j')));
        }
        let floor = all_text(&draw_at(&a, 60, 20, &caps()));
        a.on_key(key(KeyCode::Char('k')));
        let up = all_text(&draw_at(&a, 60, 20, &caps()));
        assert_ne!(floor, up, "one k from the bottom must move the card");
    }
    for card in [tall, blocked_card()] {
        let mut a = app();
        a.observe(&all_panels(), false);
        a.show_detail(card);
        for scrolls in [0, 40] {
            for _ in 0..scrolls {
                a.on_key(key(KeyCode::Char('j')));
            }
            let text = all_text(&draw_at(&a, 60, 20, &caps()));
            let bottom = text.lines().last().unwrap_or_default();
            assert!(
                bottom.contains("? keys") && bottom.contains("esc back"),
                "the bottom row must stay the strip, got {bottom:?}:\n{text}"
            );
            assert_eq!(
                text.matches("esc").count(),
                1,
                "the card must not name its close key a second time:\n{text}"
            );
        }
    }
}

// ============================================================================
// D313: the list keeps the full width; the metrics move below it
// ============================================================================

/// The title the width tests read: long enough that no frame shows it whole
/// below 120 columns.
const LONG_TITLE: &str =
    "Keep the last ferry timetable available offline when the harbor connection drops";

/// Two projects, a long title, and more tasks than a 56x16 frame can show.
fn harbor() -> Dashboard {
    harbor_in("harbor")
}

/// [`harbor`], with the busy project under another name.
fn harbor_in(name: &str) -> Dashboard {
    let task = |id: i64, title: &str, project: &str, urgency: f64| {
        json!({
            "_rev": 1, "active_since": null, "blocked": false, "completed": null,
            "created": "2026-08-01T09:00:00Z", "due": null, "estimate": "PT1H",
            "id": format!("019fd213-0000-7000-8000-{id:012}"),
            "modified": "2026-08-01T09:00:00Z", "priority": "M", "project": project,
            "recurrence": null, "remind": null, "scheduled": null, "short_id": id,
            "status": "pending", "tags": [], "title": title, "tracked": "PT0S",
            "urgency": urgency, "wait": null
        })
    };
    let mut rows = vec![task(42, LONG_TITLE, name, 20.0)];
    for i in 0..13 {
        rows.push(task(
            50 + i,
            &format!("harbor chore {i}"),
            name,
            10.0 - i as f64 * 0.5,
        ));
    }
    rows.push(task(90, "a work task", "work", 1.0));
    model::build(
        Sources {
            tasks: &json!({ "count": rows.len(), "tasks": rows }),
            summary: &json!({ "groups": [
                { "count": 14, "project": name, "est_total": "PT14H", "tracked_total": "PT0S",
                  "tokens_cache_read": 0, "tokens_cache_creation": 0, "tokens_in": 0, "tokens_out": 0 },
                { "count": 1, "project": "work", "est_total": "PT1H", "tracked_total": "PT0S",
                  "tokens_cache_read": 0, "tokens_cache_creation": 0, "tokens_in": 0, "tokens_out": 0 }
            ]}),
            projects: &json!({ "count": 2, "projects": [
                { "archived": false, "default": true, "description": null,
                  "id": "019fd213-0001-7000-8000-000000000001", "name": name },
                { "archived": false, "default": false, "description": null,
                  "id": "019fd213-0001-7000-8000-000000000002", "name": "work" }
            ]}),
            events: &json!({ "count": 0, "events": [] }),
            event_limit: 100,
            days: 7,
        },
        "2026-08-05T12:00:00Z".parse().unwrap(),
        date(2026, 8, 5),
    )
}

fn harbor_app() -> App {
    App::new(harbor(), all_panels(), 7, true)
}

/// Feed the state machine what a draw at this size placed, as the loop does.
fn settle(a: &mut App, w: u16, h: u16) {
    if let Some(s) = a.screen(w, h) {
        let placed: Vec<PanelId> = s.panels.iter().map(|p| p.id).collect();
        a.observe(&placed, s.has_slot());
    }
}

fn rows_of(buf: &Buffer) -> Vec<String> {
    all_text(buf).lines().map(str::to_string).collect()
}

/// The row a panel's label sits on, by its title.
fn rule_row(buf: &Buffer, title: &str) -> Option<usize> {
    rows_of(buf)
        .iter()
        .position(|r| r.contains(&format!("─ {title} ")) || r.contains(&format!("▸{title} ")))
}

/// How much of [`LONG_TITLE`] a frame shows: the longest prefix on any row.
fn title_shown(buf: &Buffer) -> usize {
    let words: Vec<&str> = LONG_TITLE.split(' ').collect();
    (1..=words.len())
        .rev()
        .find(|n| {
            let prefix = words[..*n].join(" ");
            rows_of(buf).iter().any(|r| r.contains(&prefix))
        })
        .map(|n| words[..n].join(" ").len())
        .unwrap_or(0)
}

#[test]
fn at_120_by_36_the_list_has_the_full_width_and_the_metrics_sit_under_it() {
    let a = harbor_app();
    let buf = draw_at(&a, 120, 36, &caps());
    let text = all_text(&buf);
    let tasks = rule_row(&buf, "TASKS").unwrap_or_else(|| panic!("TASKS has a rule:\n{text}"));
    let projects =
        rule_row(&buf, "PROJECTS").unwrap_or_else(|| panic!("PROJECTS has a rule:\n{text}"));
    assert!(tasks < projects, "PROJECTS sits under the list:\n{text}");
    for m in ["BURNDOWN", "PULSE", "EFFORT", "TOKENS"] {
        let row = rule_row(&buf, m).unwrap_or_else(|| panic!("{m} is on screen:\n{text}"));
        assert!(row > projects, "{m} sits under PROJECTS:\n{text}");
        assert_eq!(
            Some(row),
            rule_row(&buf, "BURNDOWN"),
            "the four metrics share one band:\n{text}"
        );
    }
    assert!(
        text.contains(LONG_TITLE),
        "at 120 columns the whole title is on screen:\n{text}"
    );
}

#[test]
fn widening_from_80_columns_never_shortens_a_task_title() {
    for h in [24u16, 36] {
        let mut last = 0;
        for w in 80..=200u16 {
            let a = harbor_app();
            let shown = title_shown(&draw_at(&a, w, h, &caps()));
            assert!(
                shown >= last,
                "at {w}x{h} the title shows {shown} cells, {last} one column narrower"
            );
            last = shown;
        }
    }
}

#[test]
fn at_80_by_24_the_closing_rule_names_the_busiest_project_and_the_metrics() {
    let a = harbor_app();
    let buf = draw_at(&a, 80, 24, &caps());
    let rule = &rows_of(&buf)[22];
    assert!(rule.contains("[2] harbor"), "the project summary: {rule}");
    assert!(rule.contains("14 open"), "with its totals: {rule}");
    assert!(
        rule.contains("[3–7] metrics"),
        "and the way to the metrics: {rule}"
    );
}

#[test]
fn at_56_by_16_the_closing_rule_shows_the_visible_range() {
    let mut a = harbor_app();
    let buf = draw_at(&a, 56, 16, &caps());
    let rule = rows_of(&buf)[14].clone();
    assert!(rule.contains(" of 15"), "the visible range: {rule}");
    assert!(
        rule.starts_with("├─ 1–") || rule.contains("─ 1–"),
        "from the top: {rule}"
    );
    assert!(
        rule.contains("[2] projects"),
        "and where projects are: {rule}"
    );
    settle(&mut a, 56, 16);
    for _ in 0..14 {
        a.on_key(key(KeyCode::Char('j')));
    }
    let rule = rows_of(&draw_at(&a, 56, 16, &caps()))[14].clone();
    assert!(
        rule.contains("–15 of 15"),
        "the range follows the cursor: {rule}"
    );
}

#[test]
fn at_56_columns_a_digit_brings_its_panel_into_the_lists_space() {
    let mut a = harbor_app();
    settle(&mut a, 56, 16);
    a.on_key(key(KeyCode::Char('j')));
    a.on_key(key(KeyCode::Char('j')));
    let cursor = a.cursor_of(PanelId::Tasks);

    a.on_key(key(KeyCode::Char('2')));
    assert_eq!(a.focus(), PanelId::Projects, "{}", a.status_line());
    let buf = draw_at(&a, 56, 16, &caps());
    let text = all_text(&buf);
    assert!(
        rule_row(&buf, "PROJECTS").is_some(),
        "PROJECTS takes over:\n{text}"
    );
    assert!(
        rule_row(&buf, "TASKS").is_none(),
        "in the list's place:\n{text}"
    );
    assert!(
        text.contains("harbor") && text.contains("work"),
        "totals:\n{text}"
    );
    assert!(text.contains("most urgent"), "and what is waiting:\n{text}");
    assert!(text.contains("#42"), "the most urgent task first:\n{text}");

    a.on_key(key(KeyCode::Char('3')));
    let text = all_text(&draw_at(&a, 56, 16, &caps()));
    assert!(
        text.contains("BURNDOWN"),
        "3 brings in the burndown:\n{text}"
    );

    a.on_key(key(KeyCode::Char('1')));
    assert_eq!(
        a.cursor_of(PanelId::Tasks),
        cursor,
        "1 comes back to the same row"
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
    assert_eq!(a.on_key(key(KeyCode::Char('p'))), Some(Action::Pick(scope)));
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

#[test]
fn the_sort_and_refresh_cues_sit_on_the_lists_rule() {
    let mut a = harbor_app();
    let buf = draw_at(&a, 120, 36, &caps());
    let row = &rows_of(&buf)[rule_row(&buf, "TASKS").unwrap()];
    assert!(row.contains("by urgency · auto-refresh on"), "{row}");
    a.on_key(key(KeyCode::Char('s')));
    a.on_key(key(KeyCode::Char('R')));
    let buf = draw_at(&a, 56, 16, &caps());
    let row = &rows_of(&buf)[rule_row(&buf, "TASKS").unwrap()];
    assert!(row.contains("due"), "the new order at 56 columns: {row}");
    assert!(
        row.contains("auto-refresh off"),
        "and the refresh state: {row}"
    );
}

/// Five projects of three tasks each: more groups than a small frame shows.
fn five_groups() -> Dashboard {
    let mut rows = Vec::new();
    let mut groups = Vec::new();
    let mut projects = Vec::new();
    for (p, name) in ["alpha", "bravo", "charlie", "delta", "echo"]
        .iter()
        .enumerate()
    {
        for i in 0..3 {
            let id = (p * 3 + i + 1) as i64;
            rows.push(json!({
                "_rev": 1, "active_since": null, "blocked": false, "completed": null,
                "created": "2026-08-01T09:00:00Z", "due": null, "estimate": null,
                "id": format!("019fd213-0000-7000-8000-{id:012}"),
                "modified": "2026-08-01T09:00:00Z", "priority": "M", "project": name,
                "recurrence": null, "remind": null, "scheduled": null, "short_id": id,
                "status": "pending", "tags": [], "title": format!("{name} task {i}"),
                "tracked": "PT0S", "urgency": 50.0 - id as f64, "wait": null
            }));
        }
        groups.push(json!({ "count": 3, "project": name, "est_total": "PT0S",
            "tracked_total": "PT0S", "tokens_cache_read": 0, "tokens_cache_creation": 0,
            "tokens_in": 0, "tokens_out": 0 }));
        projects.push(
            json!({ "archived": false, "default": p == 0, "description": null,
            "id": format!("019fd213-0001-7000-8000-{p:012}"), "name": name }),
        );
    }
    model::build(
        Sources {
            tasks: &json!({ "count": rows.len(), "tasks": rows }),
            summary: &json!({ "groups": groups }),
            projects: &json!({ "count": projects.len(), "projects": projects }),
            events: &json!({ "count": 0, "events": [] }),
            event_limit: 100,
            days: 7,
        },
        "2026-08-05T12:00:00Z".parse().unwrap(),
        date(2026, 8, 5),
    )
}

/// A list with more below the fold spends every row it has. It used to set a
/// heading row aside for every group, on screen or not, so at 56x16 three
/// rows under `…N more` stayed blank while the tasks they could hold did not
/// show.
#[test]
fn a_list_with_more_below_the_fold_leaves_no_blank_rows() {
    for (w, h) in [(56u16, 16u16), (60, 20), (80, 14)] {
        let mut a = App::new(five_groups(), all_panels(), 7, true);
        for presses in [0usize, 4, 9] {
            settle(&mut a, w, h);
            let buf = draw_at(&a, w, h, &caps());
            let rows = rows_of(&buf);
            let body = &rows[2..(h - 2) as usize];
            let blank = body
                .iter()
                .filter(|r| r.trim_matches(['│', ' ']).is_empty())
                .count();
            assert_eq!(blank, 0, "{w}x{h} after {presses} j:\n{}", rows.join("\n"));
            for _ in 0..5 {
                a.on_key(key(KeyCode::Char('j')));
            }
        }
    }
}

// ============================================================================
// D313, review round 1
// ============================================================================

/// The text of a panel body built at `w`x`h`, a line per row.
fn body_lines(id: PanelId, d: &Dashboard, w: u16, h: u16, cursor: panels::Cursor) -> Vec<String> {
    panels::body(
        id,
        d,
        ratatui::layout::Size::new(w, h),
        cursor,
        &theme::load("nord", None),
        &caps(),
        true,
    )
    .iter()
    .map(|l| l.to_string())
    .collect()
}

/// Under `touched` the list carries closed and triage rows too. The project
/// preview is open, agreed work, whatever order the list is in.
#[test]
fn the_project_preview_lists_open_work_only_under_every_sort() {
    let mut d = harbor();
    let mut rows: Vec<model::Task> = task_rows(&d).into_iter().cloned().collect();
    let mut done = rows[0].clone();
    done.short_id = 7;
    done.status = model::Status::Done;
    done.urgency = 99.0;
    let mut gone = rows[0].clone();
    gone.short_id = 8;
    gone.status = model::Status::Cancelled;
    gone.urgency = 98.0;
    let mut proposal = rows[0].clone();
    proposal.short_id = 9;
    proposal.status = model::Status::Other(tasqx_core::types::Status::Triage.as_str().to_string());
    proposal.urgency = 97.0;
    rows.extend([done, gone, proposal]);
    d.tasks = model::group_tasks(
        rows,
        "2026-08-05T12:00:00Z".parse().unwrap(),
        model::Sort::Touched,
    );
    let ids: Vec<i64> = model::urgent_in(&d, Some("harbor"))
        .iter()
        .map(|t| t.short_id)
        .collect();
    assert_eq!(
        ids,
        vec![42, 50, 51, 52, 53],
        "open work, most urgent first"
    );
}

/// A long project table cannot squeeze the preview below the five D313
/// promises when the body has the rows for both.
#[test]
fn a_long_project_table_leaves_the_preview_all_five_tasks() {
    let mut d = harbor();
    let extra = d.projects.rows[1].clone();
    for _ in 0..12 {
        d.projects.rows.push(extra.clone());
    }
    let lines = body_lines(
        PanelId::Projects,
        &d,
        54,
        12,
        panels::Cursor {
            row: 0,
            shown: true,
        },
    );
    let text = lines.join("\n");
    for id in [42, 50, 51, 52, 53] {
        assert!(
            text.contains(&format!("#{id} ")),
            "#{id} is in the preview:\n{text}"
        );
    }
    assert!(text.contains("work"), "and the table keeps rows:\n{text}");
}

/// A metric band three rows tall still says the history was clipped.
#[test]
fn a_three_row_burndown_still_says_its_history_is_clipped() {
    let mut d = dash();
    assert!(!d.burndown.series.is_empty(), "the fixture has a burndown");
    d.burndown.truncated = true;
    for h in 3..=8u16 {
        let lines = body_lines(
            PanelId::Burndown,
            &d,
            30,
            h,
            panels::Cursor {
                row: 0,
                shown: false,
            },
        );
        let text = lines.join("\n");
        assert!(text.contains("clipped"), "at {h} rows:\n{text}");
        assert!(lines.len() <= h as usize, "at {h} rows:\n{text}");
    }
}

/// An overlong project summary gives way to `[2] projects` rather than
/// pushing the metric shortcut off the rule with it.
#[test]
fn a_long_project_name_falls_back_to_the_short_cue_and_keeps_the_metrics() {
    let name = "a-project-name-long-enough-to-crowd-the-closing-rule";
    let a = App::new(harbor_in(name), all_panels(), 7, true);
    let buf = draw_at(&a, 80, 24, &caps());
    let rule = &rows_of(&buf)[22];
    assert!(rule.contains("[2] projects"), "the short cue: {rule}");
    assert!(rule.contains("[3–7] metrics"), "the metrics stay: {rule}");
}

/// Metrics that are not a run of digits are listed, never spanned: a range
/// would offer the digits of panels the configuration left out.
#[test]
fn sparse_metrics_are_listed_by_their_own_digits() {
    let a = App::new(
        harbor(),
        vec![PanelId::Tasks, PanelId::Burndown, PanelId::Tokens],
        7,
        true,
    );
    let buf = draw_at(&a, 80, 24, &caps());
    let rule = &rows_of(&buf)[22];
    assert!(rule.contains("[3,6] metrics"), "the two digits: {rule}");
    assert!(!rule.contains("3–6"), "no range over 4 and 5: {rule}");
}

#[test]
fn the_closing_rule_is_ascii_on_an_ascii_terminal() {
    let a = harbor_app();
    let buf = draw_at(&a, 80, 24, &ascii_caps());
    let rule = &rows_of(&buf)[22];
    assert!(rule.is_ascii(), "{rule}");
    assert!(rule.contains("[3-7] metrics"), "{rule}");
    assert!(rule.contains(" of 15"), "{rule}");
}

/// PULSE at the narrowest a metric column gets keeps every figure and the
/// trend whole, and no line runs past the panel.
#[test]
fn pulse_keeps_its_figures_and_trend_at_every_width() {
    let mut d = dash();
    d.pulse = model::Pulse {
        done: [3, 6, 13],
        cycle_days: Some(10.0),
        cycle_days_recent: Some(15.5),
        oldest: Some((58, 38)),
        untouched: 8,
        churn: -1,
        done_before: Some(5),
        done_days: vec![Some(0), Some(3)],
        open_days: vec![Some(4), Some(3)],
        cycle_by_pair: vec![None, Some(15.5)],
        cycle_earlier: true,
    };
    for w in 20..=60u16 {
        let lines = body_lines(
            PanelId::Pulse,
            &d,
            w,
            7,
            panels::Cursor {
                row: 0,
                shown: false,
            },
        );
        let text = lines.join("\n");
        // The trend is a word where there is room and an arrow where not.
        assert!(
            text.contains("slower") || text.contains("16d ↑"),
            "at {w}:\n{text}"
        );
        for l in &lines {
            assert!(
                render::width(l) <= w as usize,
                "at {w} a line runs past the panel: {l:?}"
            );
        }
        for want in ["DONE", "OPEN", "CYCLE", "6", "13", "16d", "#58", "38d"] {
            assert!(text.contains(want), "at {w} PULSE lost {want:?}:\n{text}");
        }
    }
}

/// The strip never offers digits the configuration left out: the panel
/// titles and the narrow rule carry the numbers that work.
#[test]
fn the_footer_does_not_advertise_a_fixed_digit_range() {
    let a = App::new(harbor(), vec![PanelId::Tasks, PanelId::Pulse], 7, true);
    for (w, h) in [(120u16, 36u16), (80, 24), (56, 16)] {
        let text = footer_text(&a, w, h);
        assert!(!text.contains("1-7"), "at {w}x{h}: {text}");
    }
}

// ============================================================================
// D312: the selected task's room, and the running clock (#65, #71)
// ============================================================================

const FERRY: &str =
    "Keep the last ferry timetable available offline when the harbor connection drops";

/// The terminal study's harbor queue at 12:00 UTC: the ferry task due today
/// 17:00 with a two-hour estimate, an overdue task above it, a blocked one,
/// and a long title below. With `running`, the ferry task's timer started at
/// 11:48 after five hours tracked in earlier runs.
fn ferry_queue(running: bool) -> Dashboard {
    let task = |id: i64, title: &str, urgency: f64| {
        json!({
            "_rev": 1, "active_since": null, "blocked": false, "completed": null,
            "created": "2026-09-01T09:00:00Z", "due": null, "estimate": null,
            "id": format!("019fd213-0000-7000-8000-{id:012}"),
            "modified": "2026-09-10T09:00:00Z", "priority": "M", "project": "harbor",
            "recurrence": null, "remind": null, "scheduled": null, "short_id": id,
            "status": "pending", "tags": [], "title": title, "tracked": "PT0S",
            "urgency": urgency, "wait": null
        })
    };
    let mut late = task(38, "Correct Sunday departures at East Pier", 15.3);
    late["due"] = json!("2026-09-15T12:00:00Z");
    late["priority"] = json!("H");
    let mut ferry = task(42, FERRY, 13.5);
    ferry["due"] = json!("2026-09-16T17:00:00Z");
    ferry["estimate"] = json!("PT2H");
    ferry["priority"] = json!("H");
    ferry["tags"] = json!(["mobile", "offline"]);
    if running {
        ferry["status"] = json!("active");
        ferry["active_since"] = json!("2026-09-16T11:48:00Z");
        ferry["tracked"] = json!("PT5H12M");
    }
    let mut stuck = task(48, "Confirm bicycle capacity on the night boat", 11.7);
    stuck["blocked"] = json!(true);
    let rows = vec![
        late,
        task(51, "Recheck transfer times at North Quay", 14.4),
        ferry,
        task(37, "Add a route key to the pocket map", 12.6),
        stuck,
        task(
            53,
            "Check ferry fares against the ticket office and the kiosk prices",
            9.9,
        ),
    ];
    model::build(
        Sources {
            tasks: &json!({ "count": rows.len(), "tasks": rows }),
            summary: &json!({ "groups": [{
                "count": 6, "project": "harbor", "est_total": "PT2H", "tracked_total": "PT5H",
                "tokens_cache_read": 0, "tokens_cache_creation": 0,
                "tokens_in": 0, "tokens_out": 0
            }]}),
            projects: &json!({ "count": 1, "projects": [{
                "archived": false, "default": true, "description": null,
                "id": "019fd213-0001-7000-8000-000000000001", "name": "harbor"
            }]}),
            events: &json!({ "count": 0, "events": [] }),
            event_limit: 100,
            days: 7,
        },
        "2026-09-16T12:00:00Z".parse().unwrap(),
        date(2026, 9, 16),
    )
}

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

/// The dashboard under slate, the default theme, with the cursor `down`
/// rows into the list.
fn slate_at(d: Dashboard, down: usize, w: u16, h: u16, caps: &Caps) -> Buffer {
    let panels = all_panels();
    let mut a = App::new(d, panels.clone(), 7, true);
    a.observe(&panels, false);
    for _ in 0..down {
        a.on_key(key(KeyCode::Char('j')));
    }
    let th = theme::builtin("slate").unwrap();
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|f| render(&a, &th, caps, f)).unwrap();
    term.backend().buffer().clone()
}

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

fn rgb(c: theme::Rgb) -> ratatui::style::Color {
    ratatui::style::Color::Rgb(c.r, c.g, c.b)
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

// ============================================================================
// D318: the charts
// ============================================================================

/// A store at noon on Wednesday 2026-08-05 with `ages` of finished tasks (days
/// since each was done, a day's work each), `open` open ones created
/// `open_age` days ago, and an estimate on every other one.
fn chart_store(ages: &[i64], open: usize, open_age: i64, days: usize) -> Dashboard {
    let now: jiff::Timestamp = "2026-08-05T12:00:00Z".parse().unwrap();
    let ago = |d: i64| (now - jiff::SignedDuration::from_hours(24 * d)).to_string();
    let mut tasks = Vec::new();
    let mut events = Vec::new();
    let mut add = |created: i64, done: Option<i64>| {
        let n = tasks.len() + 1;
        let id = format!("019fd213-0000-7000-8000-{n:012}");
        events.push(json!({
            "op": "add", "entity": "task", "entity_id": id, "ts": ago(created),
            "payload": { "status": "pending" }
        }));
        if let Some(d) = done {
            events.push(json!({
                "op": "done", "entity": "task", "entity_id": id, "ts": ago(d),
                "payload": { "status": "done" }
            }));
        }
        tasks.push(json!({
            "_rev": 1, "active_since": null, "blocked": false,
            "completed": done.map(ago), "created": ago(created), "due": null,
            "estimate": (n % 2 == 0).then_some("PT3H"), "id": id, "modified": ago(created),
            "priority": "M", "project": (["harbor", "a-project-with-a-long-name"][n % 2]),
            "recurrence": null, "remind": null, "scheduled": null, "short_id": n,
            "status": if done.is_some() { "done" } else { "pending" }, "tags": [],
            "title": format!("t{n}"), "tracked": "PT0S", "urgency": 1.0, "wait": null
        }));
    };
    for a in ages {
        add(a + 1, Some(*a));
    }
    for _ in 0..open {
        add(open_age, None);
    }
    let group = |name: &str| {
        json!({ "count": 1, "project": name, "est_total": "PT900H", "tracked_total": "PT12H34M",
                "tokens_cache_read": 1_234_567, "tokens_cache_creation": 98_765,
                "tokens_in": 4_321, "tokens_out": 9 })
    };
    let project = |i: u8, name: &str| {
        json!({ "archived": false, "default": i == 1, "description": null,
                "id": format!("019fd213-0001-7000-8000-00000000000{i}"), "name": name })
    };
    let some = !tasks.is_empty();
    model::build(
        Sources {
            tasks: &json!({ "count": tasks.len(), "tasks": tasks }),
            summary: &json!({ "groups": if some {
                vec![group("harbor"), group("a-project-with-a-long-name")]
            } else { vec![] } }),
            projects: &json!({ "count": 2, "projects": if some {
                vec![project(1, "harbor"), project(2, "a-project-with-a-long-name")]
            } else { vec![] } }),
            events: &json!({ "count": events.len(), "events": events }),
            event_limit: 100_000,
            days,
        },
        now,
        date(2026, 8, 5),
    )
}

/// The panels D318 draws.
const CHARTS: [PanelId; 6] = [
    PanelId::Projects,
    PanelId::Burndown,
    PanelId::Pulse,
    PanelId::Effort,
    PanelId::Tokens,
    PanelId::Activity,
];

/// A chart's body with no cursor on it, in `theme`.
fn chart_body(
    id: PanelId,
    d: &Dashboard,
    (w, h): (u16, u16),
    theme: &str,
    caps: &Caps,
    braille: bool,
) -> Vec<ratatui::text::Line<'static>> {
    let cursor = panels::Cursor {
        row: 0,
        shown: false,
    };
    let theme = theme::builtin(theme).unwrap();
    let size = ratatui::layout::Size::new(w, h);
    panels::body(id, d, size, cursor, &theme, caps, braille)
}

fn strings(lines: &[ratatui::text::Line<'static>]) -> Vec<String> {
    lines.iter().map(|l| l.to_string()).collect()
}

/// The stores a chart has to survive: nothing, one day, zeroes, a busy half
/// year, and counts in the tens of thousands.
fn chart_stores() -> Vec<(&'static str, Dashboard)> {
    let busy: Vec<i64> = (0..180).flat_map(|d| vec![d; (d % 5) as usize]).collect();
    let mut huge = chart_store(&busy, 60, 40, 30);
    huge.pulse.done = [1_234_567, 2_345_678, 3_456_789];
    huge.pulse.done_before = Some(1);
    huge.pulse.churn = -9_876_543;
    huge.pulse.cycle_days = Some(98_765.4);
    huge.pulse.cycle_days_recent = Some(12_345.6);
    huge.status.open = 7_654_321;
    huge.projects.rows[0].open = 7_654_321;
    huge.projects.rows[1].overdue = 123_456;
    huge.effort.by_project[0].1 = 999_999_999;
    huge.effort.est_open_secs = 999_999_999;
    huge.activity.done[3] = u32::MAX;
    for (p, s) in huge
        .burndown
        .series
        .iter_mut()
        .zip(&mut huge.burndown.scope)
    {
        p.remaining = 7_654_321;
        *s = u32::MAX;
    }
    vec![
        ("empty", chart_store(&[], 0, 0, 7)),
        ("one day", chart_store(&[], 2, 0, 7)),
        ("nothing done", chart_store(&[], 9, 60, 14)),
        ("busy", chart_store(&busy, 60, 40, 30)),
        ("huge", huge),
    ]
}

/// A chart draws to whatever rectangle it is given: no line is wider or taller
/// than the panel at any size from a sliver to a full screen, none is blank
/// from top to bottom, and an ASCII terminal is sent nothing but ASCII.
#[test]
fn every_chart_fills_the_rectangle_it_is_given_and_no_more() {
    for (store, d) in chart_stores() {
        for id in CHARTS {
            for w in (1..=60u16).chain([72, 97, 118, 130, 200, 320]) {
                for h in [1u16, 2, 3, 4, 5, 6, 7, 8, 9, 12, 30] {
                    for (caps, braille) in [(caps(), true), (caps(), false), (ascii_caps(), true)] {
                        let lines = strings(&chart_body(id, &d, (w, h), "slate", &caps, braille));
                        let at = format!("{store} {id:?} {w}x{h}:\n{}", lines.join("\n"));
                        assert!(lines.len() <= h as usize, "{at}");
                        let blank = lines.iter().all(|l| l.trim().is_empty());
                        assert!(w < 12 || !blank, "{at}");
                        for l in &lines {
                            assert!(buffer_cells(l) <= w as usize, "{at}");
                            assert!(caps.unicode || l.is_ascii(), "{at}");
                        }
                    }
                }
            }
        }
    }
}

/// The figure a panel is read for is whole at the narrowest a panel gets,
/// however large it is: the name beside it gives way first.
#[test]
fn a_charts_value_is_never_cut() {
    let stores = chart_stores();
    let huge = &stores[4].1;
    for w in 24..=130u16 {
        for h in [3u16, 7, 12] {
            let text =
                |id| strings(&chart_body(id, huge, (w, h), "slate", &caps(), true)).join("\n");
            for (id, want) in [
                (PanelId::Projects, "7654321 open"),
                (PanelId::Burndown, "open 7.6M"),
                (PanelId::Pulse, "1.2M"),
                (PanelId::Effort, "277777h46"),
            ] {
                let t = text(id);
                assert!(t.contains(want), "{id:?} at {w}x{h} lost {want}:\n{t}");
            }
        }
    }
}

/// Every row of PROJECTS and EFFORT starts its bar and ends its value at the
/// same cell, whatever the names and the counts are.
#[test]
fn the_bars_and_the_values_stand_in_columns() {
    let mut d = chart_store(&[], 60, 40, 7);
    d.projects.rows[0].open = 26;
    d.projects.rows[1].open = 5;
    for w in 40..=130u16 {
        let rows = strings(&chart_body(
            PanelId::Projects,
            &d,
            (w, 9),
            "slate",
            &caps(),
            true,
        ));
        let col = |r: &str, needle: &str| r.find(needle).map(|i| render::width(&r[..i]));
        assert_eq!(col(&rows[0], " open"), col(&rows[1], " open"), "{rows:#?}");
        let bar = |r: &str| {
            let at = r.find(|c| ('▁'..='▏').contains(&c));
            at.map(|i| render::width(&r[..i]))
        };
        assert!(bar(&rows[0]).is_some(), "{rows:#?}");
        assert_eq!(bar(&rows[0]), bar(&rows[1]), "{rows:#?}");
        // A count that changes on a refresh moves nothing but its own bar.
        let mut later = chart_store(&[], 60, 40, 7);
        later.projects.rows[0].open = 27;
        later.projects.rows[1].open = 5;
        let after = strings(&chart_body(
            PanelId::Projects,
            &later,
            (w, 9),
            "slate",
            &caps(),
            true,
        ));
        assert_eq!(col(&rows[0], " open"), col(&after[0], " open"));
        assert_eq!(bar(&rows[1]), bar(&after[1]));
    }
}

/// Scope is what is open plus what got done in the window, on every day of
/// it, and the figures under the plot are the last day's.
#[test]
fn the_burndown_shows_scope_above_open_by_what_got_done() {
    // Three done: today, two days ago, and before the window opened.
    let d = chart_store(&[0, 2, 9], 4, 20, 7);
    let open: Vec<u32> = d.burndown.series.iter().map(|p| p.remaining).collect();
    assert_eq!(open, [4, 4, 4, 5, 4, 5, 4]);
    assert_eq!(d.burndown.scope, [4, 4, 4, 5, 5, 6, 6]);
    let lines = strings(&chart_body(
        PanelId::Burndown,
        &d,
        (60, 9),
        "slate",
        &caps(),
        true,
    ));
    let foot = lines.last().unwrap();
    assert!(foot.contains("⠶⠶ open 4  ⠒⠒ scope 6 +2 · done 2"), "{foot}");
    assert!(
        lines[7].contains("└30 Jul ─") && lines[7].ends_with("─ today"),
        "{lines:#?}"
    );
}

/// A store's first day: the days before it are blank and say so, and nothing
/// is compared with a week that was never recorded.
#[test]
fn days_nobody_recorded_are_missing_and_never_zero() {
    let d = chart_store(&[], 2, 0, 7);
    assert_eq!(d.burndown.known_from, Some(6));
    assert_eq!(
        d.pulse.done_days,
        [None, None, None, None, None, None, Some(0)]
    );
    assert_eq!(d.pulse.done_before, None);
    let text = |id, w| strings(&chart_body(id, &d, (w, 9), "slate", &caps(), true)).join("\n");
    let burn = text(PanelId::Burndown, 60);
    assert!(burn.contains("no tasks before 5 Aug"), "{burn}");
    // The one recorded day's mark, and no line along the zero before it.
    let drawn = burn.lines().take(7).collect::<String>();
    let marks = drawn
        .chars()
        .filter(|c| ('\u{2800}'..='\u{28ff}').contains(c));
    assert_eq!(marks.count(), 1, "{burn}");
    let pulse = text(PanelId::Pulse, 60);
    assert!(
        pulse.contains("first weeks") && !pulse.contains('%'),
        "{pulse}"
    );
    let act = text(PanelId::Activity, 60);
    assert!(act.starts_with("nothing done since 5 Aug"), "{act}");
    // One day done, one before it with nothing: two marks, the rest blank.
    let d = chart_store(&[0], 1, 1, 7);
    let act = strings(&chart_body(
        PanelId::Activity,
        &d,
        (60, 9),
        "slate",
        &caps(),
        true,
    ));
    let grid = act[1..8].join("");
    assert_eq!(
        (grid.matches('·').count(), grid.matches('■').count()),
        (1, 1),
        "{act:#?}"
    );
    assert!(act[8].contains("1 done since 4 Aug"), "{act:#?}");

    // An empty store draws no chart at all.
    let none = chart_store(&[], 0, 0, 7);
    for id in [PanelId::Burndown, PanelId::Activity, PanelId::Effort] {
        let t = strings(&chart_body(id, &none, (60, 9), "slate", &caps(), true)).join("\n");
        assert_eq!(t.lines().count(), 1, "{id:?}: {t}");
    }
}

/// The day a square stands for: the newest week on the right, Monday on top,
/// today in its own weekday's row and nothing after it.
#[test]
fn the_heatmap_puts_a_day_in_its_week_and_weekday() {
    // Today is a Wednesday. Done: yesterday, and Monday of last week.
    let d = chart_store(&[1, 9], 1, 200, 7);
    let rows = strings(&chart_body(
        PanelId::Activity,
        &d,
        (60, 9),
        "slate",
        &caps(),
        true,
    ));
    let at = |r: usize| -> Vec<char> { rows[r].chars().skip(4).step_by(2).collect() };
    let weeks = at(1).len();
    assert_eq!(
        at(1)[weeks - 2],
        '■',
        "Monday of last week:\n{}",
        rows.join("\n")
    );
    assert_eq!(
        at(2)[weeks - 1],
        '■',
        "yesterday, a Tuesday:\n{}",
        rows.join("\n")
    );
    assert_eq!(at(3)[weeks - 1], '·', "today, nothing done yet");
    assert_eq!(at(4).get(weeks - 1), Some(&' '), "tomorrow is blank");
    assert_eq!(
        rows.join("").matches('■').count(),
        2 + 4,
        "two days and the key"
    );
    assert!(
        rows[0].contains("Jun") && rows[0].contains("Jul"),
        "{}",
        rows[0]
    );
}

/// The five steps are five different cells on every kind of terminal: by
/// glyph where there is no ramp, by colour where there is, and an empty day
/// by its shape on both.
#[test]
fn the_heatmaps_steps_never_rest_on_a_colour_nobody_sees() {
    let d = chart_stores().remove(3).1;
    let key = |theme: &str, caps: &Caps| -> Vec<(String, ratatui::style::Style)> {
        let lines = chart_body(PanelId::Activity, &d, (60, 9), theme, caps, true);
        let legend = lines.last().unwrap();
        legend.spans[1..]
            .iter()
            .step_by(2)
            .take(5)
            .map(|s| (s.content.to_string(), s.style))
            .collect()
    };
    let depth = |depth, unicode| Caps {
        depth,
        ansi: true,
        unicode,
    };
    for theme in theme::BUILTINS {
        for caps in [
            depth(ColorDepth::Truecolor, true),
            depth(ColorDepth::Ansi256, true),
            depth(ColorDepth::Ansi16, true),
            depth(ColorDepth::None, true),
            depth(ColorDepth::Ansi16, false),
        ] {
            let steps = key(theme, &caps);
            for (i, a) in steps.iter().enumerate() {
                for b in &steps[i + 1..] {
                    assert_ne!(a, b, "{theme} at {caps:?}: {steps:?}");
                }
            }
            let glyphs: std::collections::HashSet<&String> = steps.iter().map(|s| &s.0).collect();
            let ramp = theme::builtin(theme).unwrap().heat(caps.depth).is_some() && caps.unicode;
            assert_eq!(
                glyphs.len(),
                if ramp { 2 } else { 5 },
                "{theme} at {caps:?}"
            );
        }
    }
}

/// EFFORT's bar and value are the estimate left and nothing else: a project
/// with hours tracked and no estimate has no bar, and says why.
#[test]
fn effort_never_draws_tracked_time_as_an_estimate() {
    let mut d = chart_store(&[], 4, 3, 7);
    d.effort.by_project = vec![
        (Some("harbor".into()), 7200, 0),
        (Some("work".into()), 0, 360_000),
    ];
    let rows = strings(&chart_body(
        PanelId::Effort,
        &d,
        (40, 7),
        "slate",
        &caps(),
        true,
    ));
    assert!(
        rows[1].contains('▁') && rows[1].ends_with(" 2h"),
        "{rows:#?}"
    );
    assert!(
        !rows[2].contains('▁') && rows[2].ends_with("no est"),
        "{rows:#?}"
    );
}

/// Without braille the open work is a solid area, and the figures' key shows
/// the marks the plot is made of.
#[test]
fn a_terminal_without_braille_gets_the_solid_area() {
    let d = chart_stores().remove(3).1;
    let text = |caps: &Caps, braille| {
        strings(&chart_body(
            PanelId::Burndown,
            &d,
            (60, 9),
            "slate",
            caps,
            braille,
        ))
        .join("\n")
    };
    let braille = |t: &str| t.chars().any(|c| ('\u{2800}'..='\u{28ff}').contains(&c));
    assert!(braille(&text(&caps(), true)));
    let half = text(&caps(), false);
    assert!(
        !braille(&half) && half.contains("█ open") && half.contains("▀ scope"),
        "{half}"
    );
    let ascii = text(&ascii_caps(), true);
    assert!(
        ascii.contains("# open") && ascii.contains("- scope"),
        "{ascii}"
    );
}

/// The selected project's bar is drawn as every other row's is, not in the
/// band's text colour, where it read as a gap in the band.
#[test]
fn the_selected_projects_bar_keeps_its_colour() {
    let mut a = App::new(chart_store(&[], 9, 3, 7), all_panels(), 7, true);
    a.observe(&all_panels(), false);
    a.on_key(key(KeyCode::Char('2')));
    let th = theme::builtin("slate").unwrap();
    let mut term = Terminal::new(TestBackend::new(120, 36)).unwrap();
    term.draw(|f| render(&a, &th, &caps(), f)).unwrap();
    let buf = term.backend().buffer().clone();
    let placed = a.screen(120, 36).unwrap();
    let at = interior(placed.placement(PanelId::Projects).unwrap());
    let (x, y, bw) = (at.x, at.y, at.width);
    assert_eq!(buf[(x, y)].symbol(), "▸", "{}", all_text(&buf));
    let bar = (x..120).find(|x| buf[(*x, y)].symbol() == "▁").unwrap();
    assert_eq!(buf[(bar, y)].fg, rgb(th.role("chart.open").fg.unwrap()));
    assert_eq!(buf[(bar, y)].bg, rgb(th.role("surface.canvas").bg.unwrap()));
    let band = rgb(th.role("surface.selected").bg.unwrap());
    for (cell, what) in [(x, "the cursor"), (x + 4, "the name")] {
        assert_eq!(buf[(cell, y)].bg, band, "{what}");
    }
    assert_eq!(buf[(x + bw - 1, y)].bg, band, "the band ends at the rule");
}

/// `mono` underlines what is overdue, and only that: not the separator before
/// it nor the empty column of a project with nothing overdue.
#[test]
fn only_the_words_of_an_overdue_count_are_styled() {
    let mut d = chart_store(&[], 9, 3, 7);
    d.projects.rows[0].overdue = 2;
    let rows = chart_body(PanelId::Projects, &d, (90, 9), "mono", &caps(), true);
    let underlined: Vec<String> = rows
        .iter()
        .flat_map(|l| &l.spans)
        .filter(|s| {
            s.style
                .add_modifier
                .contains(ratatui::style::Modifier::UNDERLINED)
        })
        .map(|s| s.content.to_string())
        .filter(|t| !t.is_empty())
        .collect();
    assert_eq!(underlined, ["2 overdue"]);
}

/// The cells a line takes in the buffer, a grapheme cluster at a time as
/// ratatui draws it, which is not what a whole-string measure answers.
fn buffer_cells(s: &str) -> usize {
    // One buffer for every line of every size, wider than the widest.
    thread_local!(static ROW: std::cell::RefCell<Buffer> =
        Buffer::empty(ratatui::layout::Rect::new(0, 0, 400, 1)).into());
    let style = ratatui::style::Style::default();
    ROW.with_borrow_mut(|b| usize::from(b.set_stringn(0, 0, s, 400, style).0))
}

/// Wide, combining and Arabic names: the columns after them stay put, the
/// value is whole, and nothing leaves the rectangle.
#[test]
fn a_name_in_any_script_moves_no_column_and_cuts_no_value() {
    let names = [
        "السَّلاَميﻻ",
        "áudit-横",
        "漢字プロジェクト計画",
        "e\u{301}e\u{301}e\u{301}",
        "plain",
    ];
    let mut d = chart_store(&[], 10, 3, 7);
    d.effort.by_project = names
        .iter()
        .map(|n| (Some(n.to_string()), 7200, 3600))
        .collect();
    let rows = |id, d: &Dashboard, w| strings(&chart_body(id, d, (w, 12), "slate", &caps(), true));
    for w in 1..=80u16 {
        let effort = rows(PanelId::Effort, &d, w);
        for l in &effort {
            assert!(buffer_cells(l) <= w as usize, "{w}: {effort:#?}");
        }
        if w >= 12 {
            for l in &effort[1..] {
                assert!(
                    l.ends_with("2h") && buffer_cells(l) == w as usize,
                    "{w}: {effort:#?}"
                );
            }
        }
    }
    for name in names {
        let mut d = harbor_in(name);
        d.projects.rows.retain(|r| r.name() == Some(name));
        assert_eq!(d.projects.rows.len(), 1, "{name}");
        for w in 1..=80u16 {
            let r = rows(PanelId::Projects, &d, w);
            assert!(
                r.iter().all(|l| buffer_cells(l) <= w as usize),
                "{w}: {r:#?}"
            );
            assert!(w < 24 || r[0].contains(" open"), "{w}: {r:#?}");
        }
    }
}

/// A tile's bars are the days its number counts: they add up to it, on a
/// completion from the edge of the week too.
#[test]
fn a_tiles_bars_add_up_to_its_number() {
    // Seven days ago at this hour is inside 168 hours and outside the seven
    // days on the calendar.
    for ages in [vec![7], vec![0, 6, 7, 13, 14], vec![0, 0, 3]] {
        for days in [7, 14, 30] {
            let d = chart_store(&ages, 3, 60, days);
            let bars: u32 = d.pulse.done_days.iter().rev().take(7).flatten().sum();
            assert_eq!(d.pulse.done[0], bars as usize, "{ages:?} over {days}");
            let json = d.status.done_week;
            let rolling = ages.iter().filter(|a| **a <= 7).count();
            assert_eq!(json, rolling, "the JSON's own week is untouched");
            // The header stands over the tile and says the same number.
            let a = App::new(d.clone(), all_panels(), days, true);
            let buf = draw_at(&a, 120, 36, &caps());
            let header = &rows_of(&buf)[0];
            let want = format!(" {bars} done/week");
            assert!(header.contains(&want), "{ages:?}: {header}");
        }
    }
}

/// The history the cycle time is compared with is every finished task, not
/// the year the heatmap keeps, and a fortnight with nothing finished has no
/// median.
#[test]
fn the_cycle_tile_compares_with_every_finished_task() {
    let pulse = |ages: &[i64]| {
        let d = chart_store(ages, 1, 500, 7);
        strings(&chart_body(
            PanelId::Pulse,
            &d,
            (110, 7),
            "slate",
            &caps(),
            true,
        ))
        .join("\n")
    };
    let old = pulse(&[0, 400]);
    assert!(
        old.contains("was 1.0d") && !old.contains("first weeks"),
        "{old}"
    );
    let none = pulse(&[20, 30]);
    assert!(none.contains("- none in 14d"), "{none}");
    let first = pulse(&[0, 3]);
    assert!(first.contains("1.0d first weeks"), "{first}");
}

/// The cycle tile's bars are the fourteen days its figure is over, in pairs:
/// today and yesterday last, the thirteenth day back in the first, and the
/// fourteenth in neither.
#[test]
fn the_cycle_tiles_pairs_are_the_days_of_its_median() {
    let now: jiff::Timestamp = "2026-08-05T12:00:00Z".parse().unwrap();
    let ago = |d: i64| (now - jiff::SignedDuration::from_hours(24 * d)).to_string();
    let tasks: Vec<_> = [(0, 1), (1, 3), (13, 9), (14, 30)]
        .iter()
        .enumerate()
        .map(|(n, (age, took))| {
            json!({ "id": format!("019fd213-0000-7000-8000-{n:012}"), "short_id": n + 1,
                    "title": "t", "status": "done", "project": "harbor",
                    "created": ago(age + took), "completed": ago(*age),
                    "modified": ago(*age), "tags": [], "tracked": "PT0S", "urgency": 0.0 })
        })
        .collect();
    let d = model::build(
        Sources {
            tasks: &json!({ "count": 4, "tasks": tasks }),
            summary: &json!({ "groups": [] }),
            projects: &json!({ "count": 0, "projects": [] }),
            events: &json!({ "count": 0, "events": [] }),
            event_limit: 100,
            days: 7,
        },
        now,
        date(2026, 8, 5),
    );
    assert_eq!(d.pulse.cycle_days_recent, Some(3.0));
    assert_eq!(
        d.pulse.cycle_by_pair,
        [Some(9.0), None, None, None, None, None, Some(2.0)]
    );
}

/// A store's first day: whatever the width, the words beside the point agree
/// with it, and where there is room they say its number.
#[test]
fn the_first_days_note_never_contradicts_the_point() {
    let d = chart_store(&[], 4, 0, 7);
    let mut labelled = 0;
    for w in 20..=130u16 {
        for braille in [true, false] {
            let t = strings(&chart_body(
                PanelId::Burndown,
                &d,
                (w, 7),
                "slate",
                &caps(),
                braille,
            ));
            let plot = t[..5].join("\n");
            assert!(!plot.contains("no tasks yet"), "{w}:\n{plot}");
            labelled += usize::from(plot.contains("4 open"));
        }
    }
    assert!(labelled > 150, "labelled at {labelled} of 222");
}

/// Something becoming overdue adds a word at the end of its row and moves
/// nothing, and no separator stands without the fact it separates.
#[test]
fn an_overdue_task_moves_no_bar_and_no_count() {
    let mut d = chart_store(&[], 60, 40, 7);
    d.projects.rows[0].open = 26;
    let rows = |d: &Dashboard, w| {
        strings(&chart_body(
            PanelId::Projects,
            d,
            (w, 9),
            "slate",
            &caps(),
            true,
        ))
    };
    for w in 24..=130u16 {
        let before = rows(&d, w);
        let mut late = d.clone();
        late.projects.rows[0].overdue = 1;
        let after = rows(&late, w);
        for (a, b) in before.iter().zip(&after) {
            let upto = |r: &str| {
                let at = r.find(" open").unwrap();
                r[..at].to_string()
            };
            assert_eq!(upto(a), upto(b), "{w}");
            assert!(!a.contains('·') && !b.contains('·'), "{w}: {a}\n{b}");
        }
        assert!(w < 40 || after[0].contains("1 overdue"), "{w}: {after:#?}");
    }
}

/// A chart with nothing or next to nothing to draw leaves its rows to the
/// list.
#[test]
fn an_empty_or_short_history_asks_for_the_rows_it_uses() {
    let ask = |d: &Dashboard| {
        [PanelId::Burndown, PanelId::Activity].map(|id| model::demand(d, id, false))
    };
    let list = |d: Dashboard| {
        let a = App::new(d, all_panels(), 7, true);
        let s = a.screen(120, 36).unwrap();
        s.placement(PanelId::Tasks).unwrap().h - 1
    };
    assert_eq!(ask(&chart_store(&[], 0, 0, 7)), [2, 2], "no tasks");
    assert_eq!(ask(&chart_store(&[], 2, 0, 7)), [5, 2], "the first day");
    assert_eq!(ask(&chart_store(&[0, 1], 2, 1, 7)), [5, 3], "the second");
    let busy = || chart_store(&(0..90).collect::<Vec<_>>(), 60, 40, 7);
    assert_eq!(ask(&busy()), [12, 9]);
    let empty = list(chart_store(&[], 0, 0, 7));
    assert!(empty >= 24, "an empty store's list has {empty}");
    let full = list(busy());
    assert!(full >= 16, "a full store's list has {full}");
}

/// Growth reads against zero: a backlog that went from 40 to 44 is a full
/// block, not a climb from nothing.
#[test]
fn the_open_tiles_days_stand_on_zero() {
    let mut d = chart_store(&[], 44, 60, 7);
    d.pulse.open_days = [40, 41, 42, 43, 44, 44, 44].map(Some).to_vec();
    let rows = strings(&chart_body(
        PanelId::Pulse,
        &d,
        (60, 7),
        "slate",
        &caps(),
        true,
    ));
    let open = rows[2].split('│').nth(1).unwrap().trim().to_string();
    assert!(
        open.chars().all(|c| matches!(c, '▇' | '█')),
        "{open:?} of {rows:#?}"
    );
}

/// Two bars under one another are two bars: a line of the ground runs between
/// every full cell and the row below, on every kind of terminal, and the end
/// is still an eighth of a cell.
#[test]
fn each_row_of_a_bar_chart_reads_as_its_own_bar() {
    let mut d = chart_store(&[], 9, 3, 7);
    d.effort.by_project = vec![(None, 7200, 0), (Some("work".into()), 3600, 0)];
    for id in [PanelId::Projects, PanelId::Effort] {
        for theme in ["slate", "nord", "mono"] {
            let rows = chart_body(id, &d, (60, 9), theme, &caps(), true);
            let bars: Vec<&ratatui::text::Span> = rows
                .iter()
                .flat_map(|l| &l.spans)
                .filter(|s| s.content.contains(['▁', '█']))
                .collect();
            assert_eq!(bars.len(), 2, "{id:?} in {theme}: {rows:#?}");
            for b in bars {
                assert!(!b.content.contains('█'), "a cell filled to its foot: {b:?}");
                assert!(b
                    .style
                    .add_modifier
                    .contains(ratatui::style::Modifier::REVERSED));
            }
        }
    }
}
