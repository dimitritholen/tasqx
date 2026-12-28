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
    assert_eq!(said("tokens", json!({ "input_tokens": 5 })), "input=5");
    // A title that is spelled like an instant is a title.
    assert_eq!(
        said("title", json!("2026-12-28T12:00:00Z")),
        "2026-12-28T12:00:00Z"
    );
}
