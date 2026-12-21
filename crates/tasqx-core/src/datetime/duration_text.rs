//! Writing a number of seconds as a duration.

/// Format a whole number of seconds as an ISO-8601 duration (`PT1H52M`, `PT0S`).
pub fn iso_duration(seconds: i64) -> String {
    if seconds <= 0 {
        return "PT0S".to_string();
    }
    let h = seconds / 3600;
    let m = (seconds % 3600) / 60;
    let s = seconds % 60;
    let mut out = String::from("PT");
    if h > 0 {
        out.push_str(&format!("{h}H"));
    }
    if m > 0 {
        out.push_str(&format!("{m}M"));
    }
    if s > 0 || (h == 0 && m == 0) {
        out.push_str(&format!("{s}S"));
    }
    out
}

/// A whole number of seconds as a person says it: `10m 29s`, `1h 52m`, `2h`,
/// `0s`. For a duration inside a message a human reads; stored values and the
/// JSON API keep [`iso_duration`] (#1124).
pub(crate) fn human_duration(seconds: i64) -> String {
    let s = seconds.max(0);
    let parts: Vec<String> = [(s / 3600, "h"), (s % 3600 / 60, "m"), (s % 60, "s")]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, u)| format!("{n}{u}"))
        .collect();
    if parts.is_empty() {
        "0s".to_string()
    } else {
        parts.join(" ")
    }
}

/// [`iso_duration`] with a sign: `-PT2H25M` below zero, the unsigned
/// spelling otherwise. For a correction (`tracked_adjustment`, D166), which
/// can go either way; a total is never negative and keeps [`iso_duration`].
pub(crate) fn signed_iso_duration(seconds: i64) -> String {
    if seconds < 0 {
        format!("-{}", iso_duration(seconds.saturating_neg()))
    } else {
        iso_duration(seconds)
    }
}
