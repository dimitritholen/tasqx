//! What a daemon says of a sync that nobody watches: it is kept in a file and
//! sent to clients, so no secret may be in it (D366, D379).

use std::path::Path;

use serde_json::Value;
use tasqx_core::{remote, ApiError};

use super::connector::{remote_error, without_secrets, R2_SECRET_ENV};
use super::state::{key_path, read_key};
use crate::render::san;

/// Who hears of a sync what its connector said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Hears {
    /// A person who ran it in a terminal.
    APerson,
    /// The daemon that started it, and so its clients and the report.
    TheDaemon,
}

/// Whether `connector` is one of ours: what it can say is known, and which
/// secrets it is given too. Of another one nobody can tell what is a secret, so
/// the daemon passes on nothing that it wrote (D379).
pub(super) fn is_ours(connector: &str) -> bool {
    [super::asking::DIR, super::asking::R2].contains(&connector)
}

/// The words of one connector, for who hears of its sync.
#[derive(Debug, Clone, Copy)]
pub(super) struct Words<'a> {
    /// The connector, when nothing that it wrote may be passed on.
    unsaid: Option<&'a str>,
}

impl<'a> Words<'a> {
    pub(super) fn of(connector: &'a str, hears: Hears) -> Words<'a> {
        let is_unsaid = hears == Hears::TheDaemon && !is_ours(connector);
        Words {
            unsaid: is_unsaid.then_some(connector),
        }
    }

    /// Why a call of the connector failed.
    pub(super) fn error(&self, e: remote::Error) -> ApiError {
        // It did not run, so these are words of tasqx.
        let is_said = matches!(
            e,
            remote::Error::NotFound { .. } | remote::Error::BadName { .. }
        );
        let error = remote_error(e);
        match self.unsaid {
            Some(name) if !is_said => ApiError {
                message: format!(
                    "sync: the connector `{name}` refused or failed ({}). `tasqx sync` in a \
                     terminal shows what it said",
                    error.code.as_str()
                ),
                ..error
            },
            _ => error,
        }
    }

    /// How a message calls the snapshot that the connector gave this version.
    pub(super) fn snapshot(&self, version: &str) -> String {
        match self.unsaid {
            Some(name) => format!("snapshot of the connector `{name}`"),
            None => format!("snapshot {}", san(version)),
        }
    }

    /// What a sync did, without the version when that may not be passed on.
    pub(super) fn answer(&self, mut did: Value) -> Value {
        if self.unsaid.is_some() {
            did["version"] = Value::Null;
        }
        did
    }
}

/// `error` without the secrets that can be in its text.
pub(super) fn error_told(store: &Path, error: ApiError) -> ApiError {
    let message = told(store, &error.message);
    ApiError { message, ..error }
}

/// `message` without them.
pub(super) fn told(store: &Path, message: &str) -> String {
    without(&secrets(store), message)
}

/// `message` without `secrets`, line by line: the way out of two passphrases is a
/// list.
pub(super) fn without(secrets: &[String], message: &str) -> String {
    let secrets: Vec<&str> = secrets.iter().map(String::as_str).collect();
    let lines = message.lines().map(|line| {
        let indent = line.len() - line.trim_start().len();
        format!(
            "{}{}",
            &line[..indent],
            without_secrets(line.trim(), &secrets)
        )
    });
    lines.map(|line| san(&line)).collect::<Vec<_>>().join("\n")
}

/// The secrets that this process knows: the one of R2 in the environment, and
/// the passphrase.
fn secrets(store: &Path) -> Vec<String> {
    let secret = std::env::var(R2_SECRET_ENV).ok();
    let passphrase = read_key(&key_path(store)).ok().flatten();
    let known = secret.into_iter().chain(passphrase);
    known.filter(|s| !s.trim().is_empty()).collect()
}
