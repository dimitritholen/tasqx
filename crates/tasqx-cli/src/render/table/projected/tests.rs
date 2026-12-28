use serde_json::json;
use tasqx_core::engine::TASK_FIELDS;

use super::*;

/// Every field a caller may name is drawn, with a value and without one.
#[test]
fn every_field_the_engine_offers_has_a_label_and_a_value() {
    let now: Timestamp = "2026-12-28T12:00:00Z".parse().unwrap();
    for field in TASK_FIELDS.iter() {
        assert!(!label(field).trim().is_empty(), "{field}");
        assert_eq!(field_text(&json!({}), field, now), NONE, "{field}");
    }
    let said = |field: &str, v: Value| field_text(&json!({ field: v }), field, now);
    assert_eq!(said("urgency", json!(18.0)), "18.0");
    assert_eq!(said("estimate", json!("PT4H")), "4h");
    assert_eq!(said("depends_on", json!([3, 12])), "#3 #12");
    assert_eq!(said("tags", json!(["a", "b c"])), "+a +b c");
    assert_eq!(said("blocked", json!(false)), "no");
    assert_eq!(said("_rev", json!(7)), "7");
    // A title that is spelled like an instant is a title.
    assert_eq!(
        said("title", json!("2026-12-28T12:00:00Z")),
        "2026-12-28T12:00:00Z"
    );
}

/// Only what the store stamps is a date: a holder can be named like one.
#[test]
fn a_name_that_is_spelled_like_an_instant_is_a_name() {
    let now: Timestamp = "2026-12-28T12:00:00Z".parse().unwrap();
    let stamp = "2026-12-28T12:00:00Z";
    for field in ["claimed_by", "started_by"] {
        assert_eq!(field_text(&json!({ field: stamp }), field, now), stamp);
    }
    for field in ["created", "completed", "claim_expires", "stalled_since"] {
        let said = field_text(&json!({ field: stamp }), field, now);
        assert_eq!(said, "today 12:00", "{field}");
    }
}

/// `total_tokens` holds only what was reported without a split (D167).
#[test]
fn token_figures_do_not_call_the_unsplit_part_a_total() {
    let now: Timestamp = "2026-12-28T12:00:00Z".parse().unwrap();
    let said = |v: Value| field_text(&json!({ "tokens": v }), "tokens", now);
    assert_eq!(
        said(json!({ "input_tokens": 5, "total_tokens": 0 })),
        "in 5 · out 0 · cacheR 0 · cacheW 0"
    );
    assert_eq!(said(json!({ "total_tokens": 9 })), "total (unsplit) 9");
}

/// A table wider than the terminal never comes without a word.
#[test]
fn a_column_that_does_not_fit_is_left_out_whichever_it_is() {
    let row = |cells: &[&str]| vec![cells.iter().map(|c| c.to_string()).collect::<Vec<_>>()];
    let (uuid, long) = (
        "u".repeat(36),
        "A title that asks for more than twenty cells",
    );
    assert_eq!(fitted(&["id", "title"], &row(&[&uuid, long]), 40), [0, 40]);
    assert_eq!(fitted(&["title", "id"], &row(&[long, &uuid]), 40), [40, 0]);
    assert_eq!(fitted(&["id"], &row(&[&uuid]), 30), [0]);
    assert_eq!(
        fitted(&["short_id", "title"], &row(&["7", long]), 15),
        [2, 0]
    );
    // While others can go, the id and the title stay.
    let cells = row(&[&uuid, "7", long]);
    assert_eq!(fitted(&["id", "short_id", "title"], &cells, 40), [0, 2, 36]);
}
