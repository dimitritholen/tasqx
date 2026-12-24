//! `tasqx sync --automatic`, which the daemon starts: a sync that asks nobody
//! and pushes only what is news to the remote.

use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Value};
use tasqx_core::remote::Snapshot;
use tasqx_core::{ApiError, ErrorCode};

use super::gate::Gate;
use super::{ending, is_on, is_where_it_was, report};
use crate::backend::Backend;
use crate::sync::child::beside;
use crate::sync::lock::By;
use crate::sync::run_loop::Tally;
use crate::sync::state::store_path;
use crate::sync::told::{error_told, Hears};
use crate::sync::Order;
use crate::theme::Ctx;

pub(crate) fn run(be: &mut Backend, ctx: &Ctx) -> crate::CmdOutcome {
    let gate = Arc::new(Gate::new(|| !is_on()));
    ending::with_the_daemon(Arc::clone(&gate));
    let store = store_path(be)?;
    ended(be, ctx, &store, By::Itself, &gate)
}

/// `tasqx sync --asked`: the daemon starts it because a client asked (D379). It
/// is a sync by a person, who hears of it from the daemon.
pub(crate) fn run_asked(be: &mut Backend, ctx: &Ctx) -> crate::CmdOutcome {
    let gate = Arc::new(Gate::open());
    ending::with_the_daemon(Arc::clone(&gate));
    let store = store_path(be)?;
    ended(be, ctx, &store, By::Person, &gate)
}

/// Sync, and answer the daemon, which passes it on.
fn ended(be: &mut Backend, ctx: &Ctx, store: &Path, by: By, gate: &Arc<Gate>) -> crate::CmdOutcome {
    let hears = Hears::TheDaemon;
    let (ended, ran_on) = crate::sync::sync_once(be, store, Order { by, hears, gate });
    let did = beside(ended.map_err(|e| error_told(store, e)), &ran_on)?;
    let text = crate::render::synced(ctx, &did);
    Ok((did, text))
}

/// Keep how a sync `ended` for `tasqx sync --status`. The store's lock is still
/// held, so no setup or disconnect comes between the two.
pub(in crate::sync) fn keep_how(store: &Path, by: By, ended: &Result<Value, ApiError>) {
    match (by, ended) {
        (By::Person, Ok(_)) => report::forget_failure(store),
        // Whoever started it hears why.
        (By::Person, Err(_)) => {}
        (By::Itself, Ok(did)) => report::went_well(store, did),
        // Another one has the lock or waits for it, it was turned off, or other
        // computers push all the time. It comes back soon.
        (By::Itself, Err(e)) if e.code == ErrorCode::Conflict => {}
        (By::Itself, Err(e)) => report::failed(store, e),
    }
}

/// What an automatic sync has to do with what the remote holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::sync) enum News {
    /// Nothing: neither side changed.
    None,
    /// The remote is where it was. It is not merged again, only pushed over.
    OnlyHere,
    /// The remote holds something else.
    There,
}

/// The id of the last event in the log, empty when there is none.
pub(in crate::sync) fn last_event(be: &mut Backend) -> Result<String, ApiError> {
    let last = be.call("event.list", &json!({ "order": "append", "limit": 1 }))?;
    let id = last.pointer("/events/0/id").and_then(Value::as_str);
    Ok(id.unwrap_or_default().to_string())
}

/// Before the first pull: whether anything changed here since the last sync,
/// and whether this is still the store that synced.
pub(in crate::sync) fn may_go_on(be: &mut Backend, tally: &mut Tally) -> Result<(), ApiError> {
    let Some(mark) = tally.renumbered.state.event.clone() else {
        // No sync has said what the remote holds of this store.
        tally.changed_here = true;
        return Ok(());
    };
    tally.sees(Some(&mark));
    tally.finds(Some(&last_event(be)?));
    let found = be.call("event.list", &json!({ "id": mark, "limit": 1 }));
    if mark.is_empty() || found?["count"] == 1 {
        return Ok(());
    }
    Err(ApiError::bad_request(
        "sync: this store was replaced, or put back from an older copy: what it synced last is \
         not in it. Automatic sync does not mix it with the shared copy. Run `tasqx sync` when \
         this is the store to sync, or `tasqx sync setup` to give it a copy of its own",
    ))
}

/// What there is to do with `found`, before any of it is opened.
pub(in crate::sync) fn has_news(tally: &Tally, found: &[Snapshot]) -> Result<News, ApiError> {
    let state = &tally.renumbered.state;
    if found.is_empty() && state.version.is_some() {
        return Err(ApiError::internal(
            "sync: the shared copy was there at the last sync and is gone. Automatic sync does \
             not start a new one. Look whether its folder or bucket is still in place. When the \
             copy is gone for good, `tasqx sync` puts it back from this computer",
        ));
    }
    Ok(
        match is_where_it_was(state, found) && state.event.is_some() {
            true if tally.changed_here => News::OnlyHere,
            true => News::None,
            false => News::There,
        },
    )
}

#[cfg(test)]
mod tests;
