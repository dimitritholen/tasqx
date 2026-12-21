use serde_json::{json, Value};
use tasqx_core::ApiError;

use crate::verbs::memory_import::call_with_workdir;

/// D235: an older daemon refuses `workdir` as an unknown key; the call
/// is retried once without it. Any other refusal is passed through.
#[test]
fn an_old_daemons_workdir_refusal_is_retried_once_without_it() {
    let mut seen: Vec<Value> = Vec::new();
    let mut old_daemon = |m: &str, p: &Value| -> Result<Value, ApiError> {
        seen.push(p.clone());
        if p.get("workdir").is_some() {
            return Err(ApiError::bad_request(format!(
                "unknown params key `workdir` for {m} (accepted: id) — check the spelling"
            )));
        }
        Ok(json!({ "id": p["id"] }))
    };
    let got = call_with_workdir(&mut old_daemon, "memory.get", json!({ "id": "x" }));
    assert_eq!(got.unwrap(), json!({ "id": "x" }));
    assert_eq!(seen.len(), 2);
    assert!(seen[0].get("workdir").is_some() && seen[1].get("workdir").is_none());

    let mut calls = 0;
    let mut refuses = |_: &str, _: &Value| -> Result<Value, ApiError> {
        calls += 1;
        Err(ApiError::bad_request("memory id is not a UUID: x"))
    };
    assert!(call_with_workdir(&mut refuses, "memory.get", json!({ "id": "x" })).is_err());
    assert_eq!(calls, 1, "only the workdir refusal is retried");
}
