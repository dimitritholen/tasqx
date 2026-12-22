//! Weekday and month names.

use super::*;
use jiff::civil::Weekday;

#[test]
fn month_abbrev_names_each_month_and_refuses_past_twelve() {
    let names: Vec<_> = (1..=12).map(|m| month_abbrev(m).unwrap()).collect();
    assert_eq!(
        names.join(" "),
        "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec"
    );
    assert_eq!(month_abbrev(13), None);
}

/// `due:` and `every` share one spelling table: every word `weekday`
/// knows is accepted by both, so a spelling added there reaches both.
#[test]
fn due_and_every_accept_the_same_weekday_spellings() {
    for w in [
        "mon", "tue", "tues", "wed", "thu", "thur", "thurs", "fri", "sat", "sun",
    ] {
        assert!(weekday(w).is_some(), "{w}");
        assert!(parse_when(&format!("next {w}"), now()).is_ok(), "due {w}");
        for rule in [format!("weekly on {w}"), format!("every {w}")] {
            assert!(crate::recur::parse_rule(&rule).is_ok(), "{rule}");
        }
    }
    assert!(weekday("weds").is_none());
    assert!(parse_when("next weds", now()).is_err());
    assert!(crate::recur::parse_rule("weekly on weds").is_err());
}

/// The long weekday spellings nothing else reaches.
#[test]
fn weekday_aliases() {
    assert_eq!(p("tues"), "2026-07-21T00:00:00Z");
    assert_eq!(p("thur"), "2026-07-16T00:00:00Z");
    assert_eq!(p("thurs"), "2026-07-16T00:00:00Z");
}

#[test]
fn weekday_name_and_abbr_cover_all_seven_days() {
    for (wd, full, short) in [
        (Weekday::Monday, "monday", "mon"),
        (Weekday::Tuesday, "tuesday", "tue"),
        (Weekday::Wednesday, "wednesday", "wed"),
        (Weekday::Thursday, "thursday", "thu"),
        (Weekday::Friday, "friday", "fri"),
        (Weekday::Saturday, "saturday", "sat"),
        (Weekday::Sunday, "sunday", "sun"),
    ] {
        assert_eq!(weekday_name(wd), full);
        assert_eq!(weekday_abbr(wd), short);
        assert_eq!(weekday(full), Some(wd));
        assert_eq!(weekday(short), Some(wd));
    }
}
