//! `tasqx sync --automatic`, which the daemon starts: a sync that asks nobody
//! and pushes only what is news to the remote.

use std::collections::HashSet;

use serde_json::{json, Value};
use tasqx_core::remote::Snapshot;
use tasqx_core::{ApiError, ErrorCode};

use super::{ending, is_where_it_was, report};
use crate::backend::Backend;
use crate::sync::lock::By;
use crate::sync::run_loop::Tally;
use crate::sync::state::store_path;
use crate::theme::Ctx;

pub(crate) fn run(be: &mut Backend, ctx: &Ctx) -> crate::CmdOutcome {
    ending::with_the_daemon();
    let store = store_path(be)?;
    let ended = crate::sync::sync_once(be, &store, By::Itself);
    match &ended {
        Ok(did) => report::went_well(&store, did),
        // Another one has the lock, or other computers push all the time. It
        // comes back soon.
        Err(e) if e.code == ErrorCode::Conflict => {}
        Err(e) => report::failed(&store, e),
    }
    let did = ended?;
    let text = crate::render::synced(ctx, &did);
    Ok((did, text))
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
    tally.changed_here = last_event(be)? != mark;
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

/// Whether `export` holds an event of a task or a note that `snapshot` lacks:
/// a cloud client can put another computer's copy in the place of ours, and say
/// nothing.
///
/// Not whether they differ. Two stores that hold the same history can differ for
/// good, in the number of a task or the words of a project, and a merge joins
/// projects by name and docs by source, so the events of those are under an id
/// that the other store does not have. Each would push over the other for ever.
pub(in crate::sync) fn has_more(export: &Value, snapshot: &[u8]) -> bool {
    let Ok(snapshot) = serde_json::from_slice::<Value>(snapshot) else {
        return true;
    };
    fn ids(doc: &Value) -> HashSet<&str> {
        let events = doc["events"].as_array().map(Vec::as_slice);
        let events = events.unwrap_or_default().iter();
        let events = events.filter(|e| e["entity"] == "task" || e["entity"] == "note");
        events.filter_map(|event| event["id"].as_str()).collect()
    }
    !ids(export).is_subset(&ids(&snapshot))
}

#[cfg(test)]
mod tests;
