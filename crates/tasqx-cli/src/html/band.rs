//! The band of five numbers, and the sentence that leads the page.

use jiff::ToSpan;
use tasqx_core::datetime::local_day::clock_instant;

use crate::html::model::Model;
use crate::html::net_flow::sparkline;
use crate::html::page::{Page, Scope};
use crate::html::values::esc;
use crate::html::words::{count, signed};

impl<'a> Page<'a> {
    /// The period's five numbers, each against the prior period.
    fn figures(&self, ix: &[usize]) -> [(&'static str, i64, i64); 5] {
        let m = self.m;
        let p = &m.p;
        let (pa, pb) = p.prior();
        let before = p.first.saturating_sub(1.day());
        let before_prior = pa.saturating_sub(1.day());
        let net = m.open_at(ix, p.last) - m.open_at(ix, before);
        let net_prior = m.open_at(ix, pb) - m.open_at(ix, before_prior);
        [
            (
                "done",
                m.done_in(ix, p.first, p.last),
                m.done_in(ix, pa, pb),
            ),
            (
                "added",
                m.added_in(ix, p.first, p.last),
                m.added_in(ix, pa, pb),
            ),
            ("net", net, net_prior),
            (
                "blocked",
                m.count(ix, p.last, Model::blocked_on),
                m.count(ix, pb, Model::blocked_on),
            ),
            (
                "overdue",
                m.count(ix, p.last, Model::overdue_on),
                m.count(ix, pb, Model::overdue_on),
            ),
        ]
    }

    pub(super) fn band(&self, s: &Scope) -> String {
        let m = self.m;
        let figs = self.figures(s.ix);
        let bins = m.bins(s.ix);
        let at = m.p.read_at(m.p.last);
        let soon =
            s.ix.iter()
                .filter(|&&i| {
                    m.open_on(i, m.p.last)
                        && m.tasks[i].due.map(clock_instant).is_some_and(|d| {
                            d > at && d <= at.checked_add(72.hours()).unwrap_or(at)
                        })
                })
                .count();
        let cmp = format!("vs {}", m.p.against());
        let mut out = String::new();
        for (key, cur, prior) in figs {
            let (label, val, extra, judge): (&str, String, String, Judge) = match key {
                "done" => ("Done", cur.to_string(), String::new(), Judge::UpGood),
                "added" => ("Added", cur.to_string(), String::new(), Judge::Neutral),
                "net" => (
                    "Net backlog",
                    signed(cur),
                    format!("open {}", m.open_at(s.ix, m.p.last)),
                    Judge::UpBad,
                ),
                "blocked" => ("Blocked", cur.to_string(), String::new(), Judge::UpBad),
                _ => (
                    "Overdue",
                    cur.to_string(),
                    if soon > 0 {
                        format!("{soon} due in 3 d")
                    } else {
                        String::new()
                    },
                    Judge::UpBad,
                ),
            };
            let series: Vec<i64> = bins
                .iter()
                .map(|b| match key {
                    "done" => b.done,
                    "added" => b.added,
                    "net" => b.net,
                    "blocked" => b.blocked,
                    _ => b.overdue,
                })
                .collect();
            let hl: Vec<bool> = bins.iter().map(|b| b.hl).collect();
            out.push_str(&format!(
                "<div class=\"metric\" data-k=\"{key}\"><div class=\"mlabel\">{label}</div>\
                 <div class=\"mval\">{val}{extra}</div><div class=\"mdelta\">{chip} {cmp}</div>{spark}</div>",
                extra = if extra.is_empty() {
                    String::new()
                } else {
                    format!("<small>{extra}</small>")
                },
                chip = delta_chip(cur - prior, judge),
                spark = sparkline(&series, &hl),
            ));
        }
        out
    }

    /// The biggest change against the prior period, in one sentence.
    pub(super) fn lede(&self, s: &Scope) -> String {
        let figs = self.figures(s.ix);
        let against = self.m.p.against();
        let weight = |k: &str| match k {
            "done" => 1.2,
            "added" => 0.9,
            "overdue" => 1.1,
            _ => 1.0,
        };
        let mut best: Option<(&str, i64, i64, f64)> = None;
        for (k, c, p) in figs {
            let score = (c - p).abs() as f64 / (p.abs().max(5) as f64) * weight(k);
            if best.is_none_or(|b| score > b.3) {
                best = Some((k, c, p, score));
            }
        }
        let Some((k, c, p, _)) = best else {
            return String::new();
        };
        if c == p {
            return format!(
                "Nothing moved much against {against}: {} done, {} added.",
                count(figs[0].1 as usize, "task"),
                figs[1].1
            );
        }
        let up = c > p;
        let pct = if p > 0 {
            format!(" {}%", ((c - p).abs() * 100 + p / 2) / p)
        } else {
            String::new()
        };
        let rose = if up { "rose" } else { "fell" };
        let what = match k {
            "done" => format!("completions {rose}{pct} to {c} (from {p})"),
            "added" => format!(
                "new work {rose}{pct} to {} (from {p})",
                count(c as usize, "task")
            ),
            "net" if c >= 0 => format!("the backlog grew by {c}, against {} before", signed(p)),
            "net" => format!("the backlog shrank by {}, against {} before", -c, signed(p)),
            "blocked" => format!(
                "blocked tasks went {} from {p} to {c}",
                if up { "up" } else { "down" }
            ),
            _ => format!("overdue tasks {rose} from {p} to {c}"),
        };
        let mut driver = String::new();
        if s.all() && self.single().is_none() {
            let mut top: Option<(&str, i64)> = None;
            for (name, ix) in &self.m.projects {
                let f = self.figures(ix);
                let (_, pc, pp) = f
                    .iter()
                    .find(|(key, _, _)| *key == k)
                    .copied()
                    .unwrap_or(("", 0, 0));
                let d = pc - pp;
                if (d > 0) == up && top.is_none_or(|t| d.abs() > t.1.abs()) {
                    top = Some((name, d));
                }
            }
            if let Some((name, d)) = top.filter(|t| t.1.abs() >= 2) {
                driver = format!("; {} accounts for {}", esc(name), signed(d));
            }
        }
        format!("Biggest change against {against}: {what}{driver}.")
    }
}

#[derive(Clone, Copy)]
pub(super) enum Judge {
    UpGood,
    UpBad,
    Neutral,
}

/// A Δ chip. Colour carries the judgement and the border style carries it
/// again, so the mono theme still tells good from bad (D212).
pub(super) fn delta_chip(d: i64, judge: Judge) -> String {
    let class = match (d, judge) {
        (0, _) | (_, Judge::Neutral) => "flat",
        (d, Judge::UpGood) if d > 0 => "good",
        (_, Judge::UpGood) => "warn",
        (d, Judge::UpBad) if d > 0 => "bad",
        (_, Judge::UpBad) => "good",
    };
    format!("<span class=\"delta {class}\">{}</span>", signed(d))
}
