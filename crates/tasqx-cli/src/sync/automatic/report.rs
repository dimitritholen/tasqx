//! `<store>.sync.auto.json`: how the last automatic sync ended, for `tasqx sync
//! --status`. It holds numbers and reasons, no title and no secret, and nothing
//! depends on it: one that is missing or cannot be read is one that says
//! nothing.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use tasqx_core::{ApiError, ErrorCode};

use crate::sync::state::{beside, read_state, state_path};
use crate::sync::told::{is_ours, told};

fn path(store: &Path) -> PathBuf {
    beside(store, ".sync.auto.json")
}

/// In a report since D379: nothing in it was written by a connector that is not
/// ours. 0.19.0 kept what such a one said, with any secret in it.
const UNQUOTED: &str = "unquoted";

pub(super) fn read(store: &Path) -> Value {
    let bytes = std::fs::read(path(store)).unwrap_or_default();
    let read = serde_json::from_slice::<Value>(&bytes).ok();
    let may_be_told = |read: &Value| read[UNQUOTED] == true || syncs_through_ours(store);
    let read = read.filter(|read| read.is_object() && may_be_told(read));
    read.unwrap_or_else(|| json!({}))
}

fn syncs_through_ours(store: &Path) -> bool {
    let state = read_state(&state_path(store)).ok().flatten();
    state.is_some_and(|state| is_ours(&state.connector))
}

/// A write that fails is nobody's to hear of here: the sync itself is done.
fn write(store: &Path, mut report: Value) {
    report[UNQUOTED] = json!(true);
    let body = format!("{report:#}\n");
    let _ = tasqx_core::atomic_file::write_atomic(&path(store), body.as_bytes(), Some(0o600));
}

/// One went well. `did`: what `tasqx sync` answers.
pub(super) fn went_well(store: &Path, did: &Value) {
    const NUMBERS: [&str; 6] = [
        "version",
        "pushed",
        "attempts",
        "snapshots_merged",
        "tasks_new",
        "tasks_updated",
    ];
    let kept = NUMBERS.map(|key| (key.to_string(), did[key].clone()));
    let did: serde_json::Map<String, Value> = kept.into_iter().collect();
    let at = crate::clock::now().to_string();
    write(store, json!({ "at": at, "did": did }));
}

/// Whether trying again by itself changes nothing: a setting, a passphrase or
/// a connector is not as it has to be.
pub(super) fn is_for_a_person(code: ErrorCode) -> bool {
    matches!(code, ErrorCode::BadRequest | ErrorCode::NotFound)
}

pub(super) fn failed(store: &Path, error: &ApiError) {
    let mut report = read(store);
    let before = &report["failed"];
    let now = json!(crate::clock::now().to_string());
    let since = before.get("since").unwrap_or(&now).clone();
    let tries = before["tries"].as_u64().unwrap_or(0) + 1;
    report["failed"] = json!({
        "at": now,
        "since": since,
        "tries": tries,
        "message": told(store, &error.message),
        "for_a_person": is_for_a_person(error.code),
    });
    write(store, report);
}

/// A person synced, so what failed before is over.
pub(super) fn forget_failure(store: &Path) {
    let mut report = read(store);
    let had_one = report.as_object_mut().and_then(|r| r.remove("failed"));
    if had_one.is_some() {
        write(store, report);
    }
}

/// The connection it speaks of is another one now, or none.
pub(crate) fn forget(store: &Path) {
    let _ = std::fs::remove_file(path(store));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::state::{key_path, write_key};
    use crate::sync::tests::scratch;

    #[test]
    fn a_failure_counts_on_until_one_goes_well() {
        let store = scratch("auto-report").join("tasks.db");
        let did = json!({"pushed": true, "tasks_new": 2, "renumbered": [{"title": "secret plan"}]});
        went_well(&store, &did);
        let well = read(&store);
        assert_eq!(well["did"]["tasks_new"], 2);
        assert!(!well.to_string().contains("secret plan"), "{well}");

        failed(&store, &ApiError::internal("no network"));
        failed(&store, &ApiError::internal("no network"));
        let twice = read(&store);
        assert_eq!(twice["failed"]["tries"], 2);
        assert_eq!(twice["failed"]["for_a_person"], false);
        assert_eq!(twice["did"], well["did"], "the last good one stays");

        forget_failure(&store);
        assert_eq!(read(&store), well);
        failed(&store, &ApiError::bad_request("wrong passphrase"));
        assert_eq!(read(&store)["failed"]["for_a_person"], true);
        assert_eq!(read(&store)["failed"]["tries"], 1);
        went_well(&store, &did);
        assert!(read(&store).get("failed").is_none());
    }

    #[test]
    fn a_reason_is_kept_without_the_passphrase_and_with_its_lines() {
        let store = scratch("auto-secret").join("tasks.db");
        write_key(&key_path(&store), "correct horse battery").unwrap();
        let said = "it said correct horse battery\n  1. Do this.\u{1b}[2J";
        failed(&store, &ApiError::internal(said));
        let kept = read(&store)["failed"]["message"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(kept, "it said [hidden]\n  1. Do this.[2J");
    }

    #[test]
    fn what_0_19_0_kept_of_the_words_of_an_unknown_connector_is_not_told() {
        let store = scratch("auto-older-report").join("tasks.db");
        let kept = json!({ "failed": { "message": "bad token s3cret", "tries": 3 } });
        for (connector, is_told) in [("own", false), ("dir", true)] {
            let state = json!({ "own_connector": connector, "setup": "an id" });
            std::fs::write(state_path(&store), state.to_string()).unwrap();
            std::fs::write(path(&store), kept.to_string()).unwrap();
            assert_eq!(read(&store)["failed"].is_object(), is_told, "{connector}");
        }
    }

    #[test]
    fn a_report_that_cannot_be_read_says_nothing() {
        let store = scratch("auto-corrupt").join("tasks.db");
        for bad in ["", "not json", "[1]"] {
            std::fs::write(path(&store), bad).unwrap();
            assert_eq!(read(&store), json!({}));
            forget_failure(&store);
        }
        failed(&store, &ApiError::internal("x"));
        assert_eq!(read(&store)["failed"]["tries"], 1);
        forget(&store);
        assert_eq!(read(&store), json!({}));
    }
}
