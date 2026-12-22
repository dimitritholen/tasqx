//! The row both screens draw, at every width and in every script.

use jiff::Timestamp;
use ratatui::text::Line;
use serde_json::{json, Value};
use unicode_segmentation::UnicodeSegmentation;

use super::context::context;
use super::facts::Edge;
use super::title::wrap;
use super::*;
use crate::theme::Caps;

fn at(s: &str) -> Timestamp {
    s.parse().unwrap()
}

fn ferry() -> Value {
    json!({
        "short_id": 42,
        "title": "Keep the last ferry timetable available offline when the harbor connection drops",
        "status": "pending",
        "priority": "H",
        "urgency": 13.5,
        "estimate": "PT2H",
        "tags": ["mobile", "offline"],
        "due": "2026-09-16T17:00:00Z",
    })
}

fn text(lines: &[(Line<'static>, Ground)]) -> Vec<String> {
    lines
        .iter()
        .map(|(l, _)| l.spans.iter().map(|s| s.content.as_ref()).collect())
        .collect()
}

fn fit(width: usize, cols: Columns) -> Fit {
    Fit {
        width,
        cols,
        title_lines: 4,
        context: true,
        project: false,
    }
}

fn look() -> Look {
    Look::of(
        &crate::theme::builtin(crate::theme::DEFAULT_THEME).unwrap(),
        &Caps::PLAIN,
    )
}

/// #71: the clock is this run's, from `active_since`, not the stored
/// tracked total — a first run started at 11:48 reads 12 minutes at
/// 12:00 with nothing tracked before it, and a task with hours tracked
/// from earlier runs still reads 12 minutes.
#[test]
fn the_running_clock_counts_this_run_from_active_since() {
    let now = at("2026-09-16T12:00:00Z");
    for tracked in ["PT0S", "PT12M", "PT5H"] {
        let mut v = ferry();
        v["status"] = json!("active");
        v["active_since"] = json!("2026-09-16T11:48:00Z");
        v["tracked"] = json!(tracked);
        let f = Facts::from_json(&v, now);
        assert_eq!(f.edge(), &Edge::Running(12 * 60), "tracked {tracked}");
        assert_eq!(f.edge().text(false), "* 12m");
        assert_eq!(f.edge().text(true), "▶ 12m");
        assert_eq!(
            context(&f, 200, false, true),
            "Running 12m  ·  since 11:48 UTC  ·  due today 17:00  ·  2h"
        );
    }
}

/// A clock that ran backwards (a pinned or skewed `now` before the
/// start) reads zero rather than a negative span.
#[test]
fn a_start_after_now_reads_zero() {
    let mut v = ferry();
    v["active_since"] = json!("2026-09-16T12:05:00Z");
    let f = Facts::from_json(&v, at("2026-09-16T12:00:00Z"));
    assert_eq!(f.edge(), &Edge::Running(0));
}

/// #65: an unselected row is one line, the title cut to its column and
/// the edge whole at the right; the selected row wraps the whole title
/// and puts urgency, estimate and tags under it. The priority stays the
/// letter beside the ID and is not said twice (task #153).
#[test]
fn only_the_selected_row_wraps_and_its_context_follows() {
    let now = at("2026-09-16T12:00:00Z");
    let f = Facts::from_json(&ferry(), now);
    let cols = Columns::of([&f]);
    assert_eq!(
        cols,
        Columns {
            id_w: 3,
            edge_w: 11,
            project_w: 0
        }
    );
    let fit = fit(76, cols);
    let plain = text(&lines(&f, false, false, &fit, &look(), true));
    assert_eq!(plain.len(), 1);
    assert_eq!(cells(&plain[0]), 76);
    assert!(plain[0].ends_with("  today 17:00"), "{plain:?}");
    assert!(
        plain[0].starts_with("  #42 H Keep the last ferry"),
        "{plain:?}"
    );
    assert!(plain[0].contains('…'), "{plain:?}");

    let sel = text(&lines(&f, true, true, &fit, &look(), false));
    assert_eq!(
        sel,
        [
            "> #42 H Keep the last ferry timetable available offline when     today 17:00",
            "        the harbor connection drops                            ",
            "        13.5  -  2h estimate  -  +mobile +offline",
        ]
    );
    assert_eq!(height(&f, true, &fit), 3);
    assert_eq!(height(&f, false, &fit), 1);
}

/// The edge is a whole deadline, timer or state at every reference size,
/// and IDs and titles start in the same column on every row.
#[test]
fn the_edge_is_never_clipped_and_titles_align() {
    let now = at("2026-09-16T12:00:00Z");
    let mut late = ferry();
    late["short_id"] = json!(7);
    late["due"] = json!("2026-09-15T12:00:00Z");
    let mut stuck = ferry();
    stuck["short_id"] = json!(105);
    stuck["blocked"] = json!(true);
    let rows: Vec<Facts> = [ferry(), late, stuck]
        .iter()
        .map(|v| Facts::from_json(v, now))
        .collect();
    let cols = Columns::of(&rows);
    for width in [52, 76, 116] {
        let fit = fit(width, cols);
        let drawn: Vec<String> = rows
            .iter()
            .map(|f| text(&lines(f, false, false, &fit, &look(), true)).remove(0))
            .collect();
        assert!(drawn[0].ends_with("today 17:00"), "{drawn:?}");
        assert!(drawn[1].ends_with("  ! overdue"), "{drawn:?}");
        assert!(drawn[2].ends_with("    blocked"), "{drawn:?}");
        for d in &drawn {
            assert_eq!(cells(d), width, "{d:?}");
            assert_eq!(d.find("Keep"), drawn[0].find("Keep"), "{drawn:?}");
        }
    }
}

/// A title in wide characters with combining marks, and no spaces to
/// wrap on, stays inside its cells on every line and loses no grapheme.
#[test]
fn wide_and_combining_titles_stay_within_their_cells() {
    let now = at("2026-09-16T12:00:00Z");
    let title =
        "東京港の最終フェリー時刻表をオフラインでも読めるようにする — cafe\u{301} nai\u{308}ve";
    let mut v = ferry();
    v["title"] = json!(title);
    let f = Facts::from_json(&v, now);
    let cols = Columns::of([&f]);
    for width in [52, 76] {
        let fit = fit(width, cols);
        let sel = text(&lines(&f, true, true, &fit, &look(), true));
        for line in &sel {
            assert!(cells(line) <= width, "{width}: {line:?}");
        }
        let (title_w, _) = fit.title_w();
        let joined: String = title_lines(title, title_w, 9, true).concat();
        assert_eq!(
            joined.replace(' ', ""),
            title.replace(' ', ""),
            "a grapheme was lost or split at {width}"
        );
        let plain = text(&lines(&f, false, false, &fit, &look(), true));
        assert_eq!(cells(&plain[0]), width);
    }
}

/// The row's lines drawn into a buffer wider than the row, as the screens
/// draw them, so a line that overflows shows up past `width`.
fn painted(drawn: &[(Line<'static>, Ground)], width: usize) -> ratatui::buffer::Buffer {
    let area = ratatui::layout::Rect::new(0, 0, width as u16 + 12, drawn.len() as u16);
    let mut buf = ratatui::buffer::Buffer::empty(area);
    for (y, (line, _)) in drawn.iter().enumerate() {
        buf.set_line(0, y as u16, line, area.width);
    }
    buf
}

fn cells_of(buf: &ratatui::buffer::Buffer, y: u16, from: u16, to: u16) -> String {
    (from..to).map(|x| buf[(x, y)].symbol()).collect()
}

/// Review round 1 (blocker): the row measured whole strings, where
/// `unicode-width` reads lam–alef as one ligature cell, but the buffer
/// draws grapheme by grapheme, two cells. A title of them was padded as
/// if it were half its width, so it ran over the edge and lost half its
/// text. Every row is measured, wrapped, cut and padded the way the
/// buffer draws it, and the edge sits whole in the row's last cells.
#[test]
fn a_mixed_width_lam_alef_title_keeps_its_edge_whole_in_the_buffer() {
    let now = at("2026-09-16T12:00:00Z");
    let title = format!("{} 東京港 ferry {} café", "لا".repeat(30), "لا لا ".repeat(8));
    let mut v = ferry();
    v["title"] = json!(title);
    let f = Facts::from_json(&v, now);
    let cols = Columns::of([&f]);
    for width in [40usize, 60, 76, 116] {
        let fit = fit(width, cols);
        for selected in [false, true] {
            let drawn = lines(&f, selected, selected, &fit, &look(), true);
            let buf = painted(&drawn, width);
            let w = width as u16;
            let edge = cells_of(&buf, 0, w - 11, w);
            assert_eq!(edge, "today 17:00", "{width} selected={selected}");
            for y in 0..drawn.len() as u16 {
                let past = cells_of(&buf, y, w, w + 12);
                assert_eq!(past.trim(), "", "{width}: line {y} ran past its row");
            }
        }
        let (title_w, _) = fit.title_w();
        let joined: String = title_lines(&title, title_w, 99, true).concat();
        assert_eq!(
            joined.replace(' ', ""),
            title.replace(' ', ""),
            "a grapheme was lost at {width}"
        );
        for l in title_lines(&title, title_w, 99, true) {
            assert!(cells(&l) <= title_w, "{width}: {l:?}");
        }
    }
}

/// Review round 2: words were split with `split_whitespace` before the
/// graphemes were read, so a space carrying a combining mark (U+0020
/// U+0301, one cluster) was cut in two. The mark started the next line
/// alone, a zero-width cluster the buffer drops, and the accent vanished
/// from the continuation. A break is now a cluster that is only white
/// space, so the space and its mark stay one unit.
#[test]
fn a_space_carrying_a_combining_mark_is_not_a_word_break() {
    let now = at("2026-09-16T12:00:00Z");
    let title = "Ferry abcdefghijklmnopq \u{301}x";
    let mut v = ferry();
    v["title"] = json!(title);
    let f = Facts::from_json(&v, now);
    let cols = Columns::of([&f]);
    for width in 30usize..=60 {
        let fit = fit(width, cols);
        let drawn = lines(&f, true, true, &fit, &look(), true);
        let buf = painted(&drawn, width);
        let symbols: String = (0..drawn.len() as u16)
            .map(|y| cells_of(&buf, y, 0, width as u16))
            .collect();
        assert!(
            symbols.contains(" \u{301}") && symbols.contains('x'),
            "{width}: the accent was lost: {:?}",
            text(&drawn)
        );
    }
}

/// Review round 1: a title with no spaces was measured whole once per
/// line it made, and every line was built before the budget cut them.
/// The walk reads each grapheme cluster once and stops at the last line
/// it may show: for 200,000 CJK characters at 40 cells and four lines it
/// reads the 80 it shows, a line's worth of lookahead and the one that
/// overflowed, not the 200,000. Counted rather than timed: a clock bound
/// failed on a loaded debug runner (187 ms), and a count cannot.
#[test]
fn a_long_unbroken_title_is_walked_once_and_only_as_far_as_it_shows() {
    let title = "港".repeat(200_000);
    let (got, read) = wrap(&title, 40, 4, true);
    assert_eq!(got.len(), 4);
    assert!(got[3].ends_with('…'), "{got:?}");
    assert!(got.iter().all(|l| cells(l) <= 40), "{got:?}");
    let shown: usize = got.iter().map(|l| l.graphemes(true).count()).sum();
    assert!(
        read <= shown + 40 + 1,
        "read {read} clusters to show {shown}"
    );
    // Words and spaces alike: a long title of short words stops too.
    let words = "ferry ".repeat(50_000);
    let (got, read) = wrap(&words, 40, 4, true);
    assert_eq!(got.len(), 4);
    let shown: usize = got.iter().map(|l| l.graphemes(true).count()).sum();
    assert!(
        read <= shown + 40 + 1,
        "read {read} clusters to show {shown}"
    );
}

/// The wall-clock figure behind the count above, kept out of the suite:
/// `cargo test -p tasqx-cli --release -- --ignored wrap_timing --nocapture`.
#[test]
#[ignore = "benchmark, not a check: run it by hand"]
fn wrap_timing() {
    let title = "港".repeat(200_000);
    let started = std::time::Instant::now();
    for _ in 0..100 {
        std::hint::black_box(wrap(std::hint::black_box(&title), 40, 4, true));
    }
    eprintln!("wrap: {:?} per call", started.elapsed() / 100);
}

/// A redraw measures the clock again from `active_since`, and a clock
/// that has grown past the edge column it was measured into (`59m` to
/// `1h01`) widens the column rather than pushing the row past its width.
#[test]
fn a_retimed_clock_moves_and_widens_its_column() {
    let mut v = ferry();
    v.as_object_mut().unwrap().remove("due");
    v["active_since"] = json!("2026-09-16T11:00:00Z");
    let mut f = Facts::from_json(&v, at("2026-09-16T11:59:00Z"));
    let mut cols = Columns::of([&f]);
    assert_eq!(cols.edge_w, cells("▶ 59m"));
    f.retime(at("2026-09-16T12:01:00Z"));
    assert_eq!(f.edge(), &Edge::Running(61 * 60));
    cols.widen(&f);
    let row = text(&lines(&f, false, false, &fit(60, cols), &look(), true)).remove(0);
    assert!(row.ends_with("  ▶ 1h01"), "{row:?}");
    assert_eq!(cells(&row), 60, "{row:?}");
}

/// The rest of a word broken at the edge keeps filling its line: the
/// words after it join it rather than starting a line of their own.
#[test]
fn the_rest_of_a_broken_word_is_filled_like_any_line() {
    let lines = title_lines("東京港の最終フェリー時刻表 — café naïve", 12, 9, true);
    assert_eq!(
        lines,
        ["東京港の最終", "フェリー時刻", "表 — café", "naïve"]
    );
    for l in &lines {
        assert!(cells(l) <= 12, "{l:?}");
    }
}

/// A title longer than the lines it is given ends in an ellipsis, so a
/// cut is never mistaken for the end.
#[test]
fn a_title_past_its_line_budget_ends_in_an_ellipsis() {
    let lines = title_lines("one two three four five six seven", 9, 2, true);
    assert_eq!(lines.len(), 2);
    assert!(lines[1].ends_with('…'), "{lines:?}");
    assert!(cells(&lines[1]) <= 9);
}

/// The context line drops whole units before cutting, the tags first,
/// and shortens `2h estimate` to `2h` before dropping anything.
#[test]
fn the_context_line_shortens_then_drops_whole_units() {
    let f = Facts::from_json(&ferry(), at("2026-09-16T12:00:00Z"));
    assert_eq!(
        context(&f, 60, false, true),
        "13.5  ·  2h estimate  ·  +mobile +offline"
    );
    assert_eq!(
        context(&f, 40, false, true),
        "13.5  ·  2h  ·  +mobile +offline"
    );
    assert_eq!(context(&f, 20, false, true), "13.5  ·  2h");
    let mut v = ferry();
    v["active_since"] = json!("2026-09-16T11:48:00Z");
    let f = Facts::from_json(&v, at("2026-09-16T12:00:00Z"));
    assert_eq!(
        context(&f, 40, false, true),
        "Running 12m  ·  due 17:00  ·  2h"
    );
}

/// The project joins the context only where the list asks for it, and is
/// dropped before the urgency figure when the line runs short.
#[test]
fn the_project_is_named_only_where_the_list_asks() {
    let mut v = ferry();
    v["project"] = json!("harbor");
    let f = Facts::from_json(&v, at("2026-09-16T12:00:00Z"));
    assert!(!context(&f, 200, false, true).contains("harbor"));
    assert_eq!(
        context(&f, 200, true, true),
        "13.5  ·  2h estimate  ·  +mobile +offline  ·  harbor"
    );
    assert_eq!(context(&f, 20, true, true), "13.5  ·  2h");
}

/// The style the context line's urgency is drawn in, marked or not.
fn urgency_style(theme: &crate::theme::Theme, u: f64, marked: bool) -> ratatui::style::Style {
    let mut task = ferry();
    task["urgency"] = json!(u);
    let f = Facts::from_json(&task, at("2026-09-16T12:00:00Z"));
    let caps = Caps {
        depth: crate::theme::ColorDepth::Truecolor,
        ansi: true,
        unicode: true,
    };
    let fit = fit(100, Columns::of(std::slice::from_ref(&f)));
    let rows = lines(&f, true, marked, &fit, &Look::of(theme, &caps), true);
    let words = format!("{u:.1}");
    let (line, _) = rows.last().unwrap();
    line.spans
        .iter()
        .find(|s| s.content == words)
        .unwrap()
        .style
}

/// Task #160: urgency 12 and over is bold in every theme, as `list` draws it.
/// `mono` has no ramp and drew it plain, and a ramp of one colour was only
/// ever read at its low end.
#[test]
fn the_top_urgency_band_is_bold_on_the_context_line_in_every_theme() {
    use ratatui::style::Modifier;
    let one = crate::tui::tests::slate_with("urgency.ramp = [\"#ffb49a\"]\n");
    assert_eq!(one.ramp().len(), 1);
    let named = ["mono", "nord", "slate", "slate-light"];
    let mut themes: Vec<_> = named.map(|n| crate::theme::builtin(n).unwrap()).into();
    themes.push(one);
    for theme in &themes {
        for marked in [true, false] {
            for (u, bold) in [(0.0, false), (11.9, false), (12.0, true), (18.1, true)] {
                let style = urgency_style(theme, u, marked);
                let at = format!("{} {u} marked {marked}: {style:?}", theme.name);
                assert_eq!(style.add_modifier.contains(Modifier::BOLD), bold, "{at}");
            }
        }
    }
}

/// D359: a running task without progress says that instead of its clock, in
/// words on the edge and with whoever else holds it on the line below, and a
/// redraw keeps it.
#[test]
fn a_task_without_progress_says_so_on_the_edge_and_below() {
    let now = at("2026-09-16T12:00:00Z");
    let mut v = ferry();
    v["status"] = json!("active");
    v["active_since"] = json!("2026-09-13T09:00:00Z");
    v["stalled_since"] = json!("2026-09-13T10:00:00Z");
    v["claimed_by"] = json!("agent-b");
    let mut f = Facts::from_json(&v, now);
    f.retime(now);
    assert_eq!(f.edge().text(true), "▷ stalled 3d");
    assert_eq!(f.edge().text(false), "~ stalled 3d");
    assert_eq!(
        context(&f, 200, false, true),
        "No progress for 3 days  ·  claimed by agent-b  ·  due today 17:00  ·  2h"
    );
    assert_eq!(
        context(&f, 45, false, true),
        "No progress 3d  ·  claimed by agent-b"
    );
}
