//! The words of a refusal, for who has no terminal, without a secret.

use std::path::Path;

use tasqx_core::remote::Values;
use tasqx_core::ApiError;

use crate::sync::connector::R2_SECRET_ENV;
use crate::sync::reason::Reason;
use crate::sync::state::{key_path, read_key};
use crate::sync::told::without;

/// Of a connection that is not the one that the person was shown.
pub(super) const MOVED: &str =
    "sync: another setup changed where this store syncs in the meantime. Nothing was changed. \
     Look where it syncs now, and choose again";

/// The secrets that can be in a text: the `typed` ones, and what this process
/// can read. They are read before the step, which may write another passphrase.
///
/// No connector ever gets a passphrase, so one so short that it is in ordinary
/// words is not looked for: that would withhold each sentence that has them.
pub(super) fn secrets(store: Option<&Path>, typed: &Values) -> Vec<String> {
    let mut typed = typed.clone();
    let passphrase = typed.remove("passphrase");
    let saved = store.and_then(|store| read_key(&key_path(store)).ok().flatten());
    let passphrases = passphrase.into_iter().chain(saved);
    let passphrases = passphrases.filter(|p| p.trim().chars().count() >= 4);
    let given = typed.into_values().chain(std::env::var(R2_SECRET_ENV).ok());
    let given = given.filter(|s| !s.trim().is_empty());
    given.chain(passphrases).collect()
}

/// `error` without `secrets`. The words for a script name variables, which
/// nobody set here.
pub(super) fn told(secrets: &[String], error: ApiError) -> ApiError {
    let message = if Reason::WrongPassphrase.is_of(&error) {
        "sync: that is not the passphrase of the copy that is there. Nothing was changed"
    } else if Reason::ConnectionChanged.is_of(&error) {
        MOVED
    } else {
        &error.message
    };
    ApiError {
        message: without(secrets, message),
        ..error
    }
}
