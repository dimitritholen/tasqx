//! Automatic sync (D366): the daemon runs `tasqx sync` by itself, for who
//! turned `sync.automatic` on.
//!
//! [`keeper`] is a thread of the daemon. It looks at the setting, at the store's
//! log and at `<store>.sync.json`, [`plan`] says when it is time, and it then
//! starts this same program as `tasqx sync --automatic`: a connector that is
//! slow or stuck is in another process, and holds no lock of the daemon. That
//! process is [`run`]. It asks nobody, takes a lock only when it is free, ends
//! when the daemon does or a person waits for it ([`ending`]), and writes how
//! it went ([`report`]) for `tasqx sync --status`.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::Value;
use tasqx_core::{remote, ApiError};

use super::connector::R2_SECRET_ENV;
use super::guided::automatic::NEEDS_THE_DAEMON;
use super::state::{read_state, state_path, store_path, State};
use crate::backend::Backend;

mod ending;
mod gate;
mod keeper;
mod more;
mod outcome;
mod plan;
mod report;
mod run;
mod settings;
mod standing;

pub(super) use ending::with_the_daemon;
pub(super) use gate::{Gate, Hold};
pub(super) use keeper::keep;
pub(super) use more::has_more;
pub(super) use outcome::Connection;
pub(crate) use plan::Times;
pub(super) use report::forget;
pub(super) use run::{has_news, keep_how, last_event, may_go_on, News};
pub(crate) use run::{run, run_asked};
pub(super) use settings::{are_confirmed, confirm, mark};
pub(super) use standing::standing;

/// The setting that turns it on.
pub(crate) const SETTING: &str = "sync.automatic";

/// What an automatic sync does once it has `locks`: go no further than `gate`
/// lets it.
pub(super) fn heed(gate: &Arc<Gate>, locks: Vec<PathBuf>) {
    gate.has(locks);
    ending::with_the_gate(Arc::clone(gate));
}

/// Whether it is on, read from the file every time: the daemon asks for as long
/// as it runs, and another process writes it.
pub(super) fn is_on() -> bool {
    crate::config_cmd::config_is_enabled_now(SETTING)
}

/// What a sync `did`, and why automatic sync cannot go on from it (`blocked`):
/// it would only ask for this same sync again. Nothing for who has it off.
pub(super) fn with_blocked(mut did: Value, blocked: Option<String>) -> Value {
    if let Some(why) = blocked.filter(|_| is_on()) {
        did["automatic_blocked"] = Value::String(why);
    }
    did
}

pub(super) fn turn(on: bool) -> Result<(), ApiError> {
    let setting = crate::config::find(SETTING).expect("sync.automatic is a registered setting");
    let value = if on { "true" } else { "false" };
    crate::config::write_value(None, setting, value).map(|_| ())
}

/// What `tasqx config set` says under a setting that turned this on, a line
/// each; nothing for any other.
pub(crate) fn told_when_set(be: &mut Backend, key: &str, value: &str) -> Vec<String> {
    if key != SETTING || value != "true" {
        return Vec::new();
    }
    let state = store_path(be).and_then(|store| read_state(&state_path(&store)));
    let mut told = vec![NEEDS_THE_DAEMON.to_string()];
    match state {
        Ok(Some(state)) => {
            let env = |name: &str| std::env::var(name).ok();
            let names = only_in_the_environment(&state.connector, &env);
            told.extend((!names.is_empty()).then(|| about_the_environment(&names)));
            if state.settings.is_none() {
                let once = settings::NOT_SEEN.strip_prefix("sync: ");
                told.extend(once.map(|once| format!("{}.", capital(once))));
            }
        }
        Ok(None) => told.push("Sync is not set up yet: `tasqx sync setup` does that.".into()),
        // Every command on sync says so.
        Err(_) => {}
    }
    told
}

fn capital(text: &str) -> String {
    let (first, rest) = text.split_at(1);
    first.to_uppercase() + rest
}

/// What only a shell knows of the connection of this store, which a daemon
/// that was started elsewhere lacks. `connector`: the one it syncs through.
pub(super) fn only_in_the_environment(
    connector: &str,
    env: &dyn Fn(&str) -> Option<String>,
) -> Vec<&'static str> {
    if connector != super::asking::R2 {
        return Vec::new();
    }
    let set = |name: &&str| env(name).is_some_and(|value| !value.trim().is_empty());
    let names = [R2_SECRET_ENV, "TASQX_R2_ENDPOINT"];
    names.into_iter().filter(set).collect()
}

/// What to say when it is turned on for who set these in a shell.
pub(super) fn about_the_environment(names: &[&str]) -> String {
    let (it, is) = match names.len() {
        1 => ("it", "is"),
        _ => ("them", "are"),
    };
    format!(
        "{} {is} set in this shell. The daemon has {it} only when you start it from a shell \
         that sets {it} too.",
        names.join(" and ")
    )
}

/// Whether the remote was at this version when this store last synced.
fn is_where_it_was(state: &State, found: &[remote::Snapshot]) -> bool {
    matches!(found, [only] if state.version.as_deref() == Some(only.version.as_str()))
}
