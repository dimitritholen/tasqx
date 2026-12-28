//! What the page asks the model: open, blocked, overdue, done, and the weekly bins.

use std::collections::HashSet;

use jiff::civil::Date;
use jiff::ToSpan;
use tasqx_core::datetime::local_day::distance::days_between;

use crate::chart;
use crate::html::model::Model;
use crate::html::period::day_of;
use crate::html::MAX_BINS;

/// One weekly bin of the chart and the sparklines.
pub(super) struct Bin {
    pub(super) start: Date,
    pub(super) added: i64,
    pub(super) done: i64,
    pub(super) net: i64,
    pub(super) open: i64,
    pub(super) blocked: i64,
    pub(super) overdue: i64,
    /// Overlaps the period.
    pub(super) hl: bool,
}

impl<'a> Model<'a> {
    /// Whether task `i` was open at the end of day `d` — the burndown's own
    /// replay (`chart::open_on`), so the page and `tasqx chart burndown`
    /// cannot disagree about a day.
    pub(super) fn open_on(&self, i: usize, d: Date) -> bool {
        let t = &self.tasks[i];
        match t.member {
            Some(m) => chart::open_on(m, d, self.moves.get(m.id.as_str()).map(Vec::as_slice)),
            None => false,
        }
    }

    /// Open at the end of `d` with an in-export blocker open then too, or
    /// blocked now by one outside the export. ponytail: past days read
    /// today's dependency edges; a dependency removed since is not replayed.
    pub(super) fn blocked_on(&self, i: usize, d: Date) -> bool {
        self.open_on(i, d)
            && (self.tasks[i].blocked_outside
                || self.tasks[i].deps.iter().any(|&j| self.open_on(j, d)))
    }

    /// ponytail: past days read today's `due`; a due date moved since is not
    /// replayed.
    pub(super) fn overdue_on(&self, i: usize, d: Date) -> bool {
        // D238: a proposal is not overdue. ponytail: judged by today's status.
        self.open_on(i, d)
            && !self.is(i, "triage")
            && self.tasks[i]
                .due
                .is_some_and(|due| tasqx_core::filter::overdue_at(due, self.p.read_at(d)))
    }

    pub(super) fn is(&self, i: usize, status: &str) -> bool {
        self.tasks[i].status == status
    }

    pub(super) fn done_in(&self, ix: &[usize], a: Date, b: Date) -> i64 {
        ix.iter()
            .filter(|&&i| {
                self.is(i, "done")
                    && self.tasks[i]
                        .completed
                        .is_some_and(|c| (a..=b).contains(&day_of(c)))
            })
            .count() as i64
    }

    /// D24: a task cancelled since is not new work.
    pub(super) fn added_in(&self, ix: &[usize], a: Date, b: Date) -> i64 {
        ix.iter()
            .filter(|&&i| {
                !self.is(i, "cancelled") && (a..=b).contains(&day_of(self.tasks[i].created))
            })
            .count() as i64
    }

    pub(super) fn count(
        &self,
        ix: &[usize],
        d: Date,
        f: impl Fn(&Self, usize, Date) -> bool,
    ) -> i64 {
        ix.iter().filter(|&&i| f(self, i, d)).count() as i64
    }

    pub(super) fn open_at(&self, ix: &[usize], d: Date) -> i64 {
        self.count(ix, d, Model::open_on)
    }

    pub(super) fn bins(&self, ix: &[usize]) -> Vec<Bin> {
        let span = days_between(self.store_start, self.p.last) + 1;
        let n = ((span + 6) / 7).clamp(1, MAX_BINS);
        (0..n)
            .rev()
            .map(|k| {
                let end = self.p.last.saturating_sub((7 * k).days());
                let start = end.saturating_sub(6.days());
                let before = start.saturating_sub(1.day());
                let open = self.open_at(ix, end);
                Bin {
                    start,
                    added: self.added_in(ix, start, end),
                    done: self.done_in(ix, start, end),
                    net: open - self.open_at(ix, before),
                    open,
                    blocked: self.count(ix, end, Model::blocked_on),
                    overdue: self.count(ix, end, Model::overdue_on),
                    hl: end >= self.p.first && start <= self.p.last,
                }
            })
            .collect()
    }

    /// Tracked ÷ estimate of every task done in the period with both.
    pub(super) fn ratios(&self, ix: &[usize]) -> Vec<f64> {
        let mut out: Vec<f64> = ix
            .iter()
            .map(|&i| &self.tasks[i])
            .filter(|t| {
                t.status == "done"
                    && t.tracked > 0
                    && t.completed
                        .is_some_and(|c| (self.p.first..=self.p.last).contains(&day_of(c)))
            })
            .filter_map(|t| t.est.map(|e| t.tracked as f64 / e as f64))
            .collect();
        out.sort_by(|a, b| a.total_cmp(b));
        out
    }

    /// Length of the blocked chain under task `i`, itself included.
    pub(super) fn depth(&self, i: usize, seen: &mut HashSet<usize>) -> usize {
        if !seen.insert(i) {
            return 1;
        }
        let today = day_of(self.now);
        let d = self.tasks[i]
            .deps
            .iter()
            .filter(|&&j| self.open_on(j, today) && self.tasks[j].blocked_now)
            .map(|&j| 1 + self.depth(j, seen))
            .max()
            .unwrap_or(1);
        seen.remove(&i);
        d
    }
}

/// The engine's median: the middle sample, or the mean of the middle two.
pub(super) fn median(sorted: &[f64]) -> Option<f64> {
    let n = sorted.len();
    match n {
        0 => None,
        n if n.is_multiple_of(2) => Some((sorted[n / 2 - 1] + sorted[n / 2]) / 2.0),
        n => Some(sorted[n / 2]),
    }
}
