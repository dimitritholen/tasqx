//! What `tasqx sync --status` answers of automatic sync.

use std::path::Path;

use serde_json::{json, Value};

use super::{is_on, report};
use crate::backend::Backend;

/// `last` and `failed` are there only when there is one.
pub(in crate::sync) fn standing(be: &Backend, store: &Path) -> Value {
    let report = report::read(store);
    let mut standing = json!({
        "on": is_on(),
        // Only a daemon runs it, and this is the one that answered.
        "daemon": be.remote_socket().is_some(),
    });
    if report["at"].is_string() {
        standing["last"] = json!({ "at": report["at"], "did": report["did"] });
    }
    if report["failed"].is_object() {
        standing["failed"] = report["failed"].clone();
    }
    standing
}
