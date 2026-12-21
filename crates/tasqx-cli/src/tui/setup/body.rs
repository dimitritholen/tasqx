//! The list: groups, rows, and the lines under the focused one.

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::app::{App, Row};
use super::context::{context, Part};
use super::draw::{Ground, Look};
use crate::render;
use crate::setup::Status;

pub(super) struct BodyLine {
    pub(super) line: Line<'static>,
    pub(super) ground: Ground,
}

/// Cells before a name: the cursor, the checkbox and their spaces.
pub(super) const INDENT: usize = 6;

pub(super) fn starts_group(app: &App, i: usize) -> bool {
    i == 0 || app.rows[i - 1].item.tool.id != app.rows[i].item.tool.id
}

/// The words of a state on a row. What differs or cannot be read carries a mark
/// of its own, as an overdue task does.
pub(super) fn state(status: &Status) -> String {
    match status {
        Status::Differs | Status::Unreadable(_) => format!("! {}", status.label()),
        _ => status.label().to_string(),
    }
}

/// The list's lines, and which of them are the focused row and its context.
pub(super) fn body_lines(
    app: &App,
    width: usize,
    roomy: bool,
    room: usize,
    look: &Look,
    unicode: bool,
) -> (Vec<BodyLine>, std::ops::Range<usize>) {
    let widest = |f: &dyn Fn(&Row) -> usize| app.rows.iter().map(f).max().unwrap_or(0);
    // The heading says whose item it is, so a row leaves out the `codex:` that
    // `--only` needs.
    let name_w = widest(&|r| render::width(r.item.base));
    let what_w = widest(&|r| render::width(r.item.what));
    let state_w = render::width(Status::NotInstalled.label());
    // The state is never what gives way: the few words on what an item is go
    // first, and the context line says them in full.
    let gap = width.saturating_sub(INDENT + name_w + state_w).clamp(1, 2);
    let with_what = INDENT + name_w + 2 + what_w + 3 + state_w <= width;

    let plain = |line: Line<'static>| BodyLine {
        line,
        ground: Ground::Plain,
    };
    let mut out: Vec<BodyLine> = Vec::new();
    let mut focus = 0..0;
    for (i, r) in app.rows.iter().enumerate() {
        if starts_group(app, i) {
            if roomy && i > 0 {
                out.push(plain(Line::raw("")));
            }
            out.push(plain(Line::styled(
                format!("  {}", r.item.tool.label),
                look.label,
            )));
        }
        let here = i == app.cursor;
        let marker = match (here, unicode) {
            (false, _) => "  ",
            (true, true) => "▸ ",
            (true, false) => "> ",
        };
        let mut spans = vec![
            Span::styled(marker, look.accent),
            Span::raw(if r.ticked { "[x] " } else { "[ ] " }),
            Span::styled(
                render::pad(r.item.base, name_w + gap),
                if here { look.chosen } else { Style::default() },
            ),
        ];
        if with_what {
            spans.push(Span::styled(
                render::pad(r.item.what, what_w + 3),
                look.muted,
            ));
        }
        spans.push(Span::styled(
            state(&r.status),
            match r.status {
                Status::Differs | Status::Unreadable(_) => look.warn,
                Status::NotInstalled => Style::default(),
                Status::Installed | Status::Current => look.muted,
            },
        ));
        if here {
            focus.start = out.len();
        }
        out.push(BodyLine {
            line: Line::from(spans),
            ground: Ground::Row(i),
        });
        if here {
            let mut said = context(r, r.ticked, width, unicode);
            // Where it goes is what a short window leaves out.
            if said.len() > room {
                said.retain(|(part, _)| *part != Part::Target);
            }
            for (part, text) in said {
                let style = match part {
                    Part::Loud => look.warn_on,
                    _ => look.plain_on,
                };
                out.push(BodyLine {
                    line: Line::from(vec![
                        Span::raw(" ".repeat(INDENT)),
                        Span::styled(text, style),
                    ]),
                    ground: Ground::Context,
                });
            }
            focus.end = out.len();
        }
    }
    (out, focus)
}
