//! The period the page counts, and the days in it.

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use serde_json::Value;
use tasqx_core::ApiError;

/// The days the page counts, inclusive, in UTC. `until` is exclusive, so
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
        let since = since_p.unwrap_or_else(|| midnight(last.saturating_sub(6.days())));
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
    /// period stops inside it (today, by default).
    pub(super) fn read_at(&self, d: Date) -> Timestamp {
        midnight(d.saturating_add(1.day())).min(self.until)
    }
}

pub(super) fn day_of(t: Timestamp) -> Date {
    t.to_zoned(TimeZone::UTC).date()
}

fn midnight(d: Date) -> Timestamp {
    d.to_zoned(TimeZone::UTC)
        .map(|z| z.timestamp())
        .unwrap_or(Timestamp::UNIX_EPOCH)
}

pub(super) fn days_between(a: Date, b: Date) -> i64 {
    b.since(a).map(|s| i64::from(s.get_days())).unwrap_or(0)
}
