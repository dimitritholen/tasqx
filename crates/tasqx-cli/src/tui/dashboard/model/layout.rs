//! The geometry: two integers in, absolute rectangles out.

use ratatui::layout::{Constraint, Layout, Rect};

use super::panel_id::PanelId;
use super::screen::{rung_for, Placement, Rung, Screen, MIN_HEIGHT, MIN_WIDTH};

/// Rows the frame always spends: the status bar, the closing rule, the footer.
const CHROME_ROWS: u16 = 3;

/// Each column's `(x, width)`, left to right, covering the full width with no
/// gap, an uneven division's remainder spread by ratatui's `Fill`. A column's
/// weight is its share: the two panels with a time axis get a third more than
/// a name and a number need (D318).
pub(crate) fn column_extents(width: u16, weights: &[u16]) -> Vec<(u16, u16)> {
    Layout::horizontal(weights.iter().map(|w| Constraint::Fill(*w)))
        .split(Rect::new(0, 0, width, 1))
        .iter()
        .map(|r| (r.x, r.width))
        .collect()
}

/// The four panels that share the band under PROJECTS on the wide rung.
pub const METRICS: [PanelId; 4] = [
    PanelId::Burndown,
    PanelId::Pulse,
    PanelId::Effort,
    PanelId::Tokens,
];

/// Body rows each band keeps on the wide rung before the list grows past its
/// own floor. Three is what a burndown needs to be a line and not a dot, and
/// what PROJECTS needs to show more than the one project the cursor is on.
const BAND_FLOOR: u16 = 3;

/// The body rows the heatmap reads best at: a month line, seven days and the
/// key. One fewer puts the key beside the days and loses nothing.
pub(super) const ACTIVITY_ROWS: u16 = 9;

/// The body rows the metrics keep on a frame that is not tall, and the most
/// they are given before the list has all it can fill.
const METRIC_ROWS: u16 = 6;

pub(super) const METRIC_ROWS_TALL: u16 = 12;

/// A panel's share of the width in the band it stands in.
fn weight(id: PanelId) -> u16 {
    match id {
        PanelId::Burndown | PanelId::Pulse => 4,
        PanelId::Projects => 3,
        PanelId::Activity => 2,
        _ => 3,
    }
}

/// Turn a terminal size into a set of absolute rectangles, or `None` when the
/// terminal is too small to draw on at all.
///
/// `order` is the configured panel order (`dashboard.panels`); a panel absent
/// from it is never placed. `focus` is the panel the keys act on: on the wide
/// rung its band is served first, so a digit that focuses PROJECTS or a metric
/// also gives it the rows to show what it holds. The returned rectangles are
/// final — the renderer does no splitting of its own.
pub fn layout(
    width: u16,
    height: u16,
    order: &[PanelId],
    focus: PanelId,
    demand: &dyn Fn(PanelId) -> u16,
) -> Option<Screen> {
    if width < MIN_WIDTH || height < MIN_HEIGHT {
        return None;
    }
    let rung = rung_for(width, height);
    let budget = height - CHROME_ROWS;
    let panels = match rung {
        // One rectangle, full width and full height, for whichever panel is
        // focused. The list is the panel a narrow screen opens on, and it
        // keeps every cell of it.
        Rung::Narrow if order.is_empty() => Vec::new(),
        Rung::Narrow => vec![Placement {
            id: PanelId::Slot,
            x: 0,
            y: 1,
            w: width,
            h: budget,
        }],
        Rung::Wide => wide(width, budget, order, focus, demand),
    };
    Some(Screen {
        rung,
        status: Placement {
            id: PanelId::Tasks, // the status bar is not a panel; `id` is unused
            x: 0,
            y: 0,
            w: width,
            h: 1,
        },
        panels,
        rule_y: height - 2,
        footer_y: height - 1,
    })
}

/// The wide rung: three full-width bands, top to bottom — the list, PROJECTS
/// with ACTIVITY beside it, and the metric panels side by side.
///
/// Every band first gets its floor, and a band that cannot have its floor is
/// dropped from the bottom, never drawn clipped (D58). Then the charts get the
/// rows they read at, the metrics before the heatmap, while the list keeps half
/// of the frame (D318): on a store with a long list they never left their
/// floor of three rows, and a chart of three rows says nothing. The rows left over go
/// one band at a time, the focused band first and then top to bottom, each up
/// to what its content can fill (`demand`); rows nobody can use go to the
/// list, so the bands always end on the closing rule. A focused band other than the list stops at half the
/// budget, so the list never shrinks to a stub behind a Tab.
pub(super) fn wide(
    width: u16,
    budget: u16,
    order: &[PanelId],
    focus: PanelId,
    demand: &dyn Fn(PanelId) -> u16,
) -> Vec<Placement> {
    let metrics: Vec<PanelId> = order
        .iter()
        .copied()
        .filter(|id| METRICS.contains(id))
        .collect();
    let mut bands: Vec<Vec<PanelId>> = Vec::new();
    for pair in [
        &[PanelId::Tasks][..],
        &[PanelId::Projects, PanelId::Activity],
    ] {
        let band: Vec<PanelId> = pair
            .iter()
            .copied()
            .filter(|id| order.contains(id))
            .collect();
        if !band.is_empty() {
            bands.push(band);
        }
    }
    if !metrics.is_empty() {
        bands.push(metrics);
    }
    let want =
        |band: &[PanelId]| -> u16 { band.iter().map(|id| demand(*id)).max().unwrap_or(1).max(1) };
    let floor = |band: &[PanelId]| -> u16 {
        if band.iter().any(|id| METRICS.contains(id)) {
            BAND_FLOOR
        } else {
            BAND_FLOOR.min(want(band))
        }
    };
    while !bands.is_empty() && bands.iter().map(|b| floor(b) + 1).sum::<u16>() > budget {
        bands.pop();
    }
    let mut rows: Vec<u16> = bands.iter().map(|b| floor(b)).collect();
    let mut leftover = budget - rows.iter().map(|r| r + 1).sum::<u16>();
    // The charts' rows, out of what the list does not need for its share. A
    // fixed order of steps, so a taller frame never takes a row away.
    let list = bands.iter().position(|b| b.contains(&PanelId::Tasks));
    let share = budget.div_ceil(2);
    let mut spare = match list {
        Some(i) => (leftover + rows[i] + 1).saturating_sub(share),
        None => leftover,
    };
    let steps = [
        (PanelId::Burndown, METRIC_ROWS),
        (PanelId::Activity, ACTIVITY_ROWS - 1),
        (PanelId::Burndown, METRIC_ROWS_TALL),
    ];
    for (id, reads_at) in steps {
        // A metric band is named by its place, whichever metrics are in it.
        let at = bands.iter().position(|b| {
            b.contains(&id) || (METRICS.contains(&id) && b.iter().any(|m| METRICS.contains(m)))
        });
        if let Some(i) = at {
            let take = want(&bands[i])
                .min(reads_at)
                .saturating_sub(rows[i])
                .min(spare);
            rows[i] += take;
            spare -= take;
            leftover -= take;
        }
    }
    let focused = bands.iter().position(|b| b.contains(&focus));
    let serve: Vec<usize> = focused
        .into_iter()
        .chain((0..bands.len()).filter(|i| Some(*i) != focused))
        .collect();
    for i in serve {
        let mut cap = want(&bands[i]).max(rows[i]);
        if Some(i) == focused && !bands[i].contains(&PanelId::Tasks) {
            // Half, stepping on odd budgets: the charts' share above steps on
            // even ones, and both at once took a row from the list on a frame
            // one row taller.
            cap = cap.min((budget.saturating_sub(1) / 2).max(rows[i]));
        }
        let take = cap.saturating_sub(rows[i]).min(leftover);
        rows[i] += take;
        leftover -= take;
    }
    // Whatever nobody could fill goes to the list, so the bands stay under
    // it and end on the closing rule: a blank stretch at the foot of the
    // list reads as a short list, one under the metrics as a broken frame.
    if let Some(i) = bands.iter().position(|b| b.contains(&PanelId::Tasks)) {
        rows[i] += leftover;
    }

    let mut out = Vec::new();
    let mut y = 1u16; // row 0 is the status bar
    for (band, body) in bands.iter().zip(rows) {
        let h = body + 1;
        let weights: Vec<u16> = band.iter().map(|id| weight(*id)).collect();
        let extents = column_extents(width, &weights);
        for (id, (x, w)) in band.iter().zip(extents) {
            out.push(Placement {
                id: *id,
                x,
                y,
                w,
                h,
            });
        }
        y += h;
    }
    out
}
