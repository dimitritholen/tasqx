//! Which operations undo reverses, and what takes back each one it does not.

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
///    row it names is the whole of what the call created (D389).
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
///  * **`token.correct`** (D375) — the payload carries the old and new counts, whole.
///
/// A sixth entry needs the same proof, in writing, before it joins them: the
/// guard `every_event_op_the_engine_writes_is_either_undoable_or_refused_by_name`
/// (tests/engine/source_scans.rs) forces every op the engine can write into this
/// list or into [`NOT_UNDOABLE`], so the choice is always made deliberately — but it cannot
/// check that a listed inverse is *correct*.
pub const UNDOABLE_OPS: [&str; 13] = [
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
    "token.correct",
];

/// Every other op the engine writes, paired with the reason `undo` refuses it
/// and — the half that makes a refusal useful — what does take it back.
///
/// A command in backticks runs as it stands: a verb, or for what has none the
/// envelope for `tasqx api` on stdin, quoted so that a POSIX shell and
/// PowerShell read it alike. `way_back.rs` fills in the names the event holds,
/// such as `<ref>` and `<id>`, and only what the reader has to choose, such as
/// `<text>`, is left between angle brackets.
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
/// history and in the header of `undo.rs` for the shared shapes (payload
/// records the new value, not the old one; an id-only event with nothing else
/// to invent from; idempotent writes the log cannot tell apart).
pub const NOT_UNDOABLE: &[(&str, &str)] = &[
    (
        "duplicate",
        "Marking a duplicate cancelled the proposal, moved its notes and its dependents to the \
         original and linked the two in one step. `tasqx reopen <ref>` brings its status \
         back to triage, but the notes, the dependents and the `duplicates` link stay on the \
         original: `tasqx annotate <original> --move <note> --to <ref>` moves a note back, \
         `tasqx undep <dependent> <original>` and `tasqx dep <dependent> <ref>` re-point a \
         dependent, and `echo '{\"tasqx\":\"1\",\"method\":\"link.remove\",\"params\":\
         {\"id\":\"<link>\"}}' | tasqx api` drops the link.",
    ),
    (
        "add",
        "A task cannot be un-created without stranding its number, which is never \
         given out again; `tasqx cancel <ref>` retires it instead.",
    ),
    (
        "start",
        "Starting auto-stops whatever else was running as its own trailing events; \
         `tasqx stop <ref>` closes the interval you just opened.",
    ),
    (
        "claim",
        "A claim is a lease another agent may already have read and stepped around; \
         `tasqx release <ref> --holder <holder>` gives it up.",
    ),
    (
        "renew",
        "A renewal records the new expiry, not the one it replaced; `tasqx release \
         <ref> --holder <holder>` gives the claim up, or `tasqx claim <ref> --holder <holder> \
         --lease <duration>` sets another length.",
    ),
    (
        "release",
        "The lease may already have been taken by somebody else since; `tasqx claim \
         <ref> --holder <holder>` takes it again if it is still free.",
    ),
    (
        "takeover",
        "The previous holder's lease had expired and is not put back; `tasqx release \
         <ref> --holder <holder>` gives the claim up.",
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
         held; `tasqx check add <ref> <criterion>` writes the criterion again, at the end.",
    ),
    (
        "tag.normalize",
        "The migration folding a legacy tag into its normalized form may have merged two \
         tags irreversibly; `tasqx tag <ref> <tag>` and `tasqx untag <ref> <tag>` set the tags to \
         whatever they should be.",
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
         be recomputed; `tasqx tokens add <ref> --total <count> --correct` replaces your own, or \
         `echo '{\"tasqx\":\"1\",\"method\":\"token.remove\",\"params\":\
         {\"measurement_id\":\"<id>\"}}' | tasqx api` retracts one written in error.",
    ),
    (
        "token.remove",
        "Deleting a measurement is itself the correction; reinserting it would mint a \
         new id and stamp, not restore the one that left; `tasqx --json history <ref>` still \
         shows the counts it held, and `tasqx tokens add <ref> --total <count>` records one \
         again.",
    ),
    (
        "tokens.attributed",
        "Same as `token.add`: a measurement is evidence of spend, not an edit to undo; \
         `tasqx tokens recompute` is the sanctioned way to redo attribution over stored \
         windows.",
    ),
    (
        "git.ref",
        "A `git.ref` event is bookkeeping of what a PR event reported, and undo steps over it to \
         the change before; the transition it caused (`start`, `done`, a note) is its own \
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
        "Putting the old default project back is itself a `use`, which is refused \
         when that project has been archived since; `tasqx use <previous>` makes \
         that project the default again.",
    ),
    (
        "archive",
        "Putting a project back is `project.unarchive`, and the archive may also have cleared \
         the store's default project, which the log does not restore; `tasqx unarchive <name>` \
         brings the project back, `tasqx use <name>` then makes it the default again.",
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
        "The doc a `memory.import`/`refresh` replaced is already gone by the time this \
         event is written; `tasqx memory rm <id>` removes the doc you name.",
    ),
    (
        "memory.remove",
        "The event records the doc's id, source and project, not its title or text; \
         `tasqx memory add <title> <body>` files it again, or `tasqx memory import <file>` \
         restores it from its file.",
    ),
    (
        "memory.update",
        "The event records the doc's NEW fields, never what they replaced; `tasqx memory \
         update <id> --body <text>` with the old text is the way back.",
    ),
    (
        "note.add",
        "A note is not a task and undo walks the task log; `tasqx note <id> rm` \
         deletes it.",
    ),
    (
        "note.update",
        "The event records the note's NEW project, status and rev, never the body it \
         replaced; `tasqx note <id> edit <text>` puts an old text back, and \
         `tasqx note <id> archive` or `tasqx note <id> unarchive` an old status.",
    ),
    (
        "note.remove",
        "The event records the note's id and project, not its text, so there is nothing to \
         put back; `tasqx note <text>` files it again.",
    ),
    (
        "note.promote",
        "Promotion is final: it wrote a task or a memory doc and archived the note as \
         its record. If it is unwanted, `tasqx cancel <task>` drops the task or \
         `tasqx memory rm <doc>` the doc, and `tasqx note <text>` captures the idea again.",
    ),
    (
        "undo",
        "There is no redo: reversing an undo would only toggle the same change back and forth \
         forever; change it again with the verb that changes it.",
    ),
    (
        "link.add",
        "An `add` is idempotent, so the event cannot tell an edge this call created from \
         one already there; `echo '{\"tasqx\":\"1\",\
         \"method\":\"link.remove\",\"params\":{\"id\":\"<id>\"}}' | tasqx api` deletes the edge.",
    ),
    (
        "link.remove",
        "The row is gone and the event carries the link's id, ends and relation, not its \
         metadata or when it was made; `echo '{\"tasqx\":\"1\",\"method\":\"link.add\",\
         \"params\":{\"from\":\"<from>\",\"to\":\"<to>\",\"relation\":\"<relation>\"}}' | tasqx api` \
         writes the edge again.",
    ),
    (
        "annotation.remove",
        "The body is overwritten in the same statement that records the removal, so \
         nothing is left in the row to restore; `tasqx annotate <ref> <text>` writes a fresh \
         note.",
    ),
];
