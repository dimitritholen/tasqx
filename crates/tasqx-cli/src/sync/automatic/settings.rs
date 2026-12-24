//! Whether a store still syncs where it did. In the folder that older versions
//! shared, the setup of another store can have moved it (D374), and
//! `TASQX_R2_ENDPOINT` can lead elsewhere for the daemon than in a shell. A
//! person who syncs by hand sees where that goes; the daemon does not ask, so it
//! stops (D366).

use std::path::Path;

use serde_json::json;
use sha2::{Digest, Sha256};
use tasqx_core::ApiError;

use crate::sync::asking::R2;
use crate::sync::connection::{Connection, Place};
use crate::sync::joining::R2_ENDPOINT_ENV;
use crate::sync::setup_id::{self, setup_id};
use crate::sync::state::State;

/// What is kept of the place that the settings of `connector` in the folder
/// `dir` lead to: a hash of the folder, or of the account, the bucket, the object and the address that stands
/// in for that of R2. No secret is in it. Of another connector nobody knows
/// where it keeps its settings, nor which of them are secret, so for that it is
/// the id of its last setup. `None` when there is none.
pub(in crate::sync) fn mark(dir: &Path, connector: &str) -> Result<Option<String>, ApiError> {
    mark_in(dir, connector, &|name| std::env::var(name).ok())
}

fn mark_in(
    dir: &Path,
    connector: &str,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<String>, ApiError> {
    let place = match Connection::saved(dir, connector).place {
        Place::Folder(folder) => json!(["folder", folder.to_string_lossy()]),
        Place::Bucket {
            account,
            bucket,
            object_key,
        } => match env(R2_ENDPOINT_ENV).filter(|address| !address.trim().is_empty()) {
            Some(address) => {
                let address = address.trim().trim_end_matches('/');
                json!(["bucket", account, bucket, object_key, address])
            }
            None => json!(["bucket", account, bucket, object_key]),
        },
        Place::Unknown => match setup_id(dir)? {
            Some(id) => json!(["setup", id]),
            None => return Ok(None),
        },
    };
    let hash = Sha256::digest(json!([connector, place]).to_string());
    let hash = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(Some(hash))
}

/// The mark for a person who syncs by hand. It confirms settings from before
/// setups had an id, so they get one. Their lock is held.
pub(in crate::sync) fn confirm(dir: &Path, connector: &str) -> Result<Option<String>, ApiError> {
    let now = mark(dir, connector)?;
    if now.is_some() {
        return Ok(now);
    }
    setup_id::renew(dir)?;
    mark(dir, connector)
}

/// Refused when `store` last synced with other settings than those that `now` is
/// the mark of, or when nobody wrote down which.
pub(in crate::sync) fn are_confirmed(state: &State, now: Option<&str>) -> Result<(), ApiError> {
    match (state.settings.as_deref(), now) {
        (Some(then), Some(now)) if then == now => Ok(()),
        (Some(_), Some(_)) => Err(ApiError::bad_request(moved(&state.connector))),
        _ => Err(ApiError::bad_request(NOT_SEEN)),
    }
}

fn moved(connector: &str) -> String {
    let address = match connector {
        R2 => {
            ". The address in TASQX_R2_ENDPOINT counts too, and the daemon has the one of the \
             shell that started it"
        }
        _ => "",
    };
    format!(
        "sync: the settings of the `{connector}` connector lead to another place than at the last \
         sync of this store. Run `tasqx sync` when this store belongs there, or `tasqx sync \
         setup` to choose its place again{address}"
    )
}

/// For a connection from before the mark was kept.
pub(in crate::sync) const NOT_SEEN: &str =
    "sync: this store was set up by an older tasqx, which did not keep where it syncs. Run \
     `tasqx sync` once, and automatic sync goes on from there";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::tests::{scratch, set_up};

    fn saved(dir: &Path, connector: &str, config: &str) -> String {
        std::fs::write(dir.join("config.json"), config).unwrap();
        mark_in(dir, connector, &|_| None).unwrap().expect("a mark")
    }

    #[test]
    fn another_place_has_another_mark_and_the_same_one_the_same() {
        let dir = scratch("auto-settings");
        let one = saved(&dir, "dir", r#"{"path": "/one"}"#);
        assert_ne!(one, saved(&dir, "dir", r#"{"path": "/two"}"#));
        assert_eq!(one, saved(&dir, "dir", r#"{ "path": "/one" }"#));
        let bucket = |name: &str, key: &str| {
            let config = json!({"account_id": "ab", "bucket": name, "access_key_id": key});
            saved(&dir, "r2", &config.to_string())
        };
        assert_ne!(bucket("a", "k"), bucket("b", "k"));
        assert_eq!(bucket("a", "k"), bucket("a", "a new key for it"));
    }

    /// Review round 2: the address decides where the requests go.
    #[test]
    fn another_address_for_r2_is_another_place() {
        let dir = scratch("auto-settings-address");
        let none = saved(&dir, "r2", r#"{"account_id": "ab", "bucket": "a"}"#);
        let at = |address: &'static str| {
            let env = move |name: &str| (name == R2_ENDPOINT_ENV).then(|| address.to_string());
            mark_in(&dir, "r2", &env).unwrap().unwrap()
        };
        assert_eq!(at(" "), none, "it is not set");
        assert_ne!(at("https://one.example"), none);
        assert_ne!(at("https://one.example"), at("https://two.example"));
        assert_eq!(at("https://one.example/ "), at("https://one.example"));
    }

    /// Review round 2: a connector names its files as it likes, and can keep
    /// more than its settings in them. Nobody can try guesses of a secret
    /// against the mark.
    #[test]
    fn the_mark_of_an_unknown_connector_changes_with_each_setup_and_with_nothing_else() {
        let folder = scratch("auto-settings-own").join("own");
        std::fs::create_dir_all(&folder).unwrap();
        let write = |text: &str| std::fs::write(folder.join("saved.state"), text).unwrap();
        write("hunter2");
        assert_eq!(mark(&folder, "own").unwrap(), None, "from before the ids");
        let confirmed = confirm(&folder, "own").unwrap();
        assert!(confirmed.is_some());
        write("what it keeps of its last run");
        assert_eq!(mark(&folder, "own").unwrap(), confirmed);
        assert_eq!(confirm(&folder, "own").unwrap(), confirmed, "it stays");
        setup_id::renew(&folder).unwrap();
        assert_ne!(mark(&folder, "own").unwrap(), confirmed);
    }

    #[test]
    fn a_store_that_nobody_confirmed_waits_for_a_person() {
        let mut state = set_up();
        let once = |state: &State, now| are_confirmed(state, now).unwrap_err().message;
        assert!(once(&state, Some("x")).contains("once"));
        state.settings = Some("x".into());
        are_confirmed(&state, Some("x")).unwrap();
        assert!(once(&state, None).contains("once"));
        let moved = are_confirmed(&state, Some("y")).unwrap_err();
        assert!(moved.message.contains("another place"), "{moved}");
    }
}
