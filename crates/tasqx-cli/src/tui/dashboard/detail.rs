//! The card over the dashboard.

use ratatui::layout::Rect;
use ratatui::style::Style as RtStyle;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use ratatui::{symbols, Frame};

use super::model;
use crate::render;
use crate::theme::{Caps, Theme};
use crate::tui::rt_style;

/// #228.11: `draw_overlay` with a scroll offset, for the detail card, whose
/// annotations can run past the screen. The `?` help no longer draws as an
/// overlay at all (D302: `tui::help` takes the frame and scrolls itself), so
/// this stays a thin wrapper rather than a second implementation.
fn draw_overlay_scrolled(
    lines: Vec<Line>,
    scroll: usize,
    area: Rect,
    theme: &Theme,
    caps: &Caps,
    frame: &mut Frame,
) -> usize {
    let visible = area.height.saturating_sub(2) as usize;
    if lines.len() <= visible || visible == 0 {
        draw_overlay(lines, area, theme, caps, frame);
        return 0;
    }
    let max_scroll = lines.len() - visible;
    let offset = scroll.min(max_scroll);
    let window: Vec<Line> = lines.into_iter().skip(offset).take(visible).collect();
    draw_overlay(window, area, theme, caps, frame);
    max_scroll
}

/// Draw `lines` as a centred, bordered box over `area`.
fn draw_overlay(lines: Vec<Line>, area: Rect, theme: &Theme, caps: &Caps, frame: &mut Frame) {
    let muted = rt_style(theme.role("muted"), caps);
    // Wide enough for the longest line it actually holds. A fixed width cut
    // `focus a panel (or place it in the analytics slot)` mid-word at EVERY
    // terminal size, so no window ever revealed the tail.
    let widest = lines
        .iter()
        .map(|l| render::width(&l.to_string()))
        .max()
        .unwrap_or(0) as u16;
    let w = (widest + 4).min(area.width);
    let h = (lines.len() as u16 + 2).min(area.height);
    let x = (area.width - w) / 2;
    let y = (area.height.saturating_sub(h)) / 2;
    let rect = Rect::new(x, y, w, h);
    frame.render_widget(ratatui::widgets::Clear, rect);
    // `Clear` resets the cells to the terminal's own ground; the box is
    // drawn on the theme's (D301).
    crate::tui::Surface::of(theme, caps).paint_canvas_at(frame, rect);
    // A BORDER, not just a cleared rectangle. Without one the overlay reads as
    // the dashboard having come apart: the panels around it keep their rules,
    // and the blank region in the middle looks like damage rather than like
    // something drawn on top.
    let set = if caps.unicode {
        symbols::border::PLAIN
    } else {
        symbols::border::Set {
            top_left: "+",
            top_right: "+",
            bottom_left: "+",
            bottom_right: "+",
            vertical_left: "|",
            vertical_right: "|",
            horizontal_top: "-",
            horizontal_bottom: "-",
        }
    };
    let block = Block::bordered().border_set(set).border_style(muted);
    let inner = block.inner(rect).width as usize;
    // Cut to the box, not clipped by it: a card holds an annotation body
    // nobody wrote to fit, and ratatui's own clip would lose the ellipsis
    // that says something was cut.
    let body: Vec<Line> = lines
        .iter()
        .map(|l| Line::raw(render::truncate(&l.to_string(), inner, caps.unicode)))
        .collect();
    frame.render_widget(Paragraph::new(body).block(block), rect);
}

/// The detail overlay: one `task.get`, and the `depends_on` that is the only
/// answer BLOCKED has ever been able to give. Returns how far it can scroll.
pub(super) fn draw_detail(
    card: &model::TaskDetail,
    scroll: usize,
    area: Rect,
    theme: &Theme,
    caps: &Caps,
    frame: &mut Frame,
) -> usize {
    let accent = rt_style(theme.role("accent"), caps);
    let muted = rt_style(theme.role("muted"), caps);
    let header = rt_style(theme.role("header"), caps);
    let danger = rt_style(theme.role("danger"), caps);
    let plain = RtStyle::default();
    let dash = "—";

    // The running marker is NOW's, reused rather than invented: one glyph means
    // "the timer is on this" everywhere on the screen.
    let running = if card.active_since.is_some() {
        if caps.unicode {
            "▶ "
        } else {
            "> "
        }
    } else {
        ""
    };
    let mut lines = vec![Line::from(vec![
        Span::styled(
            running.to_string(),
            rt_style(theme.role("timer.active"), caps),
        ),
        Span::styled(format!("#{} ", card.short_id), accent),
        Span::styled(card.title().to_string(), header),
    ])];

    let mut facts = vec![
        card.project().unwrap_or(dash).to_string(),
        card.status.as_str().to_string(),
    ];
    if let Some(p) = card.priority {
        facts.push(p.as_str().to_string());
    }
    facts.push(format!("urgency {:.1}", card.urgency));
    lines.push(Line::from(Span::styled(
        format!("  {}", facts.join(" · ")),
        muted,
    )));

    // The reason this overlay exists. It is drawn before the dates, and in
    // `danger`, because a reader who pressed ⏎ on a BLOCKED row asked exactly
    // one question.
    // D145: blocked is exactly `unmet_blockers` non-empty, so a satisfied
    // edge draws nothing. `blocked` with that list empty is an older daemon
    // that does not send it; `show`'s blocked row falls back to `depends_on`
    // the same way (render.rs).
    let blockers = if !card.unmet_blockers().is_empty() {
        card.unmet_blockers()
    } else if card.blocked {
        card.depends_on()
    } else {
        &[]
    };
    if !blockers.is_empty() {
        let ids: Vec<String> = blockers.iter().map(|n| format!("#{n}")).collect();
        lines.push(Line::from(vec![
            Span::styled("  blocked by ".to_string(), danger),
            Span::styled(ids.join(" "), accent),
        ]));
    } else if card.blocked {
        // `blocked` and no edges at all is not a contradiction to hide: D11
        // computes it, and a reader looking at a BLOCKED row deserves to be
        // told the panel and the task disagree rather than shown a card with
        // a gap.
        lines.push(Line::from(Span::styled(
            "  blocked, with no dependency recorded".to_string(),
            danger,
        )));
    }

    let when = |t: Option<jiff::Timestamp>| {
        t.map(|t| t.to_zoned(jiff::tz::TimeZone::UTC).date().to_string())
            .unwrap_or_else(|| dash.to_string())
    };
    lines.push(Line::from(Span::styled(
        format!(
            "  due {}   scheduled {}   wait {}",
            when(card.due),
            when(card.scheduled),
            when(card.wait)
        ),
        muted,
    )));
    let est = card
        .estimate_secs
        .map(tasqx_core::markdown::dur_compact)
        .unwrap_or_else(|| dash.to_string());
    lines.push(Line::from(Span::styled(
        format!(
            "  est {est}   tracked {}",
            tasqx_core::markdown::dur_compact(card.tracked_secs)
        ),
        muted,
    )));
    // `completed` where there is one, `modified` where there is not: a closed
    // task's last edit is rarely the fact anybody wants, and an open task has no
    // completion date to show. Both are on the card because both are on
    // `task.get`, and a field fetched and never drawn is a field the reader was
    // told nothing about.
    let last = match card.completed {
        Some(t) => format!("completed {}", when(Some(t))),
        None => format!("modified {}", when(Some(card.modified))),
    };
    lines.push(Line::from(Span::styled(
        format!("  created {}   {last}", when(Some(card.created))),
        muted,
    )));
    if let Some(r) = card.recurrence() {
        lines.push(Line::from(Span::styled(format!("  repeats {r}"), muted)));
    }
    if !card.tags().is_empty() {
        lines.push(Line::from(vec![
            Span::styled("  tags ".to_string(), muted),
            Span::styled(card.tags().join("  "), plain),
        ]));
    }

    // Newest last, which is the order they were written and the order every
    // other surface in this program prints them.
    //
    // #228.11: every annotation used to be ONE `Line`, cut at the frame width
    // with `…` — and the answer to "why is this blocked" usually lives in the
    // half of the sentence that got cut. Wrapped instead: `body_width` is
    // chosen before `draw_overlay` ever sees these lines (it sizes the box
    // to the widest line it is HANDED, not the other way around), so the
    // wrap width has to be picked here, from the same `area` the box will
    // eventually fit inside.
    if !card.annotations().is_empty() {
        lines.push(Line::from(Span::styled(String::new(), muted)));
        let body_width = detail_wrap_width(area.width);
        for n in card.annotations() {
            let stamp = n
                .created
                .map(|t| t.to_zoned(jiff::tz::TimeZone::UTC).date().to_string())
                .unwrap_or_else(|| dash.to_string());
            let prefix = format!("  {stamp}  ");
            let indent = " ".repeat(render::width(&prefix));
            let wrapped = wrap_text(&n.body, body_width.saturating_sub(render::width(&prefix)));
            let mut rows = wrapped.into_iter();
            if let Some(first) = rows.next() {
                lines.push(Line::from(vec![
                    Span::styled(prefix.clone(), muted),
                    Span::styled(first, plain),
                ]));
            } else {
                // An empty body still gets its stamp, rather than vanishing.
                lines.push(Line::from(Span::styled(prefix.clone(), muted)));
            }
            for cont in rows {
                lines.push(Line::from(vec![
                    Span::raw(indent.clone()),
                    Span::styled(cont, plain),
                ]));
            }
        }
    }

    draw_overlay_scrolled(lines, scroll, area, theme, caps, frame)
}

/// The width annotation bodies wrap to, given the terminal's actual width —
/// generous enough to read comfortably, capped so a wide terminal does not
/// stretch the overlay edge to edge.
fn detail_wrap_width(area_width: u16) -> usize {
    (area_width.saturating_sub(6) as usize).clamp(20, 76)
}

/// Word-wrap `text` to `width` columns. A word longer than `width` on its own
/// is kept whole rather than sliced mid-word — an overlong URL or id reads
/// better spilling past the frame edge than butchered into fragments.
fn wrap_text(text: &str, width: usize) -> Vec<String> {
    if width == 0 {
        return vec![text.to_string()];
    }
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let extra = if cur.is_empty() { 0 } else { 1 };
        if !cur.is_empty() && render::width(&cur) + extra + render::width(word) > width {
            lines.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() || lines.is_empty() {
        lines.push(cur);
    }
    lines
}
