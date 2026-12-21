//! The words on a rule: the sort, the range, and what the narrow rung left out.

use super::app::App;
use super::focus::panel_of_digit;
use super::model::{self, PanelId};
use super::panels;
use crate::render;

/// The list's order and the refresh state, for the right end of its rule:
/// the longest spelling that fits `room`, or nothing (D313).
///
/// On the rule and not in the footer, because both describe the list, and a
/// footer badge was the first thing a narrow strip dropped.
pub(crate) fn list_cues(sort: model::Sort, auto: bool, room: usize, unicode: bool) -> String {
    let mid = if unicode { " · " } else { " - " };
    let refresh = if auto {
        "auto-refresh on"
    } else {
        "auto-refresh off"
    };
    let short = if auto { "auto" } else { "manual" };
    let sort = sort.label();
    [
        format!(" by {sort}{mid}{refresh} "),
        format!(" {sort}{mid}{short} "),
        format!(" {sort} "),
    ]
    .into_iter()
    .find(|c| render::width(c) <= room)
    .unwrap_or_default()
}

/// The first and last task on screen. With a task open the frame has said
/// which are left around its text.
fn list_range(app: &App, list: ratatui::layout::Size) -> (usize, usize) {
    match &app.detail {
        Some(open) => open.seen.get().range,
        None => panels::tasks_range(
            &app.dash,
            list.width,
            list.height,
            app.cursor_of(PanelId::Tasks),
        ),
    }
}

/// What the narrow rung's closing rule says: where the list is, and the
/// number that brings in each panel not on screen (D313).
///
/// Whole units, dropped from the end when the rule is too short for them, the
/// way the key strip drops hints. `rich` spells PROJECTS as the busiest
/// project's totals, which is the summary an 80-column screen has room for.
pub(crate) fn narrow_cues(
    app: &App,
    list: ratatui::layout::Size,
    room: usize,
    unicode: bool,
) -> Vec<String> {
    let dash = if unicode { "–" } else { "-" };
    let mut units: Vec<String> = Vec::new();
    let has = |id: PanelId| app.order.contains(&id) && app.focus != id;
    if app.focus == PanelId::Tasks && app.dash.tasks.total > 0 {
        let (first, last) = list_range(app, list);
        units.push(format!("{first}{dash}{last} of {}", app.dash.tasks.total));
    }
    if has(PanelId::Tasks) {
        units.push("[1] tasks".to_string());
    }
    // Where `[2]`'s unit sits, so a summary too long to share the rule with the
    // metric shortcut can give way to the short cue below.
    let mut summary: Option<usize> = None;
    if has(PanelId::Projects) {
        let busiest = app.dash.projects.rows.iter().find(|r| r.open > 0);
        let rich = busiest.map(|r| {
            let mut s = format!("[2] {}  {} open", r.name().unwrap_or("(none)"), r.open);
            if r.overdue > 0 {
                s.push_str(&format!("  {} overdue", r.overdue));
            }
            if r.est_secs > 0 {
                s.push_str(&format!(
                    "  {} estimated",
                    tasqx_core::markdown::dur_compact(r.est_secs)
                ));
            }
            s
        });
        match rich {
            // From a 72-column frame: the rule less its two corners.
            Some(r) if room >= 70 => {
                summary = Some(units.len());
                units.push(r);
            }
            _ => units.push("[2] projects".to_string()),
        }
    }
    let metrics: Vec<u8> = model::METRICS
        .iter()
        .chain(&[PanelId::Activity])
        .filter(|id| has(**id))
        .filter_map(|id| id.digit())
        .collect();
    match metrics.as_slice() {
        [] => {}
        [one] => {
            let id = panel_of_digit(*one).expect("a metric has a digit");
            units.push(format!("[{one}] {}", id.title().to_lowercase()));
        }
        // A run of digits is a range; a gap in it is listed, so the rule never
        // offers the digit of a panel the configuration left out.
        [first, .., last] if usize::from(last - first) + 1 == metrics.len() => {
            units.push(format!("[{first}{dash}{last}] metrics"))
        }
        digits => {
            let list: Vec<String> = digits.iter().map(u8::to_string).collect();
            units.push(format!("[{}] metrics", list.join(",")));
        }
    }
    // Two cells of rule before each unit and one after the last.
    let cost = |us: &[String]| us.iter().map(|u| render::width(u) + 4).sum::<usize>();
    if let Some(i) = summary {
        if cost(&units) > room {
            units[i] = "[2] projects".to_string();
        }
    }
    let mut used = 0usize;
    units
        .into_iter()
        .take_while(|u| {
            used += render::width(u) + 4;
            used <= room
        })
        .collect()
}
