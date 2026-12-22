//! The list of settings, with the help or the open values of the selected one.

use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::listing::{Listing, Look};
use super::screen::Page;
use super::{App, Mode, Row};
use crate::columns::{self, Column};
use crate::config::{Home, Kind, Setting};
use crate::render;
use crate::tui::first_visible;
use crate::tui::task_row::Ground;

/// Whether the row's value came off this run's command line. `--theme` also
/// outranks a preview, so with it the screen does not change under the cursor.
pub(super) fn held_by_flag(row: &Row) -> bool {
    row.setting.flag == Some(row.source.as_str())
}

pub(super) fn shown_value(row: &Row) -> &str {
    if row.value.is_empty() {
        "(unset)"
    } else {
        &row.value
    }
}

/// Where to set a setting this screen has no editor for.
pub(super) fn set_with(s: &Setting) -> String {
    format!("set it with `tasqx config set {} <value>`", s.key)
}

/// Whether Enter does something to the row: a yes/no to flip, or a closed set
/// of values to choose from.
fn editable(row: &Row) -> bool {
    row.setting.home != Home::Store && (row.setting.kind == Kind::Bool || !row.choices.is_empty())
}

/// The settings, their values and the layer each came from.
///
/// The columns are fitted by [`columns::fit`] to the rows about to be drawn.
/// The value column was a fixed 22 cells that `render::pad` never cut, so a
/// panel list ran into its own source: `effortconfig.toml` (#132). A value is
/// cut only when the window cannot hold it, and a source is whole or absent;
/// the selected row then says both in full underneath.
pub(super) fn settings_page(app: &App, look: &Look, area: Rect) -> Page {
    // The labels take the first line.
    let height = (area.height as usize).saturating_sub(1).max(1);
    let sty = look.sty;
    const HEADS: [&str; 3] = ["SETTING", "VALUE", "SOURCE"];
    let widest = |head: &str, cell: fn(&Row) -> &str| {
        app.rows
            .iter()
            .map(|r| render::width(cell(r)))
            .chain([render::width(head)])
            .max()
            .unwrap_or(0)
    };
    let source_w = widest(HEADS[2], |r| &r.source);
    let cols = columns::fit(
        &[
            Column::fixed(widest(HEADS[0], |r| r.setting.key)),
            Column::shrinks(widest(HEADS[1], shown_value), 12),
            Column::drops(source_w, source_w),
        ],
        // A margin and the marker on the left, a margin on the right.
        (area.width as usize).saturating_sub(4),
    );
    let cells = |texts: [&str; 3], styles: [Style; 3]| {
        let mut spans = Vec::new();
        for ((text, w), style) in texts.iter().zip(&cols).zip(styles) {
            if *w > 0 {
                let cut = render::truncate(text, *w, look.unicode);
                spans.push(Span::styled(render::pad(&cut, *w), style));
                spans.push(Span::raw(" ".repeat(columns::GAP)));
            }
        }
        spans
    };

    let label = sty("table.label");
    let mut head = vec![Span::raw("   ")];
    head.extend(cells(HEADS, [label; 3]));

    let mut list = Listing::new();
    let mut picked = None;
    for (i, row) in app.rows.iter().enumerate() {
        let first = list.begin();
        let selected = i == app.selected;
        // One marker on the screen: with the values open it is on a value,
        // and the setting they belong to is only bold.
        let marked = selected && app.mode == Mode::Browse;
        let key = if marked {
            look.chosen
        } else if selected {
            sty("header")
        } else {
            sty("project")
        };
        // Dimmed where Enter changes nothing, so it reads before the press.
        let value = match (marked, editable(row)) {
            (true, _) => look.chosen,
            (false, true) => Style::default(),
            (false, false) => sty("muted"),
        };
        let mut spans = vec![
            Span::raw(" "),
            Span::styled(look.marker(marked), sty("accent")),
        ];
        spans.extend(cells(
            [row.setting.key, shown_value(row), &row.source],
            [key, value, sty("muted")],
        ));
        list.push(
            spans,
            if marked {
                Ground::Selected
            } else {
                Ground::Plain
            },
        );
        if !selected {
            continue;
        }
        list.mark = first;
        if render::width(shown_value(row)) > cols[1] {
            // A list breaks after a comma, never inside a name.
            let whole = format!("Value: {}", row.value);
            let room = (area.width as usize).saturating_sub(6);
            let pieces = whole.split_inclusive(',').map(|p| ("", p));
            for line in render::wrap_pieces(pieces, room) {
                list.explain(&line, 5, area.width, look);
            }
        }
        if cols[2] == 0 {
            list.explain(&format!("Source: {}", row.source), 5, area.width, look);
        }
        match app.mode {
            Mode::Pick { cursor } => {
                list.explain(&pick_help(app), 5, area.width, look);
                // The setting's own line, with the value in force, and two
                // values stay on screen however much is said above them.
                let most = first + height.saturating_sub(2).max(1);
                if list.lines.len() > most {
                    list.lines.truncate(most);
                    if let Some((last, _)) = list.lines.last_mut() {
                        last.push_span(Span::raw(if look.unicode { "…" } else { "..." }));
                    }
                }
                let current = row.choices.iter().position(|c| *c == row.value);
                let room = height.saturating_sub(list.lines.len() - first);
                let shown = values_shown(cursor, current, row.choices.len(), room);
                if shown.len() < row.choices.len() {
                    picked = Some(format!("{} of {}", cursor + 1, row.choices.len()));
                }
                const CURRENT: &str = "current";
                let longest = row.choices.iter().map(|c| render::width(c)).max();
                // The label never gives way to a long name.
                let taken = 7 + columns::GAP + CURRENT.len() + 1;
                let name_w = longest
                    .unwrap_or(0)
                    .min((area.width as usize).saturating_sub(taken));
                for j in shown {
                    let on = j == cursor;
                    if on {
                        list.mark = list.lines.len();
                    }
                    let name = render::truncate(&row.choices[j], name_w, look.unicode);
                    // The value in force keeps its label wherever the cursor
                    // goes, so a preview is never read as the saved one.
                    let label = if Some(j) == current { CURRENT } else { "" };
                    list.push(
                        vec![
                            Span::raw("     "),
                            Span::styled(look.marker(on), sty("accent")),
                            Span::styled(
                                render::pad(&name, name_w + columns::GAP),
                                if on { look.chosen } else { Style::default() },
                            ),
                            Span::styled(label, sty("muted")),
                        ],
                        if on { Ground::Selected } else { Ground::Plain },
                    );
                }
            }
            _ => {
                let s = row.setting;
                let mut text = s.summary.to_string();
                if !editable(row) && s.home != Home::Store {
                    text.push_str(&format!(" Not changed here: {}.", set_with(s)));
                }
                list.explain(&text, 5, area.width, look);
            }
        }
        list.entry = first..list.lines.len();
    }
    Page {
        top: vec![Line::from(head)],
        range: if app.mode == Mode::Browse {
            list.range(height, look.unicode)
        } else {
            picked
        },
        list,
    }
}

/// Which of `len` values an open list draws in `room` lines: those around the
/// cursor, and always the one in force, at the end it lies beyond.
fn values_shown(cursor: usize, current: Option<usize>, len: usize, room: usize) -> Vec<usize> {
    let window = |room: usize| {
        let start = first_visible(cursor, len, room);
        start..(start + room).min(len)
    };
    let room = room.max(1);
    match current {
        Some(c) if room > 1 && !window(room).contains(&c) => {
            let near = window(room - 1);
            if near.contains(&c) {
                return near.collect();
            }
            let mut shown: Vec<usize> = near.chain([c]).collect();
            shown.sort_unstable();
            shown
        }
        _ => window(room).collect(),
    }
}

/// What is said over an open list of values: what Enter and Esc come to.
fn pick_help(app: &App) -> String {
    let row = app.row();
    let saved = shown_value(row);
    if let (Some(why), Some(name)) = (&app.problem, app.candidate_theme()) {
        return format!("{name} cannot be used: {why}. {saved} stays.");
    }
    if app.theme_row != Some(app.selected) {
        return row.setting.summary.to_string();
    }
    if held_by_flag(row) {
        return format!(
            "No preview: {} holds this run in {saved}. Enter saves to config.toml, for later runs.",
            row.source
        );
    }
    if row.setting.env.is_some() && row.source.starts_with('$') {
        return format!(
            "Nothing is saved until Enter, and {} still wins after it. Esc goes back to {saved}.",
            row.source
        );
    }
    format!("Nothing is saved until Enter. Esc goes back to {saved}.")
}

#[cfg(test)]
mod tests;
