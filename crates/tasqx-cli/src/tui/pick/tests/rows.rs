//! How the list is drawn: its marks, its cuts, its ground, its floor.

use ratatui::buffer::Buffer;
use ratatui::crossterm::event::KeyCode;
use ratatui::style::{Color, Modifier};
use serde_json::json;

use super::{
    all_text, app, app_of, app_tasks, app_with, ascii, caps, draw, find, line_at, press, search,
    task,
};
use crate::render;
use crate::theme::{self, Caps, ColorDepth};
use crate::tui::pick::Action;
use crate::tui::rt_style;

/// Task text is untrusted (`store.import`, MCP writes). The search reads only
/// sanitised text, and nothing a title carries reaches the frame as an escape
/// — which matters more than it did, because [`tui::painted_line`] honours
/// SGR: an escape that survived to it would restyle the row.
#[test]
fn a_row_is_searched_and_drawn_only_as_sanitised_text() {
    let a = app_of(vec![task(
        1,
        "quiet\x1b[31mRED title",
        "proj\x1b[2J",
        "H",
        1.0,
        &["t\u{9b}"],
    )]);
    assert!(!a.rows()[0].title.chars().any(char::is_control));
    let mut b = app_of(vec![task(1, "quiet\x1b[31mRED title", "p", "H", 1.0, &[])]);
    search(&mut b, "\u{1b}");
    assert!(
        b.matches().is_empty(),
        "an escape byte must not be searchable"
    );

    let buf = draw(&a, 100, 12);
    let text = all_text(&buf);
    assert!(
        text.contains("quiet[31mRED"),
        "the escape's bytes must arrive as text, not as a style:\n{text}"
    );
    let y = (0..12).find(|y| line_at(&buf, *y).contains("RED")).unwrap();
    let x = (0..100u16)
        .find(|x| buf[(*x, y)].symbol() == "R" && buf[(*x + 1, y)].symbol() == "E")
        .unwrap();
    assert_ne!(buf[(x, y)].fg, Color::Indexed(1), "the title turned red");
}

/// D312: a row carries its right edge — the running clock of this run,
/// `blocked`, the deadline — and the list a quiet label where `list`'s
/// column headings were; the gauge stays on the printed table.
#[test]
fn a_row_carries_its_edge_and_no_gauge() {
    let mut running = task(62, "Write the release notes", "work", "M", 13.5, &[]);
    running["status"] = json!("active");
    running["active_since"] = json!("2026-09-10T11:30:00Z");
    running["due"] = json!("2026-09-11T17:00:00Z");
    let mut blocked = task(61, "Waiting on legal", "work", "H", 7.0, &[]);
    blocked["blocked"] = json!(true);
    let mut later = task(60, "Book the venue", "work", "L", 2.0, &[]);
    later["due"] = json!("2026-09-11T17:00:00Z");
    let text = all_text(&draw(&app_of(vec![running, blocked, later]), 100, 12));
    let row = |needle: &str| text.lines().find(|l| l.contains(needle)).unwrap();
    assert!(row("release notes").ends_with("▶ 30m"), "{text}");
    assert!(row("legal").ends_with("blocked"), "{text}");
    assert!(row("venue").ends_with("tomorrow 17:00"), "{text}");
    assert!(
        !text.chars().any(|c| matches!(c, '▁' | '▂' | '▃' | '▄')),
        "{text}"
    );
    assert!(text.contains("TASKS") && !text.contains("DUE"), "{text}");
}

/// Every candidate is drawn with the fields that tell tasks apart, and the key
/// bar says what Enter and `s` do.
#[test]
fn every_candidate_is_drawn_with_the_fields_that_tell_them_apart() {
    let text = all_text(&draw(&app(), 100, 12));
    for needle in [
        "42",
        "Ship the v1 JSON API freeze",
        // The selected row's context: the columns the other rows leave out.
        "work.tasqx",
        "+release +api",
        "11.8",
        "55",
        "Draft README quickstart",
        "enter read",
        "s start",
    ] {
        assert!(text.contains(needle), "{needle:?} missing from:\n{text}");
    }
}

/// The marker tracks the cursor through a search, and marks one row.
#[test]
fn the_marker_sits_on_the_highlighted_task() {
    let mut a = app();
    let before = all_text(&draw(&a, 100, 12));
    assert!(
        before
            .lines()
            .any(|l| l.starts_with(" ▸") && l.contains("Ship")),
        "{before}"
    );
    a.on_key(press(KeyCode::Down));
    search(&mut a, "api");
    let after = all_text(&draw(&a, 100, 12));
    assert!(
        after
            .lines()
            .any(|l| l.starts_with(" ▸") && l.contains("Publish")),
        "{after}"
    );
    assert_eq!(
        after.lines().filter(|l| l.starts_with(" ▸")).count(),
        1,
        "{after}"
    );
}

/// The row under the cursor is emphasised by more than a glyph: its title is
/// bold, which survives `NO_COLOR` and `mono`, where the accent colour does
/// not (rule 4's reader, D76's "only what you act on is emphasized").
#[test]
fn the_cursor_row_title_is_bold_under_no_color_and_mono() {
    let nc = Caps {
        depth: ColorDepth::None,
        ansi: true,
        unicode: true,
    };
    for (caps, theme) in [(nc, "nord"), (caps(), "mono")] {
        let buf = draw(&app_with(app_tasks(), caps, theme), 100, 12);
        let (y, x) = find(&buf, "Ship");
        assert!(
            buf[(x, y)].modifier.contains(Modifier::BOLD),
            "{theme} {caps:?}"
        );
        let (y, x) = find(&buf, "Publish");
        assert!(
            !buf[(x, y)].modifier.contains(Modifier::BOLD),
            "{theme}: every row bold"
        );
    }
}

/// #205: the running task is marked apart from the cursor, on whichever row
/// it is — and (rule 4) without Unicode its mark is `*`, never the `>` the
/// cursor draws there, which was two meanings on one glyph on the terminal
/// with no colour left to tell them apart.
#[test]
fn the_running_task_is_marked_independently_of_the_cursor() {
    let mut running = task(43, "Publish API docs", "work.tasqx", "M", 6.0, &[]);
    running["status"] = json!("active");
    running["active_since"] = json!("2026-09-10T11:00:00Z");
    let tasks = vec![
        task(42, "Ship the freeze", "work.tasqx", "H", 11.8, &[]),
        running,
    ];
    let text = all_text(&draw(&app_of(tasks.clone()), 100, 12));
    let r42 = text.lines().find(|l| l.contains("Ship")).unwrap();
    let r43 = text.lines().find(|l| l.contains("Publish")).unwrap();
    assert!(r43.contains('▶'), "{r43:?}");
    assert!(!r42.contains('▶'), "{r42:?}");

    let text = all_text(&draw(&app_with(tasks, ascii(), "nord"), 100, 12));
    let r43 = text.lines().find(|l| l.contains("Publish")).unwrap();
    assert!(r43.contains('*') && !r43.contains('>'), "{r43:?}");
}

/// Without Unicode every glyph degrades: no cursor triangle, no rail glyphs,
/// no gauge, no caret — and no rule, because there is no rule at all (rule 7).
#[test]
fn a_non_unicode_terminal_gets_ascii_glyphs_and_no_rule_anywhere() {
    let mut a = app_with(app_tasks(), ascii(), "nord");
    let text = all_text(&draw(&a, 100, 12));
    for glyph in ['▸', '─', '▊', '▏', '▶', '▄', '▁', '·'] {
        assert!(
            !text.contains(glyph),
            "{glyph} leaked into ASCII mode:\n{text}"
        );
    }
    assert!(
        text.lines()
            .any(|l| l.starts_with(" > ") && l.contains("Ship")),
        "{text}"
    );
    a.on_key(press(KeyCode::Char('/')));
    let head = line_at(&draw(&a, 100, 12), 0);
    assert!(head.contains("/ _"), "no ASCII caret: {head}");
    let unicode = all_text(&draw(&app(), 100, 12));
    assert!(!unicode.contains('─'), "a rule is drawn:\n{unicode}");
}

/// An over-wide title gives way with an ellipsis and its edge stays whole
/// (D312): the deadline is never what is cut.
#[test]
fn an_over_wide_title_is_cut_with_an_ellipsis_before_its_edge() {
    let long = "VH-STD-001 ratificatie: Owner invullen, D39 STS-vraag, effective date (RC 28-7) and then some more words";
    let mut t = task(
        9,
        long,
        "qore-architecture",
        "H",
        18.5,
        &["pr-55", "vh-std"],
    );
    t["due"] = json!("2026-09-11T17:00:00Z");
    let other = task(8, "Second", "qore-architecture", "L", 1.0, &[]);
    let mut a = app_of(vec![other, t]);
    // The long one unselected, so it is the one-line row.
    a.on_key(press(KeyCode::Char('k')));
    for w in [60u16, 80, 140] {
        let text = all_text(&draw(&a, w, 12));
        let row = text.lines().find(|l| l.contains("VH-STD")).unwrap();
        if render::width(long) > w as usize - 25 {
            assert!(row.contains('…'), "{w}: {row:?}");
        }
        assert!(row.ends_with("tomorrow 17:00"), "{w}: {row:?}");
    }
}

/// #202's other half: a long project runs into TAGS with no separator.
#[test]
fn an_over_wide_project_is_truncated_with_a_visible_gap_before_tags() {
    let a = app_of(vec![task(
        9,
        "short title",
        "qore-architecture",
        "H",
        18.5,
        &["pr-55"],
    )]);
    let text = all_text(&draw(&a, 200, 12));
    let row = text.lines().find(|l| l.contains("short title")).unwrap();
    assert!(!row.contains("qore-architecture+pr-55"), "{row:?}");
}

/// pick draws no project headings, and a search matches on the project, so
/// the selected row's context names it once the list spans more than one
/// project (D312); a list of one project says nothing it already says.
#[test]
fn the_selected_row_names_its_project_when_the_list_spans_several() {
    let long = "VH-STD-001 ratificatie: Owner invullen, D39 STS-vraag, effective date (RC 28-7)";
    let one = app_of(vec![
        task(9, long, "qore-arch", "H", 18.5, &["vh-std"]),
        task(8, "Second", "qore-arch", "L", 1.0, &[]),
    ]);
    let text = all_text(&draw(&one, 80, 12));
    assert!(!text.contains("qore-arch"), "{text}");
    let two = app_of(vec![
        task(9, long, "qore-arch", "H", 18.5, &["vh-std"]),
        task(8, "Second", "home", "L", 1.0, &[]),
    ]);
    let text = all_text(&draw(&two, 80, 12));
    let context = text.lines().find(|l| l.contains("qore-arch")).unwrap();
    assert!(context.trim_start().starts_with("18.5  ·  "), "{text}");
    assert!(
        !text.contains("home"),
        "an unselected row named its project:\n{text}"
    );
}

/// At 60 columns (D120) every line is FITTED rather than clipped by the frame:
/// the test backend clips whatever overruns it, so the check is that each line
/// ends on something whole — a row on a whole column, the header on a whole
/// fact, the bar on a whole hint.
#[test]
fn at_sixty_columns_every_line_is_fitted_not_clipped() {
    let mut late = task(
        63,
        "Renew the TLS certificate for api.example.dev",
        "infra",
        "H",
        18.1,
        &["ops"],
    );
    late["due"] = json!("2026-09-08T00:00:00Z");
    let mut soon = task(
        64,
        "Ship the v2 pricing page",
        "website",
        "H",
        18.2,
        &["launch"],
    );
    soon["due"] = json!("2026-09-10T17:00:00Z");
    let mut running = task(65, "Write notes", "work", "M", 3.0, &[]);
    running["status"] = json!("active");
    running["active_since"] = json!("2026-09-10T11:00:00Z");
    let mut blocked = task(66, "Waiting", "work", "L", 1.0, &[]);
    blocked["blocked"] = json!(true);
    let mut a = app_of(vec![late, soon, running, blocked]);
    a.observe(60, 20);
    let buf = draw(&a, 60, 20);

    // Every row inside the frame with its edge whole (D312): a clip by the
    // frame would cut `! overdue` or `today 17:00` mid-word.
    for y in 3..19 {
        assert!(
            render::width(&line_at(&buf, y)) <= 59,
            "{}",
            line_at(&buf, y)
        );
    }
    let text = all_text(&buf);
    let row = |needle: &str| text.lines().find(|l| l.contains(needle)).unwrap();
    assert!(row("#63").ends_with("! overdue"), "{text}");
    assert!(row("#64").ends_with("today 17:00"), "{text}");
    assert!(row("#65").ends_with("▶ 1h"), "{text}");
    assert!(row("#66").ends_with("blocked"), "{text}");
    let labels = line_at(&buf, 2);
    assert!(labels.ends_with("by urgency"), "{labels}");
    // The header: facts drop from the right until the line fits (rule 9), so
    // it ends on a whole one.
    let head = line_at(&buf, 0);
    let last = head.rsplit(" · ").next().unwrap();
    assert!(
        ["1 overdue", "1 due today", "#65 running", "1 blocked"].contains(&last),
        "the header was clipped mid-fact: {head}"
    );
    assert!(head.contains("1 overdue"), "{head}");
    // The bar: hints are taken whole or not at all.
    let bar = line_at(&buf, 19);
    assert!(bar.ends_with("leave"), "{bar}");
}

/// The same property through the REAL render on a terminal too short for the
/// list: the marker scrolls into view, and `s` names the task it sits on.
/// Twelve rows is the floor a screen lays out at (`tui::FLOOR`), which leaves
/// seven for the list, so ten tasks outgrow it.
#[test]
fn a_list_taller_than_the_terminal_scrolls_the_marker_into_view() {
    let ten = || {
        app_of(
            (0..10)
                .map(|n| {
                    task(
                        60 + n,
                        &format!("Task{n} body"),
                        "w",
                        "M",
                        20.0 - n as f64,
                        &[],
                    )
                })
                .collect(),
        )
    };
    for presses in [0, 4, 7, 9] {
        let mut b = ten();
        b.observe(100, 12);
        for _ in 0..presses {
            b.on_key(press(KeyCode::Down));
        }
        let text = all_text(&draw(&b, 100, 12));
        let expected = format!("Task{presses} ");
        assert!(
            text.lines()
                .any(|l| l.starts_with(" ▸") && l.contains(&expected)),
            "after {presses} Down the marker on {expected} was not drawn:\n{text}"
        );
    }
    let mut a = ten();
    a.observe(100, 12);
    for _ in 0..9 {
        a.on_key(press(KeyCode::Down));
    }
    let text = all_text(&draw(&a, 100, 12));
    assert!(
        text.contains("Task9 ") && !text.contains("Task0 "),
        "{text}"
    );
    assert_eq!(
        a.on_key(press(KeyCode::Char('s'))),
        Some(Action::Start { short_id: 69 })
    );
}

/// Under the floor every screen draws the same two lines instead of a layout
/// too cramped to read (owner ruling 2026-12-20), and draws them whole.
#[test]
fn under_the_floor_the_screen_says_the_window_is_too_small() {
    for (w, h) in [(39, 20), (100, 11), (20, 5), (39, 11)] {
        let mut a = app();
        a.observe(w, h);
        let text = all_text(&draw(&a, w, h));
        assert!(text.contains("window too small"), "{w}x{h}:\n{text}");
        assert!(
            text.contains(&format!("{w}x{h} · needs 40x12")),
            "{w}x{h}:\n{text}"
        );
        assert!(
            !text.contains("Ship"),
            "{w}x{h} drew the list under the message"
        );
    }
    let mut a = app();
    a.observe(40, 12);
    assert!(!all_text(&draw(&a, 40, 12)).contains("too small"));
}

/// Painted through the theme it is handed, like every other surface.
#[test]
fn the_screen_is_painted_in_the_theme_it_is_handed() {
    let nord = draw(&app_with(app_tasks(), caps(), "nord"), 100, 12);
    let gruvbox = draw(&app_with(app_tasks(), caps(), "gruvbox"), 100, 12);
    let header = |b: &Buffer| b[(1, 0)].fg;
    assert_eq!(
        Some(header(&nord)),
        rt_style(theme::load("nord", None).role("header"), &caps()).fg
    );
    assert_ne!(
        header(&nord),
        header(&gruvbox),
        "the screen ignored the theme"
    );
}

/// Below `list`'s floors a row overflows; the frame must not cut it mid-word.
/// It is cut to the width with an ellipsis, as every other overlong line is.
#[test]
fn a_row_past_its_floors_is_cut_with_an_ellipsis() {
    let a = app();
    let buf = draw(&a, 40, 12);
    for y in 2..7 {
        let l = line_at(&buf, y);
        assert!(
            l.chars().count() < 40 || l.ends_with('…'),
            "line {y} was clipped by the frame: {l:?}"
        );
    }
}

/// The refusal sentence degrades like every other glyph on the screen.
#[test]
fn the_s_refusal_is_ascii_without_unicode() {
    let mut done = task(70, "Shipped already", "work", "M", 1.0, &[]);
    done["status"] = json!("done");
    let mut a = app_with(vec![done], ascii(), "nord");
    a.on_key(press(KeyCode::Char('s')));
    let bar = line_at(&draw(&a, 100, 12), 11);
    assert!(bar.contains("#70") && bar.is_ascii(), "{bar}");
}

/// #36: the summary walks every candidate, so it is built once per width; a
/// resize rebuilds it, and what is drawn matches a screen that never had a
/// cache.
#[test]
fn the_list_is_laid_out_once_per_width() {
    let a = app();
    let before = all_text(&draw(&a, 100, 24));
    assert_eq!(all_text(&draw(&a, 100, 24)), before);
    let narrow = all_text(&draw(&a, 60, 24));
    assert_eq!(
        narrow,
        all_text(&draw(&app(), 60, 24)),
        "a resize kept the wide fit"
    );
    assert_eq!(all_text(&draw(&a, 100, 24)), before);
}

/// D301: under slate the list sits on the canvas, the cursor row on the mint
/// band from edge to edge, and the key bar on its strip; under nord nothing
/// is painted, as before.
#[test]
fn under_slate_the_cursor_row_is_the_band_and_the_keys_a_strip() {
    let mut a = app();
    a.theme = theme::load("slate", None);
    let buf = draw(&a, 80, 24);
    let y = (0..24)
        .find(|&y| line_at(&buf, y).contains('\u{25b8}'))
        .expect("a cursor row");
    crate::tui::testing::assert_slate_ground(&buf, y, 0..80, 23);
    let nord = draw(&app(), 80, 24);
    assert_eq!(nord[(0, y)].bg, Color::Reset);
    assert_eq!(nord[(0, 23)].bg, Color::Reset);
}
