//! D318: what holds for every chart, whatever it counts.

use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::KeyCode;
use ratatui::Terminal;

use super::{
    all_panels, all_text, ascii_caps, caps, chart_body, chart_store, chart_stores, harbor_in, key,
    rgb, strings, CHARTS,
};
use crate::render;
use crate::theme::{self, Caps, ColorDepth};
use crate::tui::dashboard::chrome::interior;
use crate::tui::dashboard::model::{Dashboard, PanelId};
use crate::tui::dashboard::{render, App};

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
