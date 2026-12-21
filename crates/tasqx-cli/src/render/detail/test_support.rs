//! Every field a detail can draw.

use serde_json::json;

use crate::render::test_support::full_task;

/// Every conditional row toggled off one at a time, plus the value edges
/// (PT0S, empty collections, each priority, an unrecognized status) — the
/// fixture matrix the parity guard walks, so a condition drifting between
/// the layouts cannot hide behind the all-fields-set case.
pub(super) fn detail_matrix() -> Vec<(String, serde_json::Value)> {
    let mut m = vec![("full".to_string(), full_task())];
    for key in [
        "project",
        "due",
        "remind",
        "scheduled",
        "wait",
        "recurrence",
        "estimate",
        "completed",
        "tracked",
        "active_since",
        "tags",
        "depends_on",
        "tokens",
        "annotations",
        "priority",
    ] {
        let mut t = full_task();
        t.as_object_mut().unwrap().remove(key);
        m.push((format!("without-{key}"), t));
    }
    let mut t = full_task();
    t["tracked"] = json!("PT0S");
    m.push(("tracked-zero".to_string(), t));
    let mut t = full_task();
    t["blocked"] = json!(false);
    m.push(("unblocked".to_string(), t));
    for p in ["M", "L"] {
        let mut t = full_task();
        t["priority"] = json!(p);
        m.push((format!("prio-{p}"), t));
    }
    let mut t = full_task();
    t["status"] = json!("Done");
    t["status_unrecognized"] = json!(true);
    m.push(("status-unrecognized".to_string(), t));
    let mut t = full_task();
    t["tags"] = json!([]);
    t["depends_on"] = json!([]);
    t["tokens"] = json!([]);
    t["annotations"] = json!([]);
    m.push(("empty-collections".to_string(), t));
    m
}
