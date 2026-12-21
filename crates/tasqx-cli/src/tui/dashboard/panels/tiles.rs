//! PULSE's three tiles: a value, its change and its last days.

use ratatui::style::Style as RtStyle;
use ratatui::text::Span;

use super::styles::Styles;
use crate::tui::dashboard::charts;
use crate::tui::dashboard::model::Dashboard;
use crate::tui::task_row as row;

/// One stat tile: what it counts, the figure, how it moved, and its days.
pub(super) struct Tile {
    label: &'static [&'static str],
    figure: String,
    /// How the figure moved, longest spelling first; the first that fits is
    /// drawn, and none is when the tile only has room for the figure.
    delta: Vec<String>,
    delta_style: RtStyle,
    days: Vec<Option<f64>>,
    /// The figure is over all of `days`, so they are drawn all or not at all:
    /// a part of them would not add up to it. Otherwise the latest that fit.
    whole: bool,
    ink: RtStyle,
}

impl Tile {
    pub(super) fn label(&self, w: usize) -> &'static str {
        let fits = |l: &&&str| row::cells(l) <= w;
        self.label
            .iter()
            .find(fits)
            .or(self.label.last())
            .copied()
            .unwrap_or("")
    }

    fn delta(&self, w: usize) -> &str {
        let used = row::cells(&self.figure) + 1;
        self.delta
            .iter()
            .find(|d| used + row::cells(d) <= w)
            .map_or("", String::as_str)
    }

    /// The days, exactly `w` cells.
    pub(super) fn spark(&self, w: usize, unicode: bool) -> Span<'static> {
        let days = match self.whole && self.days.len() > w {
            true => &[][..],
            false => &self.days[..],
        };
        Span::styled(charts::spark(days, w, unicode), self.ink)
    }

    /// The figure and its delta, exactly `w` cells.
    pub(super) fn value(&self, w: usize, s: &Styles, unicode: bool) -> Vec<Span<'static>> {
        let delta = self.delta(w);
        let figure = row::cut(&self.figure, w, unicode);
        let used = row::cells(&figure) + usize::from(!delta.is_empty()) + row::cells(delta);
        vec![
            Span::styled(figure, s.strong),
            Span::styled(
                format!("{}{delta}", if delta.is_empty() { "" } else { " " }),
                self.delta_style,
            ),
            Span::raw(" ".repeat(w.saturating_sub(used))),
        ]
    }
}

/// A length of time in days, as a tile spells it: `45m`, `19h`, `3.2d`, `47d`.
fn span_of(days: f64) -> String {
    let minutes = (days * 1440.0).round();
    if minutes < 60.0 {
        format!("{minutes:.0}m")
    } else if days < 1.0 {
        format!("{:.0}h", (days * 24.0).round())
    } else if days < 10.0 {
        format!("{days:.1}d")
    } else {
        format!("{}d", charts::count(days.round() as u64))
    }
}

pub(super) fn pulse_tiles(dash: &Dashboard, s: &Styles, unicode: bool) -> [Tile; 3] {
    let p = &dash.pulse;
    let (up, down) = if unicode { ("↑", "↓") } else { ("+", "-") };
    let arrow = |rising: bool| if rising { up } else { down };
    let gap = if unicode { " " } else { "" };
    let floats = |v: &[Option<u32>]| v.iter().map(|n| n.map(f64::from)).collect::<Vec<_>>();

    let week = p.done[0];
    let (delta, delta_style) = match p.done_before {
        None => (vec!["first weeks".into()], s.muted),
        Some(was) if was == week => (vec!["same as before".into(), "same".into()], s.muted),
        Some(0) => (vec!["none before".into()], s.muted),
        Some(was) => {
            let rising = week > was;
            let pct = (week.abs_diff(was) as f64 / was as f64 * 100.0).round() as u64;
            let pct = if pct > 999 {
                ">999%".to_string()
            } else {
                format!("{pct}%")
            };
            let a = arrow(rising);
            (
                vec![
                    format!("{a}{gap}{pct} on the week before"),
                    format!("{a}{gap}{pct}"),
                    format!("{a}{pct}"),
                    a.to_string(),
                ],
                if rising { s.chart_done } else { s.muted },
            )
        }
    };
    let done = Tile {
        label: &["DONE 7d", "DONE"],
        figure: charts::count(week as u64),
        delta,
        delta_style,
        days: floats(&p.done_days),
        whole: true,
        ink: s.chart_done,
    };

    let mut last = p.open_days.iter().rev().copied();
    let delta = match (last.next().flatten(), last.next().flatten()) {
        (Some(now), Some(was)) if now == was => vec!["no change today".into(), "steady".into()],
        (Some(now), Some(was)) => {
            let by = i64::from(now) - i64::from(was);
            vec![format!("{by:+} today"), format!("{by:+}")]
        }
        _ => vec!["first day".into()],
    };
    let open = Tile {
        label: &["OPEN"],
        figure: charts::count(dash.status.open as u64),
        delta,
        delta_style: s.muted,
        days: floats(&p.open_days),
        whole: false,
        ink: s.chart_open,
    };

    // The trend compares the fortnight against the whole history, which is
    // the comparison a reader is making anyway — "is this getting faster" has
    // no answer from one number.
    let (figure, delta, delta_style) = match (p.cycle_days, p.cycle_days_recent) {
        (Some(all), Some(recent)) => {
            // Work finished in the fortnight only: there is no "before" yet.
            let first = !p.cycle_earlier;
            let (word, mark, style) = if first {
                ("first weeks", "", s.muted)
            } else if recent < all * 0.9 {
                ("faster", down, s.active)
            } else if recent > all * 1.1 {
                ("slower", up, s.warn)
            } else {
                ("steady", "flat", s.muted)
            };
            (
                span_of(recent),
                if first {
                    vec![word.to_string()]
                } else {
                    vec![
                        format!("{word}, was {}", span_of(all)),
                        word.to_string(),
                        mark.to_string(),
                    ]
                },
                style,
            )
        }
        // The label says 14 days, so a fortnight without a finished task has
        // no figure: the older median is named as what it is.
        (Some(all), None) => (
            "-".to_string(),
            vec![
                format!("none in 14d, was {}", span_of(all)),
                "none in 14d".into(),
                "none".into(),
            ],
            s.muted,
        ),
        _ => ("-".to_string(), vec!["none done".into()], s.muted),
    };
    let cycle = Tile {
        label: &["CYCLE median 14d", "CYCLE 14d", "CYCLE"],
        figure,
        delta,
        delta_style,
        days: p.cycle_by_pair.clone(),
        whole: true,
        ink: s.chart_time,
    };
    [done, open, cycle]
}
