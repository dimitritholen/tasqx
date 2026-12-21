//! The memory browser's header line.

use ratatui::layout::Rect;
use ratatui::style::Style as RtStyle;
use ratatui::text::Span;
use ratatui::Frame;

use crate::render;
use crate::tui::list::Mode;
use crate::tui::memory::App;
use crate::tui::{self, line_at};

/// `4 docs`.
pub(super) fn counted(n: usize) -> String {
    format!("{n} {}", if n == 1 { "doc" } else { "docs" })
}

pub(super) fn draw_head(app: &App, sty: &dyn Fn(&str) -> RtStyle, frame: &mut Frame, area: Rect) {
    // One line: the name of the screen, then either what the list holds or
    // the query and how much of the list it kept (rule 8: say what the reader
    // cannot count, and only the facts that are there). The query lives here
    // rather than on a line of its own, so the list does not move when a
    // search opens and does not sit under empty rows when none is open.
    let total = app.docs.len();
    let room = (area.width as usize).saturating_sub(1 + 6 + 3);
    let scope = app.scope.as_ref().map(|p| format!("project {p}"));
    let mut head = vec![
        Span::raw(" "),
        Span::styled("memory".to_string(), sty("header")),
        Span::raw("   "),
    ];
    if app.ls.mode == Mode::Search || !app.ls.query.is_empty() {
        // `pick`'s search line too: one function fits both, and the count
        // never gives way (D124).
        head.extend(tui::search_spans(
            &tui::SearchLine {
                filter: scope.as_deref().unwrap_or(""),
                query: &app.ls.query,
                searching: app.ls.mode == Mode::Search,
                kept: app.ls.matches.len(),
                total,
            },
            room,
            sty("accent"),
            sty("muted"),
            app.unicode,
        ));
    } else {
        let mut facts = vec![counted(total)];
        match (scope, app.projects()) {
            (Some(p), _) => facts.push(p),
            (None, 0) => {}
            (None, 1) => facts.push("1 project".to_string()),
            (None, n) => facts.push(format!("{n} projects")),
        }
        if let Some(first) = app.docs.first() {
            facts.push(format!("newest {}", first.updated));
        }
        let facts = facts.join(if app.unicode { " · " } else { " - " });
        head.push(Span::styled(
            render::truncate(&facts, room, app.unicode),
            sty("table.label"),
        ));
    }
    line_at(frame, area, area.y, area.x, head);
}
