//! What `tasqx sync --status` answers of automatic sync.

use std::path::Path;

use serde_json::{json, Value};

use super::{is_on, report};

/// `last` and `failed` are there only when there is one.
pub(in crate::sync) fn standing(store: &Path, daemon: bool) -> Value {
    let report = report::read(store);
    let mut standing = json!({
        "on": is_on(),
        "daemon": daemon,
    });
    if report["at"].is_string() {
        standing["last"] = json!({ "at": report["at"], "did": report["did"] });
    }
    if report["failed"].is_object() {
        standing["failed"] = report["failed"].clone();
    }
    standing
}
