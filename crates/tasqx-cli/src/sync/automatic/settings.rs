//! Whether a store still syncs where it did. Every store in one folder that
//! uses a connector shares its settings (#229), so a setup of one can move
//! another. A person who syncs by hand sees where that goes; the daemon does not
//! ask, so it stops (D366).

use std::path::Path;

use serde_json::json;
use sha2::{Digest, Sha256};
use tasqx_core::{remote, ApiError};

use crate::sync::connection::{Connection, Place};
use crate::sync::connector::remote_error;
use crate::sync::state::State;

/// What is kept of the place where `connector` syncs `store`: a hash of the
/// folder, or of the account, the bucket and the object. No secret is in it. Of
/// another connector nobody knows which of its settings are secret, so for that
/// it is when they were written.
pub(in crate::sync) fn mark(store: &Path, connector: &str) -> Result<String, ApiError> {
    let place = match Connection::saved(store, connector)?.place {
        Place::Folder(folder) => json!(["folder", folder.to_string_lossy()]),
        Place::Bucket {
            account,
            bucket,
            object_key,
        } => json!(["bucket", account, bucket, object_key]),
        Place::Unknown => json!(["written", written(store, connector)?]),
    };
    let hash = Sha256::digest(json!([connector, place]).to_string());
    Ok(hash.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn written(store: &Path, connector: &str) -> Result<Option<String>, ApiError> {
    let dir = remote::state_dir(store, connector).map_err(remote_error)?;
    let file = std::fs::metadata(dir.join("config.json"));
    let at = file.and_then(|file| file.modified()).ok();
    let since = at.and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok());
    Ok(since.map(|since| since.as_nanos().to_string()))
}

/// Refused when `store` last synced with other settings than those that `now` is
/// the mark of, or when nobody wrote down which.
pub(in crate::sync) fn are_confirmed(state: &State, now: &str) -> Result<(), ApiError> {
    let connector = &state.connector;
    match state.settings.as_deref() {
        Some(then) if then == now => Ok(()),
        Some(_) => Err(ApiError::bad_request(format!(
            "sync: the settings of the `{connector}` connector lead to another place than at the \
             last sync of this store. Every store in this folder shares them, so the setup of \
             another store can have changed them. Run `tasqx sync` when this store belongs there \
             too, or `tasqx sync setup` to choose its place again"
        ))),
        None => Err(ApiError::bad_request(NOT_SEEN)),
    }
}

/// For a connection from before the mark was kept.
pub(in crate::sync) const NOT_SEEN: &str =
    "sync: this store was set up by an older tasqx, which did not keep where it syncs. Run \
     `tasqx sync` once, and automatic sync goes on from there";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::tests::{scratch, set_up};

    fn saved(store: &Path, connector: &str, config: &str) -> String {
        let dir = store.with_file_name("remotes").join(connector);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.json"), config).unwrap();
        mark(store, connector).unwrap()
    }

    #[test]
    fn another_place_has_another_mark_and_the_same_one_the_same() {
        let store = scratch("auto-settings").join("tasks.db");
        let one = saved(&store, "dir", r#"{"path": "/one"}"#);
        assert_ne!(one, saved(&store, "dir", r#"{"path": "/two"}"#));
        assert_eq!(one, saved(&store, "dir", r#"{ "path": "/one" }"#));
        let bucket = |name: &str, key: &str| {
            let config = json!({"account_id": "ab", "bucket": name, "access_key_id": key});
            saved(&store, "r2", &config.to_string())
        };
        assert_ne!(bucket("a", "k"), bucket("b", "k"));
        assert_eq!(bucket("a", "k"), bucket("a", "a new key for it"));
    }

    /// Nobody can try guesses of a secret against it.
    #[test]
    fn the_mark_of_an_unknown_connector_does_not_depend_on_what_is_in_its_file() {
        let store = scratch("auto-settings-own").join("tasks.db");
        let file = store.with_file_name("remotes/own/config.json");
        let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        let marks = ["hunter2", "hunter3"].map(|secret| {
            saved(&store, "own", secret);
            let file = std::fs::File::options().write(true).open(&file).unwrap();
            file.set_modified(at).unwrap();
            mark(&store, "own").unwrap()
        });
        assert_eq!(marks[0], marks[1]);
        assert_ne!(marks[0], saved(&store, "own", "hunter3"), "written again");
    }

    #[test]
    fn a_store_that_nobody_confirmed_waits_for_a_person() {
        let mut state = set_up();
        assert!(are_confirmed(&state, "x")
            .unwrap_err()
            .message
            .contains("once"));
        state.settings = Some("x".into());
        are_confirmed(&state, "x").unwrap();
        let moved = are_confirmed(&state, "y").unwrap_err();
        assert!(moved.message.contains("another place"), "{moved}");
    }
}
