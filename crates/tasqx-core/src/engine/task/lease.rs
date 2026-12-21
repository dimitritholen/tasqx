//! A claim's lease: how long it may be and whether it still runs (D236).

use super::*;

/// D236: a claim's lease when the caller names none — long enough for one
/// unit of agent work, short enough that a crashed holder frees it soon.
pub(super) const DEFAULT_LEASE_SECS: i64 = 30 * 60;

/// D236: the longest lease one call may ask for. A longer job renews.
pub(super) const MAX_LEASE_SECS: i64 = 24 * 60 * 60;

/// `now + secs`, the instant a lease granted at `now` runs out.
pub(super) fn lease_end(now: Timestamp, secs: i64) -> Result<Timestamp, ApiError> {
    now.checked_add(jiff::SignedDuration::from_secs(secs))
        .map_err(|_| ApiError::bad_request("lease end out of range"))
}

/// A `lease` param in `estimate`'s duration grammar, as whole seconds (D236):
/// greater than zero, a fixed length (no months or years, which have none),
/// and at most [`MAX_LEASE_SECS`].
pub(super) fn parse_lease(raw: &str) -> Result<i64, ApiError> {
    let bad = || {
        ApiError::bad_request(format!(
            "could not parse lease: {raw:?} (try e.g. 30m, 2h, or ISO PT30M)"
        ))
    };
    let zero = || ApiError::bad_request("a lease must be greater than zero");
    let Some(iso) = datetime::duration_if_positive(raw).map_err(|_| bad())? else {
        return Err(zero());
    };
    // ISO's date part: `Y` and `M` before the `T` are calendar units with no
    // fixed length; `D` and `W` are fixed (the human form never makes either).
    if iso
        .split('T')
        .next()
        .is_some_and(|date| date.contains(['Y', 'M']))
    {
        return Err(ApiError::bad_request("a lease must be a fixed duration"));
    }
    let secs = crate::datetime::duration_secs(&iso).ok_or_else(bad)?;
    if secs <= 0 {
        return Err(zero());
    }
    if secs > MAX_LEASE_SECS {
        return Err(ApiError::bad_request(format!(
            "a lease is at most {}, got {raw}: renew it instead of asking for longer",
            crate::datetime::human_duration(MAX_LEASE_SECS)
        )));
    }
    Ok(secs)
}

/// Whether a stored claim expiry is still in the future at `now` (D236,
/// read-time liveness in D29's manner). An unreadable expiry is not live. The
/// one liveness rule: every reader of `claim_expires`, in this crate and out
/// of it, asks this.
pub fn lease_is_live(expires: &str, now: Timestamp) -> bool {
    parse_ts(expires).is_some_and(|t| t > now)
}
