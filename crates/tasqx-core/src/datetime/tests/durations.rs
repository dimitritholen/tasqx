//! Durations read back as the seconds they were written from.

use super::*;

#[test]
fn duration_human_forms() {
    assert_eq!(parse_duration("4h").unwrap(), "PT4H");
    assert_eq!(parse_duration("90m").unwrap(), "PT90M");
    assert_eq!(parse_duration("1h30m").unwrap(), "PT1H30M");
    assert_eq!(parse_duration("2d").unwrap(), "P2D");
    assert_eq!(parse_duration("1w").unwrap(), "P7D");
    assert_eq!(parse_duration("1d4h").unwrap(), "P1DT4H");
    assert_eq!(parse_duration("30s").unwrap(), "PT30S");
    // Case and spacing are forgiving.
    assert_eq!(parse_duration(" 2 Hours ").unwrap(), "PT2H");
    // ISO passes through, uppercased and validated.
    assert_eq!(parse_duration("PT4H").unwrap(), "PT4H");
    assert_eq!(parse_duration("pt4h").unwrap(), "PT4H");
}

/// Every emitted form must read back through the same duration reader
/// `report.summary` uses — otherwise an accepted estimate totals as zero.
#[test]
fn duration_output_reads_back_as_seconds() {
    for (input, want) in [
        ("4h", 4 * 3600),
        ("1h30m", 5400),
        ("2d", 2 * 86_400),
        ("1w", 7 * 86_400),
        ("1d4h", 86_400 + 4 * 3600),
    ] {
        let iso = parse_duration(input).unwrap();
        assert_eq!(
            duration_secs(&iso),
            Some(want),
            "{input} → {iso} must read back"
        );
    }
}

#[test]
fn duration_rejects_junk() {
    for bad in ["", "soon", "4x", "h4", "4", "-4h", "PT", "P4X"] {
        assert!(parse_duration(bad).is_err(), "{bad:?} must be rejected");
    }
}

/// Finding #1 (audit-2026-09): "could not parse duration" was fired for
/// values that parsed fine and were rejected for range/unit reasons —
/// `0m`/`-1h` (not > 0), `1.5h` (fractions unsupported), `1y` (no
/// calendar-year unit). Each needs its own diagnosis, not the parse-failure
/// message, mirroring `recurrence interval must be >= 1`.
#[test]
fn duration_range_and_unit_errors_are_distinct_from_parse_failure() {
    for zero_or_negative in ["0m", "-1h", "0h0m"] {
        let err = parse_duration(zero_or_negative).unwrap_err().to_string();
        assert!(
            err.contains("greater than zero"),
            "{zero_or_negative:?} -> {err:?} should name the range problem, not 'could not parse'"
        );
    }
    let err = parse_duration("1.5h").unwrap_err().to_string();
    assert!(
        err.contains("fraction"),
        "1.5h -> {err:?} should name the fraction, not 'could not parse'"
    );
    for years in ["1y", "2yr", "3years"] {
        let err = parse_duration(years).unwrap_err().to_string();
        assert!(
            err.contains("year"),
            "{years:?} -> {err:?} should name the unsupported unit, not 'could not parse'"
        );
    }
}

/// The duration grammar has the same absurd-count hazard the date grammar
/// was hardened against in `dates.rs`, and reintroduced it: these inputs were
/// ACCEPTED by `add`, then killed `report` on every read (util.rs unchecked
/// multiply). A duration that cannot be read back by the reader `report`
/// uses is not a duration — reject it at the edge, like every other field.
#[test]
fn an_absurd_duration_is_rejected_rather_than_panicking() {
    for bad in [
        "1000000000000000000w",
        "999999999999999999h",
        "PT999999999999999999H",
        "P7000000000000000000D",
        "9223372036854775807d",
        "1000000000000000000w1000000000000000000w",
    ] {
        assert!(
            parse_duration(bad).is_err(),
            "{bad:?} must be a clean error"
        );
    }
}

/// Every accepted duration round-trips through the reader `report` uses —
/// the property that makes the guard above meaningful rather than a
/// blocklist of the three spellings someone happened to think of.
#[test]
fn every_accepted_duration_reads_back_through_duration_secs() {
    for ok in ["4h", "90m", "1h30m", "2d", "1w", "PT4H", "P1DT2H30M", "52w"] {
        let iso = parse_duration(ok).expect("{ok:?} must parse");
        assert!(
            duration_secs(&iso).is_some(),
            "{ok:?} -> {iso:?} must read back"
        );
    }
}

#[test]
fn human_duration_drops_empty_units() {
    for (secs, want) in [
        (0, "0s"),
        (-5, "0s"),
        (629, "10m 29s"),
        (6720, "1h 52m"),
        (7200, "2h"),
        (3601, "1h 1s"),
    ] {
        assert_eq!(human_duration(secs), want);
    }
}

/// `duration_secs` promises `Option` — it must USE it on overflow rather
/// than aborting the process. A value this large is reachable: it is what
/// `parse_duration` used to emit for `1000000000000000000w`, and `report`
/// read it back on every roll-up, panicking in debug and silently wrapping
/// to garbage in release. The contract is total: no input aborts.
#[test]
fn an_overflowing_duration_returns_none_rather_than_panicking() {
    for bad in [
        "P7000000000000000000D",
        "PT999999999999999999H",
        "P9223372036854775807Y",
        "P9223372036854775807W",
        "P4000000000000000000DT9223372036854775807S",
    ] {
        assert_eq!(
            duration_secs(bad),
            None,
            "{bad:?} must be None, not a panic"
        );
    }
}

/// The guard must not narrow the range of durations that legitimately work.
#[test]
fn ordinary_durations_still_read_back() {
    assert_eq!(duration_secs("PT4H"), Some(14_400));
    assert_eq!(duration_secs("P1DT2H30M"), Some(95_400));
    assert_eq!(duration_secs("P1W"), Some(604_800));
}
