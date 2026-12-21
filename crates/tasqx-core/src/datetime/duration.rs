//! Reading a duration, as a person types it or as ISO 8601.

use crate::error::ApiError;

/// A signed duration in whole seconds: [`parse_duration`]'s grammar behind an
/// optional `+` or `-` (`-2h25m`, `+30m`, `90m`, `-PT1H`). For a correction
/// (`task.adjust_tracked`, D166), which goes either way; zero is refused,
/// since a correction of nothing records an event that changed nothing.
pub(crate) fn parse_signed_duration(input: &str) -> Result<i64, ApiError> {
    let raw = input.trim();
    let (sign, rest) = match raw.strip_prefix('-') {
        Some(r) => (-1, r),
        None => (1, raw.strip_prefix('+').unwrap_or(raw)),
    };
    let bad = || {
        ApiError::bad_request(format!(
            "could not parse {raw:?} as a signed, non-zero duration (try e.g. -2h25m, +30m, or ISO -PT1H)"
        ))
    };
    let iso = parse_duration(rest).map_err(|_| bad())?;
    match duration_secs(&iso) {
        Some(n) if n > 0 => Ok(sign * n),
        _ => Err(bad()),
    }
}

/// Parse a human duration (`4h`, `90m`, `2d`, `1h30m`, `1w`) into the ISO-8601
/// form the store keeps (`PT4H`, `PT90M`, `P2D`). A value that is already ISO
/// (`PT4H`) passes through validated.
///
/// This lives here, next to [`parse_when`](super::parse_when), for the same
/// reason the date grammar does: it is the ONE place that turns what a human
/// types into what the column holds. `estimate` is stored as an opaque string, so an unvalidated `4h` would
/// be accepted by the API and then silently ignored by every consumer that reads
/// it back as a duration (`report.summary`'s `est_total`) — a bad value that
/// looks fine until a total is quietly wrong. Parsing at the edge makes it a
/// clean `bad_request` instead.
pub fn parse_duration(input: &str) -> Result<String, ApiError> {
    duration_if_positive(input)?
        .ok_or_else(|| ApiError::bad_request("an estimate must be greater than zero".to_string()))
}

/// [`parse_duration`]'s grammar, with "parsed, but not greater than zero"
/// answered as `Ok(None)` rather than as an error, so a caller with its own
/// word for the range (a lease, D236) can say it without reading a message.
pub(crate) fn duration_if_positive(input: &str) -> Result<Option<String>, ApiError> {
    let raw = input.trim();
    if raw.is_empty() {
        return Err(ApiError::bad_request("empty duration"));
    }
    let bad = || {
        ApiError::bad_request(format!(
            "could not parse duration: {raw:?} (try e.g. 4h, 90m, 1h30m, 2d, 1w, or ISO PT4H)"
        ))
    };
    // A leading `-` is a range problem, not a spelling problem: the string
    // parses fine, it is just outside the accepted range. Caught here, before
    // the digit/unit scan, so `-1h` gets the range message instead of tripping
    // the scanner's "no digit before a unit" branch.
    if let Some(rest) = raw.strip_prefix('-') {
        if rest.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            return Ok(None);
        }
    }

    // Already ISO-8601: validate via the same reader every consumer uses.
    if raw.starts_with('P') || raw.starts_with('p') {
        let up = raw.to_ascii_uppercase();
        return match duration_secs(&up) {
            Some(_) => Ok(Some(up)),
            None => Err(bad()),
        };
    }

    // Human form: a run of `<count><unit>` pairs, e.g. `1h30m`.
    let lower = raw.to_ascii_lowercase().replace(' ', "");
    let (mut weeks, mut days, mut hours, mut mins, mut secs) = (0i64, 0i64, 0i64, 0i64, 0i64);
    let mut num = String::new();
    let mut unit = String::new();
    let mut saw = false;

    // Flush one `<num><unit>` pair into its accumulator.
    let mut flush = |num: &mut String, unit: &mut String| -> Result<(), ApiError> {
        if num.is_empty() || unit.is_empty() {
            return Err(bad());
        }
        let n: i64 = num.parse().map_err(|_| bad())?;
        // `checked_add`, not `+`: one pair's count always fits, because the
        // parse above refuses anything wider than an `i64`, but enough repeated
        // pairs (`…w…w…w…`) sum past it right here, before the fold below is
        // reached. Note the suite's `1000000000000000000w1000000000000000000w`
        // is NOT that case — it sums to 2e18, which fits — and is refused one
        // step later by the `weeks * 7` fold instead.
        let acc = |slot: &mut i64| -> Result<(), ApiError> {
            *slot = slot.checked_add(n).ok_or_else(bad)?;
            Ok(())
        };
        match unit.as_str() {
            "w" | "wk" | "wks" | "week" | "weeks" => acc(&mut weeks)?,
            "d" | "day" | "days" => acc(&mut days)?,
            "h" | "hr" | "hrs" | "hour" | "hours" => acc(&mut hours)?,
            "m" | "min" | "mins" | "minute" | "minutes" => acc(&mut mins)?,
            "s" | "sec" | "secs" | "second" | "seconds" => acc(&mut secs)?,
            "y" | "yr" | "yrs" | "year" | "years" => {
                return Err(ApiError::bad_request(
                    "years are not a supported duration unit — write a day or week count instead"
                        .to_string(),
                ));
            }
            _ => return Err(bad()),
        }
        num.clear();
        unit.clear();
        Ok(())
    };

    for c in lower.chars() {
        if c.is_ascii_digit() {
            // A digit after a unit closes the previous pair (`1h30m`).
            if !unit.is_empty() {
                flush(&mut num, &mut unit)?;
            }
            num.push(c);
        } else if c.is_ascii_alphabetic() {
            if num.is_empty() {
                return Err(bad());
            }
            unit.push(c);
            saw = true;
        } else if c == '.' {
            return Err(ApiError::bad_request(
                "fractions are not supported — write 1h30m instead of 1.5h".to_string(),
            ));
        } else {
            return Err(bad());
        }
    }
    flush(&mut num, &mut unit)?;
    if !saw {
        return Err(bad());
    }

    // Weeks fold into days: `P1W` cannot legally carry other date parts.
    let days = weeks
        .checked_mul(7)
        .and_then(|w| w.checked_add(days))
        .ok_or_else(bad)?;
    let mut out = String::from("P");
    if days > 0 {
        out.push_str(&format!("{days}D"));
    }
    if hours > 0 || mins > 0 || secs > 0 {
        out.push('T');
        if hours > 0 {
            out.push_str(&format!("{hours}H"));
        }
        if mins > 0 {
            out.push_str(&format!("{mins}M"));
        }
        if secs > 0 {
            out.push_str(&format!("{secs}S"));
        }
    }
    // Everything parsed but summed to nothing (`0h`): a zero estimate is not a
    // typo worth guessing at, but it is not a duration either.
    if out == "P" {
        return Ok(None);
    }
    // Read the result back through the reader every consumer (`report`, urgency)
    // uses. The ISO branch above has always done this; the human branch never
    // did, so a value that formatted fine could still overflow on every later
    // read. One rule for both branches: what we store, `duration_secs` can read.
    if duration_secs(&out).is_none() {
        return Err(bad());
    }
    Ok(Some(out))
}

/// Parse an ISO-8601 duration (`PT4H`, `P1DT2H30M`, `PT90M`) into whole
/// seconds. Calendar units use fixed conventions (day=86400s, week=604800s,
/// month≈30d, year≈365d) — good enough for estimate roll-ups.
///
/// Returns None on anything that is not a `P`-prefixed run of digit-runs, each
/// closed by a unit letter (`Y M W D` before a `T`, `H M S` after one) — which
/// is what rejects `1H`, `P`, `PT`, `PT1H30` and `PT1X`. Component ORDER and
/// REPETITION are deliberately not checked: this loop only accumulates, and a
/// `T` may appear anywhere, flipping which meaning `M` carries. So `PT1H1H`
/// sums to 7200 rather than being refused, and `PT1M1H` reads as 3660.
///
/// That leniency does not stay inside this function. [`parse_duration`]
/// uses `duration_secs` as the validator for a client-supplied ISO string and
/// then stores that string verbatim, so a `Some` here is proof the value is
/// READABLE by every consumer that reads it back — not proof that what landed
/// in the column is canonical ISO-8601.
pub fn duration_secs(iso: &str) -> Option<i64> {
    let s = iso.trim();
    let mut chars = s.chars();
    if chars.next() != Some('P') {
        return None;
    }
    let mut secs: i64 = 0;
    let mut num = String::new();
    let mut in_time = false;
    let mut saw_any = false;
    for c in chars {
        match c {
            'T' => in_time = true,
            '0'..='9' => num.push(c),
            _ => {
                let n: i64 = num.parse().ok()?;
                num.clear();
                saw_any = true;
                let part = match c {
                    'Y' => n.checked_mul(365 * 86_400)?,
                    'W' => n.checked_mul(604_800)?,
                    'D' => n.checked_mul(86_400)?,
                    'H' if in_time => n.checked_mul(3_600)?,
                    'M' if in_time => n.checked_mul(60)?,
                    'M' => n.checked_mul(30 * 86_400)?,
                    'S' if in_time => n,
                    _ => return None,
                };
                secs = secs.checked_add(part)?;
            }
        }
    }
    if !num.is_empty() || !saw_any {
        return None;
    }
    Some(secs)
}
