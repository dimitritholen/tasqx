//! How a moment is written on the clock here.

use super::*;
use crate::datetime::local_day::pinned;

#[test]
fn a_moment_is_written_on_the_clock_here() {
    let at: Timestamp = "2026-12-21T16:05:00Z".parse().unwrap();
    for (tz, time, offset, zone) in [
        ("UTC0", "16:05", "2026-12-21T16:05:00Z", "UTC"),
        ("CET-1", "17:05", "2026-12-21T17:05:00+01:00", "UTC+01:00"),
        ("EST5", "11:05", "2026-12-21T11:05:00-05:00", "UTC-05:00"),
        (
            "IST-5:30",
            "21:35",
            "2026-12-21T21:35:00+05:30",
            "UTC+05:30",
        ),
    ] {
        pinned::set(tz);
        assert_eq!(time_text(at), time, "{tz}");
        assert_eq!(with_offset(at), offset, "{tz}");
        assert_eq!(with_offset(at).parse::<Timestamp>().unwrap(), at, "{tz}");
        assert_eq!(zone_text(at), zone, "{tz}");
    }
}

/// What reads the text back gets the instant, its mark and its fraction included.
#[test]
fn what_is_written_reads_back_as_the_same_instant() {
    pinned::set("CET-1");
    for s in ["2026-12-21T00:00:00.001Z", "2026-12-21T09:30:15.809321632Z"] {
        let at: Timestamp = s.parse().unwrap();
        let read = crate::datetime::parse_when(&with_offset(at), at).unwrap();
        assert_eq!(read, s);
    }
}
