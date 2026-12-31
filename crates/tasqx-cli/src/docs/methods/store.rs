//! Reports, the store as a whole, events and the server itself.

use super::Row;

pub(super) const STORE: &[Row] = &[
    (
        "tokens.recompute",
        &[],
        "<code>{dry_run, tasks, totals}</code>. Re-runs log-parse attribution over stored \
         windows under the refusal rule (D50). <code>dry_run</code> defaults to \
         <em>true</em> — report the per-task delta, write nothing; send \
         <code>false</code> to apply. In-process only: a daemon refuses this \
         method over the socket, so stop any daemon on the store first.",
    ),
    (
        "report.summary",
        &[],
        "<code>{groups, generated, filter, all, since, until}</code>. <code>group_by</code> \
         defaults to <code>project</code>; the result echoes the scope it applied, so a total \
         cannot be read against the wrong period. <code>since</code>/<code>until</code> \
         (D97) window <code>tracked_total</code> and the token buckets by WHEN the time or \
         spend happened — a different axis from <code>filter</code>'s \
         <code>completed.after:</code>/<code>completed.before:</code>, which selects tasks by \
         completion date; both are <code>null</code> unless the caller sets them.",
    ),
    (
        "task.brief",
        &["ref"],
        "<code>{task, neighbourhood, memory}</code>. Everything needed before starting one task \
         (D136): <code>task</code> is <code>task.get</code>'s own result verbatim; \
         <code>neighbourhood.depends_on</code> names each prerequisite with its NEWEST \
         annotation — what that task concluded — and <code>neighbourhood.blocks</code> names \
         what this one releases, title and status only; on a recurrence spawn, \
         <code>last_time</code> names the previous occurrence and the first paragraph of its \
         newest note (D170); <code>memory</code> is a \
         <code>memory.search</code> result under an expression tasqx DERIVES from the task's \
         title, tags and project, echoed in <code>matched</code>, scoped to that project PLUS \
         unscoped docs (the same <code>include_unscoped</code> shape <code>memory.search</code> \
         has) or, for a task with no project, store-wide — reported either way in \
         <code>project</code> — and excluding the task's OWN annotations, which the \
         <code>task</code> half already carries in full (#657, D168). The derived expression is \
         a disjunction: a caller's \
         query states what they want and is ANDed, a derived one is a bag of the task's own \
         words and would answer nothing if it were. Half the page (rounded up) is reserved for \
         knowledge docs and annotations fill the rest, either kind taking the other's unused \
         slots, docs listed first (D147); <code>reserved_docs</code>, <code>docs_total</code> \
         and <code>annotations_total</code> say what was done. <code>memory_limit</code> \
         defaults to 5 (D154). <code>annotations_limit</code>, \
         <code>annotations_offset</code> and <code>max_body_bytes</code> page and cap the \
         TASK half exactly as on <code>task.get</code> (D148, D220): absent, it carries the \
         whole history with every body whole, and <code>annotations_total</code> and \
         <code>annotations_next_offset</code> say what a page left out. \
         <code>rulings: true</code> adds <code>rulings_section</code>: the standing rulings \
         for the project of <code>workdir</code> (the caller's directory), ranked for this \
         task with the docs it pins first, as the MCP handshake words them, or \
         <code>null</code> when there are none (D246, D248).",
    ),
    (
        "report.outcomes",
        &[],
        "<code>{groups, group_by, metrics, generated, filter, since, until, store_empty}</code>. \
         What the work DID, as against what it cost (D137): <code>rework</code> (completions that \
         were reopened), <code>calibration</code> (median tracked-over-estimate), \
         <code>cost</code> (the four token buckets, never blended), <code>silent</code> \
         (completions carrying no annotation), <code>abandonment</code> (started, then \
         cancelled) <code>forced</code> (completions that overrode open blockers, D150) and \
         <code>unbriefed</code> (completions of a task that no <code>task.brief</code> or \
         memory-carrying <code>task.start</code> was ever read for, D227). \
         Every rate comes back beside the <code>n</code> it was computed over. \
         Scope is tasks that CLOSED, by the instant they closed — so a completion that was \
         reopened still counts, which is the whole point. Omitting <code>metrics</code> emits \
         all of them; there is no <code>all</code>, because here a cancellation is a measured \
         outcome rather than noise D24 excludes.",
    ),
    (
        "store.export",
        &[],
        "<code>{tasks, projects, dropped_projects, docs, dropped_docs, notes, dropped_notes, \
         links, dropped_links, events, dropped_events, default_project, \
         dropped_dependencies}</code>. Notes are scoped like docs (D241). \
         <code>events</code> is the whole audit log except the bookkeeping rows a <code>store.import</code> \
         itself writes. An unfiltered export carries \
         every project/doc/link/event (D12) but a removed doc's history before its removal \
         (D197), counted in <code>dropped_events</code>; any \
         other filter scopes those four to what the exported tasks need and reports what it \
         dropped (D171, D181) — <code>include_unscoped</code> widens that scope back to docs \
         with no project. A link travels only when BOTH its ends are nodes the document \
         carries. <code>out_path</code> (absolute, never an existing file) writes the \
         document there instead and answers <code>{out_path, bytes, tasks}</code> with the \
         <code>dropped_*</code> counts, so a store past a daemon's 1 MiB frame can leave it \
         (D201), plus what the document leaves out that would change it if counted inside: \
         <code>skipped_events</code> (that bookkeeping) and <code>removed_annotations</code> \
         (removed notes' tombstones) (D207).",
    ),
    (
        "store.import",
        &["tasks"],
        "<code>{imported, projects_imported, projects_created, docs_imported, docs_declared, \
         events_imported, events_logged, log_before, log_after, links_imported, default_project, renumbered, \
         docs_merged, notes_imported, notes_renumbered, dry_run, merged, project_description_conflicts, \
         deduplicated}</code>. \
         A task already in \
         the store at a higher <code>_rev</code> than the payload's refuses the whole import \
         (conflict) rather than silently discarding the annotations, tags and edges added since. \
         A task whose <code>short_id</code> a DIFFERENT task here already holds keeps its id and \
         takes the next free number, listed in <code>renumbered</code> as \
         <code>{id, from, to}</code> (D177), and a note likewise in \
         <code>notes_renumbered</code>, with its first words as <code>text</code> (D355). A memory doc whose <code>source</code> a DIFFERENT \
         doc here already holds merges onto that doc — the later <code>modified</code> wins the \
         text — listed in <code>docs_merged</code> as \
         <code>{source, kept_id, dropped_id, took}</code> (D183). Links are restored last, both \
         ends resolved against what this store now holds; an end it does not have refuses the \
         import by name (D181). <code>dry_run</code> (default false) runs the entire import — \
         every renumbering, merge and refusal — and rolls it back instead of committing, so the \
         same answer previews what a real import would do (D184). <code>merge</code> (default \
         false) unions a KNOWN task's annotations, checks, tags and dependency edges with what \
         this store already holds instead of replacing them, skips its <code>_rev</code> guard \
         (D185), takes each field from the side whose event last wrote it and counts tracked \
         time from the union of both event logs — listed in <code>merged</code> as \
         <code>{id, took, from_payload, from_store, tracked_delta_seconds}</code> (D189). \
         A merge also applies every removal either event log holds — of a tag, check, \
         annotation, dependency edge, link or memory doc — that is later than the row's last \
         write, so a row removed on one machine stays removed on both; a removed annotation \
         takes D113's scrub (D197). \
         A project this store already knows keeps its own non-empty description over the \
         payload's — a project carries no <code>modified</code> stamp, so there is no \
         later-wins call to make — listed in <code>project_description_conflicts</code> as \
         <code>{name, dropped}</code> (D190); <code>archived</code> is still taken from the \
         payload unconditionally. \
         Two copies of one recurrence \
         occurrence (same <code>spawned_from</code>, <code>due</code> and <code>scheduled</code>, \
         anywhere in the store) fold into the lowest id, listed in \
         <code>deduplicated</code> (D191). <code>path</code> (absolute) reads the document \
         from a file instead of <code>tasks</code> and the rest, for one past a daemon's \
         1 MiB frame; <code>merge</code> and <code>dry_run</code> still come from the params \
         (D201).",
    ),
    (
        "event.list",
        &[],
        "<code>{count, events}</code> — the append-only log, newest first. <code>from</code> takes \
         the usual date grammar and is a lower bound, not an exact filter: it \
         promises no events older than roughly that instant. <code>order: \"append\"</code> \
         lists by the order the store appended the events instead of by their time-ordered id, \
         which an imported or synced event can break; it cannot be combined with \
         <code>from</code> (D256). <code>step</code> is the step an event is part of (D396). With <code>statuses: true</code> each event also says what \
         status it found its task in and left it in (D369).",
    ),
    (
        "event.revert",
        &[],
        "<code>{step, changes, passed_over, reverted, short_id, title, restored}</code> — \
         <code>changes</code> has each change of the step, and <code>reverted</code> the event id, \
         the op and the timestamp of the one written last. Undoes one step as a whole: what one \
         call wrote (D390, D391). Without <code>step</code> that is your newest one that is not \
         undone, so a second call goes one step further. It APPENDS compensating events, so the \
         reversed ones stay in the log. Fifteen ops \
         are undoable (<code>add</code>, which cancels the task and deletes nothing, \
         <code>start</code>, <code>stop</code>, <code>done</code>, <code>cancel</code>, \
         <code>modify</code>, <code>tag.add</code>, <code>tag.remove</code>, \
         <code>dependency.remove</code>, <code>annotation.add</code>, \
         <code>annotation.update</code>, <code>annotation.move</code>, \
         <code>adjust_tracked</code>, <code>accept</code>, <code>token.correct</code>); every other one is <code>conflict</code> naming itself \
         and what does take it back. So is a step of which a later one changed the same field; the \
         refusal names that step. A \
         call that changed nothing writes no event, so undo reaches past it — which is why the \
         answer names what it undid instead of saying ok. With <code>ref</code> the step \
         must be on that task, and with <code>expected_rev</code> the task must still \
         be at that rev; otherwise it is <code>conflict</code> and nothing is undone, so a \
         client undoing its own last write cannot take back a later one. Neither goes with a named \
         <code>step</code> (<code>bad_request</code>). A \
         <code>token.correct</code> does not move the rev, so with <code>expected_rev</code> \
         it is always refused.",
    ),
    (
        "event.redo",
        &[],
        "<code>{step, redone, undo, op, tasks, events}</code> — does again what your newest undo \
         took back (D394). It runs the operation now, with the values it had, so it is a new \
         <code>step</code> that <code>event.revert</code> takes back; <code>redone</code> is the step \
         it did again. The next call brings back the undo before that one. A step of your own that \
         is no undo and no redo ends it (<code>not_found</code>). It repeats the step exactly or \
         answers <code>conflict</code> and writes nothing: for instance when somebody else changed \
         the same field since, when it would end a claim or stop another timer, or when the step \
         passed checks, whose evidence the log does not keep.",
    ),
    (
        "event.steps",
        &[],
        "<code>{count, next, redo, steps}</code> — the newest steps, each with its events and \
         with what <code>event.revert</code> would do with it now. <code>next</code> is the step it starts at when you name none, and <code>redo</code> the one that <code>event.redo</code> brings back. A step is one call that wrote \
         something, and its number counts up in this store only (D390). What a sync, an import or \
         an older tasqx wrote has no step.",
    ),
    (
        "git.event",
        &["event", "branch"],
        "<code>{changed, event, short_id, title, status, transition, note, reason}</code>. Records the \
         branch, PR and merge commit on the task the branch <code>task/&lt;id&gt;-&lt;slug&gt;</code> \
         (or <code>task</code>) names, and moves it: <code>opened</code> starts a pending task, \
         <code>merged</code> completes it only when every check passed and nothing blocks it, \
         <code>closed</code> adds a note. Every event re-evaluates the outcome, so a repeated \
         <code>merged</code> completes a task whose checks were fixed since; one whose outcome \
         already holds, or that a recorded merge already settled, answers \
         <code>changed: false</code> with a <code>reason</code>. tasqx never calls GitHub (D239).",
    ),
    (
        "reminder.fire",
        &["ref", "at"],
        "<code>{fired, short_id, at}</code>. Idempotent.",
    ),
    (
        "core.capabilities",
        &[],
        "<code>{api, methods, params, features, urgency_full, default_project, store, store_id}</code>. \
         <code>urgency_full</code> is the urgency at which a gauge is full (D369).",
    ),
    (
        "otlp.status",
        &[],
        "<code>{received, attributed, orphaned, last_seen}</code>. Read-only visibility into the \
         opt-in local OTLP receiver's buffer (#18): <code>received</code> is every sample still \
         inside the 30-day retention window, <code>attributed</code> how many turned into a \
         <code>source=otel</code> measurement, <code>orphaned</code> the rest, and \
         <code>last_seen</code> the newest sample's timestamp (<code>null</code> on an empty \
         buffer) — the only way to tell a misconfigured exporter from a healthy, quiet one.",
    ),
    (
        "sync.status",
        &[],
        "<code>{set_up, encrypted, connector, place, version, synced_at, problem, automatic, \
         running, last}</code>. How the sync of this store stands (D379): what <code>tasqx sync \
         --status --json</code> answers, with <code>running</code>, the sync that runs now, and \
         <code>last</code>, how the last one of this daemon ended. It reads the files beside the \
         store, so it never asks the network and never waits for a sync. Only a running \
         <code>tasqx daemon</code> answers it. To be told of each change, send \
         <code>subscribe</code> with <code>{\"sync\": true}</code>: when a sync of the daemon \
         begins and when it ends, the connection gets an event <code>sync.changed</code> whose \
         <code>data</code> has <code>running</code> and <code>last</code> as they are here.",
    ),
    (
        "sync.start",
        &[],
        "<code>{started, running}</code>. Starts <code>tasqx sync</code> for the store of the \
         daemon and answers at once (D379). How it ended comes as the event \
         <code>sync.changed</code> and stays in <code>last</code> of <code>sync.status</code>. \
         While one that a client asked for runs, it starts nothing and answers \
         <code>started: false</code>. A sync in a terminal or an automatic one is waited for, as \
         <code>tasqx sync</code> does. Refused with <code>bad_request</code> when sync is not \
         set up. Only a running <code>tasqx daemon</code> answers it.",
    ),
    (
        "sync.automatic",
        &["on"],
        "<code>{on, daemon, last, failed}</code>, as <code>automatic</code> of \
         <code>sync.status</code>. Turns automatic sync on or off (D380): <code>on</code> takes \
         <code>true</code> or <code>false</code>, and the answer says what holds now. It writes \
         <code>sync.automatic</code> as <code>tasqx config set</code> does, in the config folder \
         of the daemon that answers. So it holds for every task file that uses that folder, and \
         no other setting changes. The daemon follows it without a restart. Only a running \
         <code>tasqx daemon</code> answers it.",
    ),
];
