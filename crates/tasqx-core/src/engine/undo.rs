//! `event.revert` — the undo safety net (DESIGN.md §5 example 12, §10).
//!
//! # The three rules this file exists to keep
//!
//! **1. Undo never rewrites or deletes an event.** It appends a *compensating*
//! mutation, so the log reads "X happened, then it was undone" rather than "X
//! never happened". D3 builds sync on this log and `event.list` is the audit
//! trail; a history that quietly loses rows is a history no consumer can trust,
//! and a peer that already replicated the removed row would never learn it was
//! meant to be gone.
//!
//! **2. Only a closed, explicit set of operations is undoable** —
//! [`UNDOABLE_OPS`]. Everything else refuses BY NAME and says what
//! taking it back would actually have required, from [`NOT_UNDOABLE`]. Guessing
//! an inverse is how an undo silently corrupts a store: most of the ops here
//! record what the caller ASKED for, not what changed, and the two differ
//! exactly where it hurts (see `tag.add` and `dependency.add` below).
//!
//! **3. A compound effect is undone atomically or not at all.** Completing a
//! recurring task spawns the next occurrence and `task.done` can record a token
//! measurement in the same transaction; undoing the completion while leaving
//! either behind is a store nobody asked for. D215 therefore undoes a
//! completion together with its untouched spawn, and refuses when the spawn was
//! touched or a measurement was recorded, naming which.
//!
//! # Two decisions this file makes, and why
//!
//! **How far back: exactly one step, the newest row in the whole log.** Not a
//! bounded walk, and not scoped to a task. This is not caution, it is what makes
//! the five inverses provably exact: *nothing has happened since*, so the state
//! each inverse writes back is the state that operation found. The moment undo
//! reaches past the newest event — whether by walking to the newest *undoable*
//! one, or by scoping to `#42` and skipping whatever happened elsewhere — later
//! events may have read or overwritten the very fields it is about to restore,
//! and the inverse becomes a guess dressed up as a guarantee. Dependency edges
//! make that concrete: an edge spans two tasks, so "the last event on #42" can
//! be undone by a change recorded against #7.
//!
//! **And "newest" means appended last, not sorted highest (#422).** The row is
//! chosen by `rowid`, SQLite's own record of the order the rows arrived, rather
//! than by `id`. `id` reads like the right key — the engine mints UUIDv7, and
//! UUIDv7 sorts by time — but the engine is not the only writer: `store.import`
//! replays an event under the id its document carried, so an id no clock here
//! ever minted can sit in the log for good, and one above `f` outranks every
//! write made after it for the life of the store. `event.list` still orders by
//! id, which is a display of the audit trail and survives a row out of place;
//! this is a mutation, and the same mistake either refuses the user's own last
//! change by somebody else's name or, where the foreign row happens to carry an
//! undoable op, reverses that instead and reports it as a success.
//!
//! One consequence of the same rule is worth stating rather than discovering:
//! an import writes an event per row it touches, so `undo` straight after one
//! refuses, naming `import`. That is this section doing its job — an import IS
//! something that has happened since, and the five inverses are exact only
//! while nothing has.
//!
//! The cost is stated rather than hidden: `undo` twice in a row is a refusal,
//! because the newest event is then the `undo` itself, and `undo` is not in the
//! closed set. There is no redo.
//!
//! **And the second cost, which is easier to miss.** "The newest event" is not
//! the same as "the last command you typed". A verb that changed nothing writes
//! no event — that is the rule every mutation here follows and the one the
//! whole-surface guard in tests/engine.rs enforces — so a command that answered
//! ok while doing nothing is invisible to undo, which then reverses the change
//! BEFORE it. Two verbs reach that state deliberately: `dependency.remove` on an
//! edge that is not there (a documented no-op, relationships.rs) and `task.start`
//! on a task already running (idempotent, task.rs). Type `undep 1 2` against an
//! edge that never existed and then `undo`, and undo takes back the annotation
//! you wrote before it.
//!
//! That is not fixed by teaching undo to guess which command the user meant —
//! it has no session and no way to know. It is fixed by the answer: undo names
//! the operation, the task and what it restored precisely so the reader can see
//! it hit something other than what they were aiming at, while the text it
//! removed is still in the answer and still in the log's payload. The property
//! is pinned by
//! `undo_reaches_past_a_command_that_answered_ok_without_recording_anything`,
//! so it cannot drift into being untrue in either direction unnoticed.
//!
//! **What it covers: task edits.** Projects and memory docs are named things a
//! user re-states in one word (`tasqx use work`, `tasqx memory rm <id>`), and
//! both carry effects the log does not fully record — archiving may also have
//! cleared the store's default project, and a `memory.add` written by
//! `memory.import` replaced a same-source doc whose text is already gone. Task
//! edits are the ones made in bulk and by muscle memory, and the ones where
//! "what exactly did that just change?" is hard to answer afterwards.

use super::*;

/// The operations `event.revert` will undo, and the only ones it ever will.
///
/// Membership is not a matter of taste. Each of these is *exactly*
/// invertible from its own event payload plus the state the store is in when
/// undo runs, with nothing left to infer:
///
///  * **`stop`** — the payload carries `tracked`, the seconds the closed
///    interval contributed, so the interval can be reopened and those seconds
///    taken back off the total. (See `revert_stop` for the one thing this does
///    NOT reproduce to the byte, and why the number that matters is exact. A
///    code span and not a `[link]`, because that function is private: rustdoc
///    resolves such a link only under `--document-private-items` and 404s it for
///    everyone reading the published page, which `-D rustdoc::private_intra_doc_links`
///    rejects. `storage::open_read_only` records the same trade for the same
///    reason — the span, not an `#[allow]`.)
///  * **`done`** (D215) — the payload carries `from`, the status the completion
///    left, `completed` and `interval_started`, which together give the
///    interval it closed to the second, and `checks_before`, what each proven
///    criterion held. A recurring task's spawned instance is removed with it
///    when nothing has touched that instance; a token measurement recorded in
///    the same call is not something undo can retract, so that case refuses.
///    The spawn's `add` is the newest event then, so undo reads past it to the
///    `done` it belongs to.
///  * **`cancel`** (D215) — `from` and `interval` (the seconds folded into the
///    total) are in the payload.
///  * **`modify`** (D215) — the payload carries `before`, the value of every
///    column the call wrote. An event from before that was recorded refuses.
///  * **`tag.add`** (D215) — the payload carries `added`, the tags the call
///    really attached, as distinct from the ones it asked for. An event from
///    before that was recorded refuses.
///  * **`tag.remove`** — D52 makes the removal all-or-nothing behind a
///    pre-check, so every tag the payload names was demonstrably attached before
///    the call and was demonstrably detached by it. Re-attaching exactly those
///    names restores exactly the previous set.
///  * **`dependency.remove`** — the handler writes its event only when a row was
///    really deleted (`if removed > 0`), so the payload's `depends_on` names an
///    edge that existed and is now gone.
///  * **`annotation.add`** — the payload carries the annotation's `id`, and the
///    row it names is the whole of what the call created.
///  * **`annotation.update`** (D165) — the payload carries the body the edit
///    replaced as `previous`, and the edit touched nothing but that body (and
///    the task's `rev`, which undo bumps anyway).
///  * **`annotation.move`** (D211) — the payload carries the note's `id` and the
///    task it left (`from`), and the move touched nothing but that note's
///    `task_id` (and both tasks' `rev`, which undo bumps anyway). The event is
///    recorded on the destination, so `task` here is where the note is now.
///  * **`accept`** (D238) — the only write is `triage` -> `pending` on that
///    task (and its `rev`), so storing `triage` again restores it, provided the
///    task is still open and not running.
///  * **`adjust_tracked`** (D166) — the payload carries `delta_seconds`, the
///    exact figure added to both `tracked_seconds` and
///    `tracked_adjustment_seconds`, so subtracting it restores both to the
///    second. It exists to be the correction that can itself be corrected.
///
/// A sixth entry needs the same proof, in writing, before it joins them: the
/// guard `every_event_op_the_engine_writes_is_either_undoable_or_refused_by_name`
/// (tests/engine.rs) forces every op the engine can write into this list or into
/// [`NOT_UNDOABLE`], so the choice is always made deliberately — but it cannot
/// check that a listed inverse is *correct*.
pub const UNDOABLE_OPS: [&str; 12] = [
    "stop",
    "done",
    "cancel",
    "modify",
    "tag.add",
    "tag.remove",
    "dependency.remove",
    "annotation.add",
    "annotation.update",
    "annotation.move",
    "adjust_tracked",
    "accept",
];

/// Every other op the engine writes, paired with the reason `undo` refuses it
/// and — the half that makes a refusal useful — what does take it back.
///
/// This is a closed vocabulary checked against the writers: the guard named in
/// [`UNDOABLE_OPS`] reads every `insert_event` call out of the engine sources
/// and fails if an op is in neither table, or if a table names an op nothing
/// writes any more. A new mutation therefore arrives here the day it is written,
/// instead of falling through to a message that says nothing.
///
/// One line each (#736 part B): the load-bearing property is that every
/// refusal names the sanctioned inverse — the CLI verb or API call that takes
/// it back — not the length of the explanation before it. The full essay each
/// of these used to be, with the D-number or issue behind it, lives in git
/// history and in this module's header for the shared shapes (payload
/// records the new value, not the old one; an id-only event with nothing else
/// to invent from; idempotent writes the log cannot tell apart).
pub const NOT_UNDOABLE: &[(&str, &str)] = &[
    (
        "duplicate",
        "Marking a duplicate cancelled the proposal, moved its notes and its dependents to the \
         original and linked the two in one step (D238). `tasqx reopen <ref>` brings its status \
         back to triage, but the notes, the dependents and the `duplicates` link stay on the \
         original: `tasqx annotate <original> --move <note> --to <ref>` moves a note back, \
         `tasqx undep`/`tasqx dep` re-point a dependent, and `tasqx api link.remove {id}` drops \
         the link.",
    ),
    (
        "add",
        "A task cannot be un-created without stranding the short_id D4 promises never to \
         recycle; `tasqx cancel <ref>` retires it instead.",
    ),
    (
        "start",
        "Starting auto-stops whatever else was running (D6) as its own trailing events; \
         `tasqx stop <ref>` closes the interval you just opened.",
    ),
    (
        "claim",
        "A claim is a lease another agent may already have read and stepped around (D236); \
         `tasqx release <ref>` gives it up.",
    ),
    (
        "renew",
        "A renewal records the new expiry, not the one it replaced (D236); `tasqx release \
         <ref>` gives the claim up, or `tasqx claim <ref> --lease` sets another length.",
    ),
    (
        "release",
        "The lease may already have been taken by somebody else since (D236); `tasqx claim \
         <ref>` takes it again if it is still free.",
    ),
    (
        "takeover",
        "The previous holder's lease had expired and is not put back (D236); `tasqx release \
         <ref>` gives the claim up.",
    ),
    (
        "reopen",
        "Reopening clears `completed` without recording the instant it cleared; `tasqx done \
         <ref>` completes it again with a real one.",
    ),
    (
        "check.add",
        "A criterion cannot be un-added: the positions of every check after it have already \
         closed over the gap; `tasqx check rm <ref> <id>` takes it back.",
    ),
    (
        "check.set",
        "A `check.set` event records only the state it was SET to, never what it replaced; \
         `tasqx check set <ref> <id> <state>` puts back whatever it should have been.",
    ),
    (
        "check.remove",
        "The row is gone and the event carries only its id, not the body, state or position it \
         held; `tasqx check add` writes the criterion again, at the end.",
    ),
    (
        "tag.normalize",
        "The D172 migration folding a legacy tag into its normalized form may have merged two \
         tags irreversibly; `tasqx tag`/`tasqx untag <ref> <tag>` set the tags to whatever they \
         should be.",
    ),
    (
        "dependency.add",
        "The edge is inserted with INSERT OR IGNORE, so the event cannot tell an edge this call \
         created from one already there; `tasqx undep <ref> <blocker>` removes the edge you \
         name.",
    ),
    (
        "token.add",
        "A token measurement is the only record of what a turn cost, and a self-report cannot \
         be recomputed; `tasqx tokens recompute` re-derives measurements, or `token.remove \
         {measurement_id}` over the API (#210) retracts one written in error.",
    ),
    (
        "token.remove",
        "Deleting a measurement is itself the correction (#210); reinserting it would mint a \
         new id and stamp, not restore the one that left; `tasqx api token.add` re-adds the \
         counts this event's payload still names.",
    ),
    (
        "tokens.attributed",
        "Same as `token.add`: a measurement is evidence of spend, not an edit to undo; \
         `tasqx tokens recompute` is the sanctioned way to redo attribution over stored \
         windows (D50).",
    ),
    (
        "git.ref",
        "A `git.ref` event is bookkeeping of what a PR event reported, and undo steps over it to \
         the change before (D239); the transition it caused (`start`, `done`, a note) is its own \
         event and undoes on its own.",
    ),
    (
        "reminded",
        "A `reminded` event is the dedupe key stopping a reminder firing twice, not a store \
         change; `tasqx modify <ref> --clear remind` stops the reminder instead.",
    ),
    (
        "briefed",
        "A `briefed` event records that a task was read for, not a change to it, and undo steps \
         over it to the change before; nothing needs taking back.",
    ),
    (
        "create",
        "A project cannot be un-created: its NAME is what every task in it stores; `tasqx \
         archive <name>` takes it out of rotation instead.",
    ),
    (
        "use",
        "Putting the old default project back is itself a `use`, which must re-check D22's \
         archived-project rule the previous name may now trip; `tasqx use <name>` says which \
         project you mean.",
    ),
    (
        "archive",
        "Putting a project back is `project.unarchive`, and the archive may also have cleared \
         the store's default project, which the log does not restore; `tasqx unarchive <name>` \
         brings the project back, `tasqx use <name>` re-aims the default.",
    ),
    (
        "unarchive",
        "Archiving a project again is its own decision with its own report of the open work it \
         leaves; `tasqx archive <name>` does it.",
    ),
    (
        "import",
        "An import writes one document across many events in a single transaction; undoing one \
         event would take back only a fraction of it — import a fresh document instead.",
    ),
    (
        "memory.add",
        "The doc a `memory.import`/`refresh` (#789) replaced is already gone by the time this \
         event is written; `tasqx memory rm <id>` removes the doc you name.",
    ),
    (
        "memory.remove",
        "The event records the doc's id, source and project, not its title or text; \
         `tasqx memory add` re-files it, or `tasqx memory import` restores it from its file.",
    ),
    (
        "memory.update",
        "The event records the doc's NEW fields, never what they replaced; `tasqx memory \
         update` again with the old text is the way back.",
    ),
    (
        "note.add",
        "A note is not a task and undo walks the task log (D241); `tasqx api note.remove \
         {\"id\": <id>}` deletes the note you name.",
    ),
    (
        "note.update",
        "The event records the note's NEW project, status and rev, never the body it \
         replaced (D241); `tasqx api note.update` again with the old values is the way back.",
    ),
    (
        "note.remove",
        "The event records the note's id and project, not its text, so there is nothing to \
         put back (D241); `tasqx api note.add` files it again.",
    ),
    (
        "note.promote",
        "Promotion is final (D241): it wrote a task or a memory doc and archived the note as \
         its record. If that task or doc is unwanted, `tasqx cancel <ref>` or `tasqx memory rm \
         <id>` it, and add a new note to capture the idea again.",
    ),
    (
        "undo",
        "There is no redo: reversing an undo would only toggle the same change back and forth \
         forever; change it again with the verb that changes it.",
    ),
    (
        "link.add",
        "An `add` is idempotent (D160), so the event cannot tell an edge this call created from \
         one already there; `tasqx api link.remove {id}` deletes the edge the response names.",
    ),
    (
        "link.remove",
        "The row is gone and the event carries the link's id, ends and relation, not its \
         metadata or when it was made; `tasqx api link.add` writes the edge again.",
    ),
    (
        "annotation.remove",
        "D113: the body is overwritten in the same statement that records the removal, so \
         nothing is left in the row to restore; `tasqx annotate <ref> <text>` writes a fresh \
         note.",
    ),
];

impl Engine {
    // ---- event.revert --------------------------------------------------------

    /// `event.revert` — undo the newest event in the log. Takes no params.
    ///
    /// No `ref`, no `limit`, no `dry_run`: see this module's header for why "the
    /// newest event, or nothing" is the only position from which the inverses
    /// are exact rather than plausible — and, in the same place, why the newest
    /// EVENT can be older than the last command the user typed.
    ///
    /// Answers with what it undid — the operation, the task's short_id and
    /// title, and a per-op `restored` object — because "ok" is precisely the
    /// answer a user cannot check. Refuses with `conflict` when the newest event
    /// is outside [`UNDOABLE_OPS`], and with `not_found` when there is no event
    /// at all.
    pub fn event_revert(&self) -> Result<Value, ApiError> {
        self.event_revert_with(&json!({}))
    }

    /// `event.revert {ref?, expected_rev?}` — [`Engine::event_revert`], made
    /// conditional (#638). With `ref`, the newest event must be that task's;
    /// with `expected_rev` too, the task must still be at that rev. Either
    /// miss is a `conflict` and nothing is undone, so a client undoing its own
    /// last write (the board's toast) can never take back a write somebody
    /// made after it. Without them it is the unconditional undo it always was.
    pub fn event_revert_with(&self, p: &Value) -> Result<Value, ApiError> {
        let expected_rev = opt_i64(p, "expected_rev")?;
        let guarded = p.get("ref").is_some_and(|r| !r.is_null());
        if expected_rev.is_some() && !guarded {
            return Err(ApiError::bad_request(
                "`expected_rev` names a task's rev, so it needs that task's `ref`",
            ));
        }
        // Everything happens inside one IMMEDIATE transaction: the read of "the
        // newest event" is the whole basis for the inverses being exact, so it
        // has to be taken under the write lock. Reading it first and locking
        // afterwards would let a racing writer append between the two, and undo
        // would then reverse an operation that is no longer the last one.
        let tx = self.begin_mutation()?;
        // Newest means appended last, which is `rowid` and nothing else (#422).
        // The two columns that read like better keys both lose:
        //
        //  * `id` is what this used to order by, reasoning that the engine mints
        //    UUIDv7 and UUIDv7 sorts by time. Both halves are true and the
        //    conclusion is still false, because the engine is not the only
        //    writer: `store.import` replays an event under the id its document
        //    carried, verbatim, since a re-import of a shared history has to be
        //    a no-op rather than a duplicate. One imported id above `f` — the
        //    top digit a UUID prints — therefore outranks every write made
        //    afterwards for the life of the store, not for a window.
        //  * `ts` cannot order this table at all. It is TEXT with no COLLATE,
        //    written by `Timestamp::to_string()`, and jiff prints a
        //    variable-length fractional second that it omits when zero, so
        //    SQLite answers `'…:10.5Z' >= '…:10Z'` with 0. D59 records that same
        //    trap costing `event.list`'s `from` bound every fractional event in
        //    its boundary second, and an index on `ts` would only have made the
        //    wrong answer fast.
        //
        // `rowid` is SQLite's own record of the order the rows arrived. It is
        // already what the daemon's watermark, the attribution cursor and the
        // token window mean by "since", it cannot be written by a document, and
        // it needs no migration to be right about a store that has been carrying
        // a foreign id since before this was fixed. It is deliberately NOT the
        // ordering `event.list` publishes, which is still by id — see the
        // module header.
        let newest: Option<(String, String, String, Option<String>, String)> = tx
            .query_row(
                "SELECT id, entity_id, op, payload, ts FROM events WHERE op NOT IN ('briefed', 'git.ref') \
                 ORDER BY rowid DESC LIMIT 1",
                [],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, String>(4)?,
                    ))
                },
            )
            .optional()?;
        let Some((mut event_id, mut entity_id, mut op, mut payload, mut event_ts)) = newest else {
            return Err(ApiError::not_found(
                "there is nothing to undo — this store's event log is empty",
                None,
            ));
        };

        // D215: completing a recurring task writes `done` and then the next
        // instance's `add`, so the newest event is that `add`. When the event
        // before it is the `done` of the task it was spawned from, the pair is
        // one completion and undo takes it back as one.
        let mut spawn: Option<String> = None;
        if op == "add" {
            let spawned_from = payload
                .as_deref()
                .and_then(|s| serde_json::from_str::<Value>(s).ok())
                .and_then(|v| v["spawned_from"].as_str().map(String::from));
            if let Some(from) = spawned_from {
                let prior: Option<(String, String, String, Option<String>, String)> = tx
                    .query_row(
                        "SELECT id, entity_id, op, payload, ts FROM events \
                         WHERE op NOT IN ('briefed', 'git.ref') ORDER BY rowid DESC LIMIT 1 OFFSET 1",
                        [],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                    )
                    .optional()?;
                if let Some(p) = prior.filter(|p| p.2 == "done" && p.1 == from) {
                    spawn = Some(entity_id);
                    (event_id, entity_id, op, payload, event_ts) = p;
                }
            }
        }

        if guarded {
            let mine = self.resolve_ref_on(&tx, p)?;
            if mine.id != entity_id {
                return Err(ApiError::new(
                    crate::ErrorCode::Conflict,
                    format!(
                        "the newest event is not on #{}: something else was written since, so \
                         undoing now would take back that instead; nothing was undone",
                        mine.short_id
                    ),
                    Some(json!({ "current": mine.rev,
                                 "task": { "short_id": mine.short_id, "title": mine.title } })),
                ));
            }
            super::task::guard_rev(expected_rev, &mine)?;
        }

        if !UNDOABLE_OPS.contains(&op.as_str()) {
            return Err(not_undoable(&op, &event_ts));
        }

        // A payload that will not parse cannot be inverted from. `Value::Null`
        // rather than an error here so the per-op arms below each say what they
        // needed and did not find, naming the key — a bare "malformed payload"
        // tells the operator nothing about which undo failed or why.
        let payload: Value = payload
            .as_deref()
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .unwrap_or(Value::Null);

        // Every op in the closed set is written against a task row (the
        // constants above are checked against the real writers, entity included,
        // by the guard in tests/engine.rs), so this resolve cannot be reached
        // with a project or doc id.
        let task = self.task_by_id_on(&tx, &entity_id)?;

        let restored = match op.as_str() {
            "stop" => revert_stop(&tx, &task, &payload, &event_ts)?,
            "done" => revert_done(&tx, &task, &payload, spawn.as_deref())?,
            "cancel" => revert_cancel(&tx, &task, &payload, &event_ts)?,
            "modify" => revert_modify(&tx, &task, &payload)?,
            "tag.add" => revert_tag_add(&tx, &task, &payload)?,
            "tag.remove" => revert_tag_remove(&tx, &task, &payload)?,
            "dependency.remove" => revert_dependency_remove(&tx, &task, &payload)?,
            "annotation.add" => revert_annotation_add(&tx, &task, &payload)?,
            "annotation.update" => revert_annotation_update(&tx, &task, &payload)?,
            "annotation.move" => revert_annotation_move(&tx, &task, &payload)?,
            "adjust_tracked" => revert_adjust_tracked(&tx, &task, &payload)?,
            "accept" => revert_accept(&tx, &task)?,
            // Unreachable while this match covers UNDOABLE_OPS, and an error
            // rather than a fallthrough precisely so that if the two ever drift
            // the store is left alone instead of being told the undo happened.
            other => {
                return Err(ApiError::internal(format!(
                    "`{other}` is listed in UNDOABLE_OPS but has no inverse here — the list and \
                     the match have drifted, and nothing was undone"
                )))
            }
        };
        // D236: a done, cancel or modify to cancelled cleared the task's claim
        // (the close trigger) and recorded it; undoing it puts back a lease
        // that is still live.
        if matches!(op.as_str(), "done" | "cancel" | "modify") {
            restore_claim(&tx, &task.id, &payload)?;
        }

        // Rule 1, in one call: the compensating mutation APPENDS. The original
        // event is untouched, so `tasqx history` reads "the tag came off, then
        // that was undone" — which is what happened — and any consumer that
        // already replicated the original row stays consistent with this one.
        //
        // `rev` moves with it because a client's `expected_rev` has to mean "the
        // task really changed", and this changed it.
        let ts = now();
        tx.execute(
            "UPDATE tasks SET rev=?1, modified=?2 WHERE id=?3",
            params![task.rev + 1, ts, task.id],
        )?;
        insert_event(
            &tx,
            Entity::Task,
            &task.id,
            "undo",
            &json!({
                "reverted": event_id,
                "reverted_op": op,
                "restored": restored,
            }),
        )?;
        tx.commit()?;

        Ok(json!({
            // Named, not "ok": the operator has to be able to see that undo hit
            // the thing they meant. The title is here for the same reason — a
            // short_id alone is not something anyone recognizes at a glance.
            "reverted": { "event": event_id, "op": op, "ts": event_ts },
            "short_id": task.short_id,
            "title": task.title,
            "restored": restored,
            "_rev": task.rev + 1,
        }))
    }
}

/// The refusal for an op outside [`UNDOABLE_OPS`], carrying the op's own reason
/// and the set that IS undoable.
///
/// `conflict` (exit 5) and not `bad_request`: the caller's request was
/// well-formed — `tasqx undo` takes no arguments and there is nothing they could
/// have spelled differently. What refuses it is the state the store happens to
/// be in, which is exactly what exit 5 means here.
fn not_undoable(op: &str, event_ts: &str) -> ApiError {
    let reason = NOT_UNDOABLE
        .iter()
        .find(|(known, _)| *known == op)
        .map(|(_, why)| (*why).to_string())
        // Reachable on a store written by a NEWER tasqx (D12: a newer export
        // must stay readable), which can carry ops this build has never seen.
        // Inventing an inverse for one of those is the corruption this whole
        // closed set exists to prevent, so an unknown op refuses and says so.
        .unwrap_or_else(|| {
            format!(
                "`{op}` is not an operation this build knows how to reverse at all — a store \
                 written by a newer tasqx can carry ops this one has never seen, and guessing an \
                 inverse for one is how an undo corrupts a store."
            )
        });
    ApiError::conflict(format!(
        "the newest thing in this store's log is `{op}` (at {event_ts}), and `undo` will not \
         reverse it. {reason} `undo` reverses exactly these operations and nothing else: {}.",
        UNDOABLE_OPS.join(", ")
    ))
}

/// A typed read of a logged event field. The util layer refuses a wrong-typed
/// value as a `bad_request` about the caller's params; here the value came out
/// of the log, so a malformed one is the same `conflict` an absent one is.
fn event_field<T>(read: Result<T, ApiError>) -> Result<T, ApiError> {
    read.map_err(|e| ApiError::conflict(format!("{} Nothing was changed.", e.message)))
}

/// Reopen the interval a `task.stop` closed: back to `active`, with the seconds
/// that stop folded into `tracked_seconds` taken off again.
///
/// **What this restores exactly, and what it does not.** `tracked_seconds`
/// returns to its pre-stop value to the second — that is the number every report
/// and every `--tracked` metric reads, and it is exact because the payload
/// carries the very figure that was added. The reconstructed `active_since` is
/// derived as *event instant minus tracked*, which can sit up to a second later
/// than the original: `task.stop` computes its elapsed seconds against its own
/// `now()` and `insert_event` takes a second reading for the row's `ts`, and
/// `seconds_between` truncates to whole seconds either way. The log does not
/// record the interval's start, so this is the closest the store can honestly
/// get, and the sub-second drift lands on a field nothing sums.
///
/// Refuses when the task is not `pending`. Nothing can have happened since (this
/// is the newest event), so a task in any other state means the store was
/// changed underneath the log — by an external SQLite writer, a restore, a
/// half-migrated file — and reopening an interval on it would be inventing
/// tracked time on a row this event says nothing about.
fn revert_stop(
    tx: &Transaction,
    task: &Task,
    payload: &Value,
    event_ts: &str,
) -> Result<Value, ApiError> {
    let tracked = event_field(opt_str(payload, "tracked"))?.ok_or_else(|| {
        ApiError::conflict(
            "this `stop` event carries no `tracked` duration, so the log does not say how \
             much time the interval contributed and undo cannot take it back off the total. \
             Nothing was changed; `tasqx start <ref>` opens a fresh interval.",
        )
    })?;
    let elapsed = duration_secs(&tracked).ok_or_else(|| {
        ApiError::conflict(format!(
            "this `stop` event records `tracked` as {tracked:?}, which is not a duration this \
             build can read, so undo cannot say how many seconds to take back. Nothing was \
             changed."
        ))
    })?;

    if task.status != Status::Pending {
        return Err(ApiError::conflict(format!(
            "#{} is {} — `undo` reopens the interval `stop` closed, which is only meaningful on \
             the pending task that stop left behind, and something has changed it since. Nothing \
             was undone.",
            task.short_id,
            task.status.as_str()
        )));
    }
    if task.tracked_seconds < elapsed {
        return Err(ApiError::conflict(format!(
            "#{} has {}s of tracked time but this `stop` contributed {elapsed}s, so taking the \
             interval back would leave a negative total — the row has been edited outside the \
             log. Nothing was undone.",
            task.short_id, task.tracked_seconds
        )));
    }

    let started = parse_ts(event_ts)
        .and_then(|t| Timestamp::from_second(t.as_second() - elapsed).ok())
        .ok_or_else(|| {
            ApiError::internal(format!(
                "cannot rebuild the interval start from event timestamp {event_ts:?} minus \
                 {elapsed}s"
            ))
        })?
        .to_string();

    tx.execute(
        "UPDATE tasks SET status='active', active_since=?1, tracked_seconds=?2 WHERE id=?3",
        params![started, task.tracked_seconds - elapsed, task.id],
    )?;
    Ok(json!({
        "status": "active",
        "tracked": tracked,
        "interval_started": started,
    }))
}

/// Refuse to reopen an interval while another task is running (D6): nothing can
/// have started since, so a running task means the store was changed outside
/// the log.
fn require_no_other_active(tx: &Transaction, task: &Task) -> Result<(), ApiError> {
    // D236 amends D6: single-active is per holder, so only another running
    // clock of the SAME holder stands in the way.
    let owner = crate::engine::task::clock_owner(tx, &task.id)?;
    let mut stmt =
        tx.prepare("SELECT id, short_id FROM tasks WHERE status = 'active' AND id != ?1")?;
    let rows = stmt.query_map(params![task.id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
    })?;
    for row in rows {
        let (id, n) = row?;
        if crate::engine::task::clock_owner(tx, &id)? == owner {
            return Err(ApiError::conflict(format!(
                "#{n} is running on {owner}'s clock, and one holder runs one task at a time \
                 (D6, per holder since D236), so #{} cannot be put back to active. Nothing was \
                 changed; `tasqx stop {n}` first.",
                task.short_id
            )));
        }
    }
    Ok(())
}

/// What a status the log names puts back: the status, and for a running task
/// the reopened interval (`interval_started`, the seconds `elapsed` it had
/// folded into the total). Shared by `done` and `cancel`.
fn put_back_status(
    tx: &Transaction,
    task: &Task,
    from: &str,
    started: Option<&str>,
    elapsed: i64,
) -> Result<Value, ApiError> {
    // D238: a declined or cancelled proposal goes back to triage.
    let from = Status::parse(from).filter(|s| s.is_open()).ok_or_else(|| {
        ApiError::conflict(format!(
            "this event names `{from}` as the status to go back to, which is not an open \
                 one. Nothing was changed."
        ))
    })?;
    if from != Status::Active {
        tx.execute(
            "UPDATE tasks SET status=?1, completed=NULL, delivered_annotation_id=NULL \
             WHERE id=?2",
            params![from.as_str(), task.id],
        )?;
        return Ok(json!({ "status": from.as_str() }));
    }
    let started = started.ok_or_else(|| {
        ApiError::conflict(
            "this event closed a running task but does not say when its interval started, so \
             undo cannot reopen it. Nothing was changed; `tasqx start <ref>` opens a fresh one.",
        )
    })?;
    if task.tracked_seconds < elapsed {
        return Err(ApiError::conflict(format!(
            "#{} has {}s of tracked time but this event folded in {elapsed}s, so taking the \
             interval back would leave a negative total. Nothing was undone.",
            task.short_id, task.tracked_seconds
        )));
    }
    require_no_other_active(tx, task)?;
    tx.execute(
        "UPDATE tasks SET status='active', completed=NULL, delivered_annotation_id=NULL, \
         active_since=?1, tracked_seconds=?2 WHERE id=?3",
        params![started, task.tracked_seconds - elapsed, task.id],
    )?;
    Ok(json!({
        "status": "active",
        "tracked": iso_duration(elapsed),
        "interval_started": started,
    }))
}

/// Reopen what a `task.done` closed (D215): the status it left, the interval it
/// folded in, the criteria it proved, and the next instance it spawned.
///
/// Refuses when the completion recorded a token measurement (evidence of spend
/// undo does not retract, rule 3) or when the spawned instance was touched.
fn revert_done(
    tx: &Transaction,
    task: &Task,
    payload: &Value,
    spawn: Option<&str>,
) -> Result<Value, ApiError> {
    if task.status != Status::Done {
        return Err(ApiError::conflict(format!(
            "#{} is {} — `undo` reopens the task `done` completed, and something has changed it \
             since. Nothing was undone.",
            task.short_id,
            task.status.as_str()
        )));
    }
    if !payload["tokens"].is_null() {
        return Err(ApiError::conflict(format!(
            "this completion of #{} also recorded a token measurement, and undo does not retract \
             one (a measurement is the only record of what a turn cost). Nothing was changed; \
             `tasqx reopen {}` reopens the task and `token.remove` over the API retracts the \
             measurement.",
            task.short_id, task.short_id
        )));
    }
    let started = payload["interval_started"].as_str();
    let from = payload["from"].as_str().unwrap_or(if started.is_some() {
        "active"
    } else {
        "pending"
    });
    let completed = payload["completed"].as_str();
    let elapsed = completed
        .and_then(parse_ts)
        .map_or(0, |c| seconds_between(started, c));

    // The spawned instance goes first so a refusal leaves everything alone.
    let removed = spawn.map(|id| remove_untouched_spawn(tx, id)).transpose()?;
    let mut restored = put_back_status(tx, task, from, started, elapsed)?;

    if let Some(before) = payload["checks_before"].as_array() {
        for c in before {
            tx.execute(
                "UPDATE checks SET state=?1, evidence=?2, modified=?3 WHERE id=?4",
                params![
                    c["state"].as_str(),
                    c["evidence"].as_str(),
                    now(),
                    c["id"].as_str()
                ],
            )?;
        }
        restored["checks"] = json!(before.len());
    }
    if let Some(short) = removed {
        restored["removed_spawn"] = json!(short);
    }
    Ok(restored)
}

/// Delete the next instance a completion spawned, if nothing has touched it:
/// one event (its own `add`), revision 1, no dependency edge either way.
/// Returns its short_id; the counter is never lowered (D4).
fn remove_untouched_spawn(tx: &Transaction, id: &str) -> Result<i64, ApiError> {
    let (short, rev): (i64, i64) = tx.query_row(
        "SELECT short_id, rev FROM tasks WHERE id = ?1",
        params![id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let events: i64 = tx.query_row(
        "SELECT COUNT(*) FROM events WHERE entity_id = ?1 AND op <> 'briefed'",
        params![id],
        |r| r.get(0),
    )?;
    let edges: i64 = tx.query_row(
        "SELECT COUNT(*) FROM dependencies WHERE task_id = ?1 OR depends_on_id = ?1",
        params![id],
        |r| r.get(0),
    )?;
    if rev != 1 || events != 1 || edges != 0 {
        return Err(ApiError::conflict(format!(
            "completing this task spawned #{short}, and #{short} has been touched since, so \
             removing it would lose work. Nothing was changed; `tasqx reopen <ref>` reopens the \
             completed task and leaves #{short} alone."
        )));
    }
    tx.execute("DELETE FROM annotations WHERE task_id = ?1", params![id])?;
    tx.execute("DELETE FROM checks WHERE task_id = ?1", params![id])?;
    tx.execute("DELETE FROM task_tags WHERE task_id = ?1", params![id])?;
    tx.execute("DELETE FROM tasks WHERE id = ?1", params![id])?;
    Ok(short)
}

/// Put an accepted proposal back in triage (D238). Refused once it has been
/// started or closed: those moves are their own events, undone first.
fn revert_accept(tx: &Transaction, task: &Task) -> Result<Value, ApiError> {
    if !matches!(task.status, Status::Backlog | Status::Pending) {
        return Err(ApiError::conflict(format!(
            "#{} is {} — `undo` returns an accepted task to triage, and something has \
             changed it since. Nothing was undone.",
            task.short_id,
            task.status.as_str()
        )));
    }
    tx.execute(
        "UPDATE tasks SET status=?1 WHERE id=?2",
        params![Status::Triage.as_str(), task.id],
    )?;
    Ok(json!({ "status": Status::Triage.as_str() }))
}

/// Put back the status a `task.cancel` left (D215), reopening the interval it
/// folded in when the task was running.
fn revert_cancel(
    tx: &Transaction,
    task: &Task,
    payload: &Value,
    event_ts: &str,
) -> Result<Value, ApiError> {
    if task.status != Status::Cancelled {
        return Err(ApiError::conflict(format!(
            "#{} is {} — `undo` reopens the task `cancel` closed, and something has changed it \
             since. Nothing was undone.",
            task.short_id,
            task.status.as_str()
        )));
    }
    let from = payload["from"].as_str().ok_or_else(|| {
        ApiError::conflict(
            "this `cancel` event does not say which status it left. Nothing was changed; \
             `tasqx reopen <ref>` brings the task back as pending.",
        )
    })?;
    let started = payload["interval_started"].as_str();
    // Events from before `interval` was recorded: the event's own instant, up
    // to a second off (see `revert_stop`).
    let elapsed = payload["interval"]
        .as_str()
        .and_then(duration_secs)
        .unwrap_or_else(|| parse_ts(event_ts).map_or(0, |t| seconds_between(started, t)));
    put_back_status(tx, task, from, started, elapsed)
}

/// The task columns a `modify` event's `before` may name.
const MODIFY_BEFORE_COLUMNS: [&str; 14] = [
    "title",
    "priority",
    "project",
    "due",
    "scheduled",
    "wait",
    "estimate",
    "recurrence",
    "remind",
    "status",
    "budget_tokens",
    "active_since",
    "tracked_seconds",
    "tracked_adjustment_seconds",
];

/// Write back every value a `task.modify` replaced (D215), from the event's
/// `before` object. An event written before that was recorded refuses.
fn revert_modify(tx: &Transaction, task: &Task, payload: &Value) -> Result<Value, ApiError> {
    let before = payload["before"].as_object().ok_or_else(|| {
        ApiError::conflict(format!(
            "this `modify` event was written before tasqx recorded the values it replaced, \
                 so the log has no `before` to restore for #{}. Nothing was changed; \
                 `tasqx show {}` then a second `modify` (with `--expected-rev`) is the way back.",
            task.short_id, task.short_id
        ))
    })?;
    if let Some(bad) = before
        .keys()
        .find(|k| !MODIFY_BEFORE_COLUMNS.contains(&k.as_str()))
    {
        return Err(ApiError::conflict(format!(
            "this `modify` event's `before` names `{bad}`, which undo does not restore. Nothing \
             was changed."
        )));
    }
    if let Some(status) = payload["before"]["status"].as_str() {
        if task.status != Status::Cancelled {
            return Err(ApiError::conflict(format!(
                "#{} is {} — this `modify` cancelled it and something has changed it since. \
                 Nothing was undone.",
                task.short_id,
                task.status.as_str()
            )));
        }
        if status == "active" {
            require_no_other_active(tx, task)?;
        }
    }
    if let Some(name) = payload["before"]["project"].as_str() {
        require_live_project(tx, name)?;
    }
    for (col, v) in before {
        let sql = format!("UPDATE tasks SET {col} = ?1 WHERE id = ?2");
        match v {
            Value::Null => tx.execute(&sql, params![Option::<String>::None, task.id])?,
            Value::String(s) => tx.execute(&sql, params![s, task.id])?,
            Value::Number(n) if n.is_i64() => tx.execute(&sql, params![n.as_i64(), task.id])?,
            other => {
                return Err(ApiError::conflict(format!(
                    "this `modify` event's `before.{col}` is {other}, which is not a value a \
                     column holds. Nothing was changed."
                )))
            }
        };
    }
    // Urgency reads priority, due and the creation instant; recompute it from
    // the restored row rather than trusting the stored figure.
    let (priority, due, created): (Option<String>, Option<String>, String) = tx.query_row(
        "SELECT priority, due, created FROM tasks WHERE id = ?1",
        params![task.id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let urg = urgency::score_at(
        priority.as_deref().and_then(Priority::parse),
        due.as_deref(),
        &created,
        crate::clock::now(),
    );
    tx.execute(
        "UPDATE tasks SET urgency=?1 WHERE id=?2",
        params![urg, task.id],
    )?;
    Ok(json!({ "fields": before }))
}

/// Take off the tags a `tag.add` attached (D215): the payload's `added`, not
/// its `tags` — a tag the task already carried is not this call's to remove.
fn revert_tag_add(tx: &Transaction, task: &Task, payload: &Value) -> Result<Value, ApiError> {
    let added = payload["added"].as_array().ok_or_else(|| {
        ApiError::conflict(format!(
            "this `tag.add` event was written before tasqx recorded which tags it really \
                 attached, so undo cannot tell them from tags #{} already carried. Nothing was \
                 changed; `tasqx untag {} <tag>` removes exactly the one you name.",
            task.short_id, task.short_id
        ))
    })?;
    let tags = normalize_tags(
        added
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
    )?;
    let present = task_tags(tx, &task.id)?;
    if let Some(gone) = tags.iter().find(|t| !present.contains(t)) {
        return Err(ApiError::conflict(format!(
            "#{} no longer carries `{gone}` — the tag this event attached has been removed by \
             something other than the log. Nothing was changed.",
            task.short_id
        )));
    }
    for tag in &tags {
        tx.execute(
            "DELETE FROM task_tags WHERE task_id = ?1 \
             AND tag_id = (SELECT id FROM tags WHERE name = ?2)",
            params![task.id, tag],
        )?;
    }
    Ok(json!({ "removed": tags }))
}

/// Re-attach the tags a `tag.remove` detached.
///
/// Exact because of D52's all-or-nothing pre-check: `tag.remove` verifies every
/// name is attached BEFORE it deletes any of them, so a `tag.remove` event in
/// the log is proof that each tag it lists was on the task and came off. There
/// is no "was it already there?" ambiguity to guess at — the ambiguity that
/// keeps `tag.add` out of the closed set.
///
/// Refuses if any of them is attached again. Nothing can have happened since, so
/// that means an external writer put it back, and re-attaching silently would
/// report a restoration that did not happen.
fn revert_tag_remove(tx: &Transaction, task: &Task, payload: &Value) -> Result<Value, ApiError> {
    let tags = event_field(opt_str_array(payload, "tags"))?;
    // An event written before D172 can name `Perf`; the task now carries `perf`.
    let tags = normalize_tags(tags)?;
    if tags.is_empty() {
        return Err(ApiError::conflict(
            "this `tag.remove` event names no tags, so there is nothing for undo to put back. \
             Nothing was changed; `tasqx tag <ref> <tag>` attaches one by name.",
        ));
    }

    let present = task_tags(tx, &task.id)?;
    let back: Vec<&String> = tags.iter().filter(|t| present.contains(t)).collect();
    if !back.is_empty() {
        return Err(ApiError::conflict(format!(
            "#{} already carries {} — the removal this event records has been put back by \
             something other than the log, so undo would report a restoration that did not \
             happen. Nothing was changed.",
            task.short_id,
            back.iter()
                .map(|t| format!("`{t}`"))
                .collect::<Vec<_>>()
                .join(", ")
        )));
    }

    for tag in &tags {
        ensure_tag_link(tx, &task.id, tag)?;
    }
    Ok(json!({ "tags": tags }))
}

/// Re-insert the dependency edge a `dependency.remove` deleted.
///
/// The payload names the blocker by UUID, which is what makes this replayable at
/// all — a short_id is a display handle an import may re-mint.
///
/// Refuses if the edge is back already, and refuses if putting it back would
/// close a cycle. The second check is `dependency.add`'s own, run again, and it
/// is here for the reason the other three inverses in this file already act on:
/// each of them re-verifies its effect is still undone, because an external
/// SQLite writer, a restore or a half-migrated file may have changed the store
/// since the event was written. This is the only inverse that writes a GRAPH
/// edge, so that same actor can have inserted the reverse edge while this one was
/// gone — and re-inserting without checking mints the mutual cycle
/// `dependency.add` refuses with `conflict`, leaving both tasks `blocked` with no
/// verb that unblocks them. D16 records exactly that corruption shipping once,
/// through `store.import` bypassing this same guard.
fn revert_dependency_remove(
    tx: &Transaction,
    task: &Task,
    payload: &Value,
) -> Result<Value, ApiError> {
    let dep_id = event_field(opt_str(payload, "depends_on"))?.ok_or_else(|| {
        ApiError::conflict(
            "this `dependency.remove` event names no `depends_on`, so the log does not say \
             which edge came off. Nothing was changed; `tasqx dep <ref> <blocker>` adds the \
             edge you name.",
        )
    })?;

    // The FOREIGN KEY would refuse a missing blocker anyway, but as a bare
    // constraint violation naming a column. Reading the row first means the
    // refusal can say which task is gone and what that implies.
    let blocker: Option<i64> = tx
        .query_row(
            "SELECT short_id FROM tasks WHERE id = ?1",
            params![dep_id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(blocker_short) = blocker else {
        return Err(ApiError::not_found(
            format!(
                "the blocker this edge pointed at ({dep_id}) is no longer in this store, so the \
                 dependency cannot be put back. Nothing was changed."
            ),
            Some(json!({ "depends_on": dep_id })),
        ));
    };

    // The same read `dependency.add` makes before the same INSERT, under the
    // same held write lock: the edge task -> blocker closes a cycle exactly when
    // the blocker already reaches the task. Skipping it on the strength of
    // "nothing has happened since" would be trusting a premise the three
    // siblings above each refuse to trust, on the one inverse where being wrong
    // costs a graph no verb can repair.
    if reaches(tx, &dep_id, &task.id)? {
        return Err(ApiError::conflict(format!(
            "putting this edge back would make #{} and #{blocker_short} block each other: \
             #{blocker_short} now depends on #{}, which it cannot have done when the edge came \
             off, so something other than the log has changed the graph. Restoring it would \
             leave both tasks blocked with no verb that unblocks them. Nothing was changed; \
             `tasqx undep {blocker_short} {}` breaks the other side first.",
            task.short_id, task.short_id, task.short_id
        )));
    }

    let inserted = tx.execute(
        "INSERT OR IGNORE INTO dependencies (task_id, depends_on_id) VALUES (?1, ?2)",
        params![task.id, dep_id],
    )?;
    if inserted == 0 {
        return Err(ApiError::conflict(format!(
            "#{} already depends on #{blocker_short} — the edge this event removed is back \
             already, put there by something other than the log. Nothing was changed.",
            task.short_id
        )));
    }
    Ok(json!({ "depends_on": blocker_short }))
}

/// Delete the annotation an `annotation.add` created.
///
/// This is the one inverse that removes user text, and it is still exact: the
/// row it deletes is the whole of what the undone call created, named by the
/// `id` in that call's own event, and the note's body is returned so the answer
/// shows what went. The FTS5 delete trigger keeps `annotations_fts` in step, so
/// `tasqx memory search` cannot go on finding a note that is no longer there.
fn revert_annotation_add(
    tx: &Transaction,
    task: &Task,
    payload: &Value,
) -> Result<Value, ApiError> {
    let id = event_field(opt_str(payload, "id"))?.ok_or_else(|| {
        ApiError::conflict(
            "this `annotation.add` event carries no annotation `id`, so undo cannot tell which \
             note it created. Nothing was changed.",
        )
    })?;

    let body: Option<String> = tx
        .query_row(
            "SELECT body FROM annotations WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(body) = body else {
        return Err(ApiError::conflict(format!(
            "the note #{} recorded under id {id} is already gone, so undo has nothing to remove. \
             Nothing was changed.",
            task.short_id
        )));
    };

    tx.execute("DELETE FROM annotations WHERE id = ?1", params![id])?;
    Ok(json!({ "annotation": body }))
}

/// Put back the body an `annotation.update` replaced (D165).
///
/// Exact for the reason the other inverses are: nothing has happened since, and
/// the payload carries the replaced text as `previous`. Refuses when the note
/// no longer holds the body the edit wrote — removed, or changed outside the
/// log — because writing `previous` over some other text would restore a
/// state this event never saw. The restored object names the note by id and
/// carries no text: an undo event is not redacted by `annotation.remove`, so a
/// body in it would outlive a later scrub (D113).
fn revert_annotation_update(
    tx: &Transaction,
    task: &Task,
    payload: &Value,
) -> Result<Value, ApiError> {
    let field = |key: &str| payload.get(key).and_then(Value::as_str);
    let (Some(id), Some(body), Some(previous)) = (field("id"), field("body"), field("previous"))
    else {
        return Err(ApiError::conflict(
            "this `annotation.update` event does not carry the note's `id`, its new `body` and \
             the `previous` one — the note was removed since and its text redacted, or the \
             event is malformed. Nothing was changed.",
        ));
    };
    let changed = tx.execute(
        "UPDATE annotations SET body = ?1 WHERE id = ?2 AND task_id = ?3 \
         AND removed IS NULL AND body = ?4",
        params![previous, id, task.id, body],
    )?;
    if changed == 0 {
        return Err(ApiError::conflict(format!(
            "the note on #{} recorded under id {id} no longer holds the text this edit wrote, \
             so putting the previous text back would overwrite something the log does not \
             account for. Nothing was changed.",
            task.short_id
        )));
    }
    Ok(json!({ "annotation_id": id }))
}

/// Put a moved note back on the task it left (D211).
///
/// Refuses when the note is no longer on the task the move sent it to —
/// removed, or moved again outside the log — because moving whatever is there
/// would act on a state this event never saw. The source task's `rev` moves
/// with it, as the destination's does in the caller.
fn revert_annotation_move(
    tx: &Transaction,
    task: &Task,
    payload: &Value,
) -> Result<Value, ApiError> {
    let field = |key: &str| payload.get(key).and_then(Value::as_str);
    let (Some(id), Some(from)) = (field("id"), field("from")) else {
        return Err(ApiError::conflict(
            "this `annotation.move` event does not carry the note's `id` and the task it left. \
             Nothing was changed.",
        ));
    };
    let changed = tx.execute(
        "UPDATE annotations SET task_id = ?1 WHERE id = ?2 AND task_id = ?3 AND removed IS NULL",
        params![from, id, task.id],
    )?;
    if changed == 0 {
        return Err(ApiError::conflict(format!(
            "the note recorded under id {id} is no longer on #{}, so moving it back would act \
             on something the log does not account for. Nothing was changed.",
            task.short_id
        )));
    }
    let origin: i64 = tx.query_row(
        "UPDATE tasks SET rev = rev + 1, modified = ?2 WHERE id = ?1 RETURNING short_id",
        params![from, now()],
        |r| r.get(0),
    )?;
    Ok(json!({ "annotation_id": id, "task": origin }))
}

/// Take back a `task.adjust_tracked`: subtract the payload's `delta_seconds`
/// from both the total and the net adjustment it was added to (D166).
///
/// Any status, as the adjustment itself allows. Refuses when the subtraction
/// would leave a negative total — nothing can have happened since, so that
/// means the row was edited outside the log.
fn revert_adjust_tracked(
    tx: &Transaction,
    task: &Task,
    payload: &Value,
) -> Result<Value, ApiError> {
    let delta = event_field(opt_i64(payload, "delta_seconds"))?.ok_or_else(|| {
        ApiError::conflict(
            "this `adjust_tracked` event carries no `delta_seconds`, so the log does not say \
             how much the correction moved the total. Nothing was changed; `tasqx adjust` \
             corrects it again.",
        )
    })?;
    let total = task.tracked_seconds.saturating_sub(delta);
    if total < 0 {
        return Err(ApiError::conflict(format!(
            "#{} has {}s of tracked time, and taking back this {delta}s adjustment would leave \
             a negative total — the row has been edited outside the log. Nothing was undone.",
            task.short_id, task.tracked_seconds
        )));
    }
    tx.execute(
        "UPDATE tasks SET tracked_seconds=?1, tracked_adjustment_seconds=?2 WHERE id=?3",
        params![
            total,
            task.tracked_adjustment_seconds.saturating_sub(delta),
            task.id
        ],
    )?;
    Ok(json!({
        "delta": signed_iso_duration(delta),
        "tracked": iso_duration(total),
    }))
}

/// D236: put back the claim a `done`/`cancel` recorded, when its lease is
/// still live at the undo; an expired one stays gone.
fn restore_claim(tx: &Transaction, task_id: &str, payload: &Value) -> Result<(), ApiError> {
    let (Some(by), Some(until)) = (
        payload["claim"]["holder"].as_str(),
        payload["claim"]["expires"].as_str(),
    ) else {
        return Ok(());
    };
    if crate::engine::task::lease_is_live(until, crate::clock::now()) {
        tx.execute(
            "UPDATE tasks SET claimed_by = ?1, claim_expires = ?2 WHERE id = ?3",
            params![by, until, task_id],
        )?;
        // An event that writes the claim group, so a merge (D189) sees the
        // restore as the claim's latest word rather than the close before it.
        // Attributed to whoever undid it; the claim's own holder is in the
        // payload.
        insert_event(
            tx,
            Entity::Task,
            task_id,
            "renew",
            &json!({ "holder": by, "expires": until, "restored": true }),
        )?;
    }
    Ok(())
}
