//! Projects and the life of a task.

use super::Row;

pub(super) const TASKS: &[Row] = &[
    (
        "project.create",
        &["name"],
        "The project, plus <code>default</code> (did it claim the default?) and \
         <code>current_default</code>.",
    ),
    (
        "project.list",
        &[],
        "<code>{projects}</code>; each row carries <code>default</code>.",
    ),
    (
        "project.use",
        &["name"],
        "<code>{name, default, previous}</code>. Sets the default project.",
    ),
    (
        "project.archive",
        &["name"],
        "The archived project, plus <code>default_cleared</code>.",
    ),
    (
        "project.unarchive",
        &["name"],
        "<code>{name, archived, open_tasks}</code>. Puts an archived project back into rotation.",
    ),
    (
        "task.add",
        &["title"],
        "The new task, incl. the <code>project</code> it landed in (the default, if none given). \
         <code>checks</code> (strings) and <code>depends_on</code> (refs) are created in the same \
         transaction as the task (D213): an unknown prerequisite or a blank check refuses the \
         whole add and nothing is created, and the answer then carries <code>checks</code> \
         (with the ids <code>check.set</code> takes), <code>depends_on</code> and \
         <code>blocked</code>. \
         <code>budget_tokens</code> (D139) is a size gauge over FRESH tokens — input, output and \
         cache creation, never cache reads — which stops nothing and is read back as \
         <code>fresh_tokens</code> and <code>over</code> on <code>task.get</code>. The title \
         is stored verbatim: a title carrying the CLI's inline sugar (<code>+tag</code>, \
         <code>due:</code>, <code>!prio</code>…) adds a <code>warnings</code> entry naming it. \
         <code>status: \"triage\"</code> files a proposal outside <code>@working</code> until \
         <code>task.triage</code> accepts it; <code>discovered_from</code> links the task it was \
         found on with <code>derived_from</code> (D238).",
    ),
    (
        "task.next",
        &[],
        "<code>{task, summary, store_empty, total}</code> (D213). <code>task</code> is the row \
         <code>tasqx next</code> picks — <code>@working</code>, your scope ANDed on, highest \
         urgency first — or null; <code>summary</code> is the first paragraph of its oldest \
         annotation. With <code>resume: true</code> the answer also carries \
         <code>active</code> (each active task in scope and the actor holding its clock, D140) \
         and <code>recent</code> (the five open tasks annotated most recently, each with the \
         first 200 characters of its newest note and when it was written). A task under \
         another holder's live claim is skipped; <code>actor</code> names whose claims are \
         yours, <code>user</code> when omitted (D236). When active tasks in scope are without \
         progress, <code>stalled</code> has their <code>total</code> and names the first \
         three, the caller's own first (<code>own</code>), each with <code>stalled_since</code> \
         and who else claimed it or started its clock (D359).",
    ),
    (
        "task.list",
        &[],
        "<code>{count, total, next_offset, tasks}</code>. An omitted <code>filter</code> matches \
         everything; <code>count</code> is how many rows came back and <code>total</code> how many \
         matched, so a windowed list is never mistaken for a complete one. \
         <code>next_offset</code> is null once nothing is left. An omitted <code>limit</code> \
         defaults to 100; a named <code>limit</code> is clamped to 10,000. \
         <code>fields</code> may include <code>depends_on</code>, which no other projection emits. \
         With an <code>actor</code> AND <code>@working</code> in the filter the list \
         chooses for that caller and leaves out tasks under another holder's live claim; \
         any other list is a view. Rows carry <code>claimed_by</code> and \
         <code>claim_expires</code> (D236).",
    ),
    (
        "task.get",
        &["ref"],
        "Full detail incl. annotations, deps, <code>blocked</code>. A limit takes the newest \
         annotations; <code>annotations_total</code> and <code>annotations_next_offset</code> \
         say what was left out. <code>max_body_bytes</code> caps each annotation body IN THE \
         RESPONSE (D148): a longer one is cut on a character boundary and the row gains \
         <code>body_bytes</code> (its real size) and <code>body_truncated</code>, so a single \
         enormous note cannot blow a caller's payload limit; omit it and every body comes back \
         whole, which is what the CLI and <code>tasqx api</code> do. \
         <code>annotations_removed</code> lists the tombstones <code>annotation.remove</code> \
         left — <code>{id, removed}</code> per scrubbed note, never its text — while \
         <code>annotations</code> and <code>annotations_total</code> keep excluding them. \
         <code>explain: true</code> adds <code>urgency_breakdown</code> \
         (<code>priority</code>, <code>due_proximity</code>, <code>age</code>, <code>total</code>) \
         — the terms <code>urgency</code> sums (D1); the plumbing <code>tasqx why --json</code> \
         uses (#150).",
    ),
    (
        "task.start",
        &["ref"],
        "The task, timer running. Correlation params land in the start event. \
         <code>auto_stopped</code> lists whichever other task D6's single-active \
         rule just stopped to make room for this one — empty unless <code>keep</code> \
         was omitted and something else was running. <code>actor</code> (D140) says who \
         is asking for the clock: a start against a timer a DIFFERENT actor holds is \
         refused <code>conflict</code> rather than silently stopping it, since that would \
         leave the other party's work untracked. Absent on both sides — a shell — keeps \
         D6's behaviour exactly; the MCP server fills it in with its own connection id.",
    ),
    (
        "task.claim",
        &["ref"],
        "<code>{short_id, title, op, claimed_by, claim_expires, _rev}</code> (D236). \
         <code>op</code> is <code>claim</code>, <code>renew</code> or <code>takeover</code>. \
         Another holder's live lease is a <code>conflict</code> naming the holder and the expiry.",
    ),
    (
        "task.release",
        &["ref"],
        "<code>{short_id, title, released_by, forced, _rev}</code> (D236). Only the holder \
         releases, unless <code>force_claim</code> takes a claim another holder left behind.",
    ),
    (
        "task.stop",
        &["ref"],
        "<code>{status, interval, tracked}</code>. <code>interval</code> is the duration just \
         closed; <code>tracked</code> is the running total, the same word <code>task.get</code> \
         uses for it.",
    ),
    (
        "task.adjust_tracked",
        &["ref", "delta", "reason"],
        "<code>{short_id, title, delta, tracked, tracked_adjustment, _rev}</code>. A signed \
         correction (<code>-2h25m</code>, <code>+30m</code>) to tracked time, in any status; \
         a total below zero or an empty reason is <code>bad_request</code>. Recorded as its \
         own event, which <code>event.revert</code> takes back (D166).",
    ),
    (
        "task.done",
        &["ref"],
        "The task; plus the spawned next instance if recurring. Correlation params \
         land in the done event, and so do <code>tool</code> and <code>model</code> on \
         their own (D65) — a caller that cannot count its tokens still records who did \
         the work. Any present token count additionally records a self-report \
         measurement — <code>total_tokens</code> alone is one unsplit count, never beside \
         the four (D167) — the primary channel: only the caller knows which task a \
         turn's spend served, and the log-parse fallback refuses samples claimed \
         by more than one task's window. A task with open blockers is refused \
         <code>conflict</code> naming them; <code>force: true</code> completes it \
         anyway, and the response then carries <code>forced: true</code> and \
         <code>blocked_by</code> (D150).",
    ),
    (
        "task.modify",
        &["ref", "set"],
        "<code>{short_id, _rev, set}</code>; <code>set</code> echoes the RESOLVED value \
         actually stored for each field this call named (e.g. <code>due:\"friday\"</code> \
         comes back as its ISO instant). <code>null</code> in the request's own \
         <code>set</code> clears a field. <code>set.move_due</code> (<code>1w</code>, \
         <code>-2d</code>, <code>1mo</code>, <code>1y</code>) moves the due date from where it \
         is; the answer has the new <code>due</code>. A stale <code>expected_rev</code> is a \
         <code>conflict</code> carrying the current rev; a <code>set.title</code> adds \
         <code>previous_title</code>, the title it replaced, and one carrying \
         inline sugar adds <code>warnings</code>, as on <code>task.add</code>.",
    ),
    (
        "task.cancel",
        &["ref"],
        "<code>{short_id, status}</code>. Like <code>task.start</code>, <code>stop</code>, \
         <code>done</code> and <code>reopen</code>, it takes <code>task.modify</code>'s \
         <code>expected_rev</code>: a stale one is a <code>conflict</code> carrying the \
         current rev, and nothing is written.",
    ),
    (
        "task.reopen",
        &["ref"],
        "<code>{short_id, status, blocked}</code>. <code>blocked</code> names the open dependents \
         this reopen put back — the mirror of <code>unblocked</code> on <code>task.done</code>.",
    ),
    (
        "task.triage",
        &["ref", "action"],
        "<code>{short_id, title, action, status, _rev, unblocked}</code> (D238). Settles a \
         task in triage: <code>accept</code> makes it pending (or backlog, while a future date \
         holds it); <code>decline</code> cancels it, keeping <code>reason</code> as a note; \
         <code>duplicate</code> cancels it, moves its notes and dependents to <code>of</code> \
         and links the \
         two with <code>duplicates</code>, adding <code>of</code> and \
         <code>moved_annotations</code>. A task not in triage is a <code>conflict</code>; a \
         decline or duplicate of a task another holder claims is one too, unless \
         <code>force_claim</code> (D236). \
         <code>event.revert</code> takes back an accept or a decline.",
    ),
    (
        "task.bulk",
        &["tasks", "changes", "dry_run"],
        "<code>{count, dry_run, tasks}</code> (D393). The same changes on several tasks, in one \
         transaction and as one step: <code>event.revert</code> puts the whole step back or \
         refuses it (D391). A daemon client gets one notice per \
         event, so two for a task with two changes. When one task refuses, nothing changes: the error names every task that refuses, and its \
         <code>data.refused</code> has each one's own error.",
    ),
    (
        "task.triage_list",
        &[],
        "<code>{tasks, total, next_offset}</code> (D238). The triage inbox in one read, oldest \
         first: each proposal with the <code>client</code> its add named and the task it was \
         <code>discovered_from</code>. <code>next_offset</code> is null on the last page.",
    ),
];
