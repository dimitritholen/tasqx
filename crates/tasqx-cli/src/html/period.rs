//! The period the page counts, and the days in it.

use jiff::civil::Date;
use jiff::{Timestamp, ToSpan};
use serde_json::Value;
use tasqx_core::datetime::local_day::{local_date, local_midnight};
use tasqx_core::ApiError;

/// The days the page counts, inclusive, on this machine's
/// calendar (D377). `until` is exclusive, so
/// `--until 2026-10-01` ends the period on 30 Sep.
#[derive(Clone, Copy, Debug)]
pub(super) struct Period {
    pub(super) since: Timestamp,
    pub(super) until: Timestamp,
    pub(super) first: Date,
    pub(super) last: Date,
    /// Days in the period; the prior period is as long and ends the day
    /// before `first`.
    pub(super) days: i64,
    now: Timestamp,
    /// Whether `--since`/`--until` chose it, or it is the default 7 days.
    pub(super) custom: bool,
}

impl Period {
    pub(super) fn new(params: &Value, now: Timestamp) -> Result<Period, ApiError> {
        let read = |key: &str| -> Result<Option<Timestamp>, ApiError> {
            params
                .get(key)
                .and_then(Value::as_str)
                .map(|s| {
                    s.parse::<Timestamp>().map_err(|_| {
                        ApiError::bad_request(format!("`{key}` is not an instant: {s:?}"))
                    })
                })
                .transpose()
        };
        let (since_p, until_p) = (read("since")?, read("until")?);
        let until = until_p.unwrap_or(now);
        let last = day_of(until.checked_sub(1.nanosecond()).unwrap_or(until));
        let since = since_p.unwrap_or_else(|| local_midnight(last.saturating_sub(6.days())));
        if until <= since {
            return Err(ApiError::bad_request(format!(
                "`until` ({until}) must be after `since` ({since})"
            )));
        }
        let first = day_of(since);
        Ok(Period {
            since,
            until,
            first,
            last,
            days: days_between(first, last) + 1,
            now,
            custom: since_p.is_some() || until_p.is_some(),
        })
    }

    pub(super) fn prior(&self) -> (Date, Date) {
        (
            self.first.saturating_sub(self.days.days()),
            self.first.saturating_sub(1.day()),
        )
    }

    /// `the prior 7 days`, the comparison every delta on the page is against.
    pub(super) fn against(&self) -> String {
        match self.days {
            1 => "the prior day".to_string(),
            n => format!("the prior {n} days"),
        }
    }

    /// The instant a day's state is read at: its end, or `until` when the
    /// period stops inside it (today, by default). Never later than now: what is
    /// due today is not late yet on a page `--until today`.
    pub(super) fn read_at(&self, d: Date) -> Timestamp {
        local_midnight(d.saturating_add(1.day()))
            .min(self.until)
            .min(self.now)
    }
}

/// The local day a stamp falls on. A deadline's is `deadline_date`.
pub(super) fn day_of(t: Timestamp) -> Date {
    local_date(t)
}

pub(super) fn days_between(a: Date, b: Date) -> i64 {
    b.since(a).map(|s| i64::from(s.get_days())).unwrap_or(0)
}
