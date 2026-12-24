//! What hangs off a task: tags, notes, checks, tokens, dependencies and links.

use super::Row;

pub(super) const ATTACHED: &[Row] = &[
    (
        "tag.add",
        &["ref", "tags"],
        "The task's tags.",
    ),
    (
        "tag.remove",
        &["ref", "tags"],
        "The task's remaining tags, plus <code>removed</code>. A tag the task \
         does not have is <code>not_found</code> and removes <em>nothing</em> — \
         all or nothing, so a typo can never answer ok.",
    ),
    (
        "annotation.add",
        &["ref", "body"],
        "The annotation. Takes <code>task.modify</code>'s <code>expected_rev</code>: a stale one is a <code>conflict</code> and nothing is written.",
    ),
    (
        "check.add",
        &["ref", "body"],
        "<code>{short_id, check{id, body, state, evidence, position, created, modified}}</code>. \
         One acceptance criterion (D138), appended at the end and starting <code>open</code>. \
         tasqx NEVER RUNS a check: the body is a claim and <code>evidence</code> is a citation, \
         both stored verbatim and neither interpreted. What runs commands is a hook the operator \
         installed, calling <code>check.set</code> like any other client.",
    ),
    (
        "check.set",
        &["ref", "check_id", "position", "state"],
        "<code>{short_id, check_id, state}</code>. <code>state</code> is \
         <code>open|passed|failed</code>; <code>failed</code> is a normal outcome, not an error. \
         <code>evidence</code> is optional — some criteria are met by something nobody can \
         quote, and inventing a citation is worse than an unproven pass. Name the check by \
         exactly one of <code>check_id</code> or <code>position</code> (1-based, in the order \
         <code>task.get</code> lists them); an unknown one is <code>not_found</code> listing the \
         task's checks. A stale <code>expected_rev</code> is a <code>conflict</code>.",
    ),
    (
        "check.remove",
        &["ref", "check_id", "position"],
        "<code>{short_id, check_id, removed}</code>. For a criterion that was the wrong thing to \
         ask; one the work did not meet is <code>check.set failed</code>. The check is named as on \
         <code>check.set</code>; a mismatched <code>expected_rev</code> is a <code>conflict</code>.",
    ),
    (
        "annotation.remove",
        &["ref", "annotation_id"],
        "<code>{short_id, removed}</code>. <code>annotation_id</code> is the full id, a unique \
         prefix of 8+ characters (ambiguous is <code>conflict</code>, listing the candidates) \
         or the note's 1-based position on the task, as <code>tasqx show</code> numbers it \
         (D211). Scrubs the annotation's body in the store (D113) — a hard delete, not a hide — and \
         <code>removed</code> names only the id and the instant, never the text. An unknown or \
         already-removed id is <code>not_found</code>, a mismatched <code>expected_rev</code> a \
         <code>conflict</code>; <code>event.revert</code> does not cover this op.",
    ),
    (
        "annotation.move",
        &["ref", "annotation_id", "to"],
        "<code>{short_id, annotation, to}</code>. Puts one note on another task (D211): its id, \
         body and <code>created</code> are kept, only the task changes, and search follows. \
         <code>to</code> is the destination task ref; moving to the task the note is already \
         on is <code>conflict</code>, a missing task or note <code>not_found</code>. \
         <code>event.revert</code> puts it back.",
    ),
    (
        "annotation.update",
        &["ref", "annotation_id", "body"],
        "<code>{short_id, annotation, _rev}</code>. Replaces one note's body IN PLACE (D165): \
         its id, <code>created</code> and position are kept, so a corrected first note stays \
         the card's Description, and search re-indexes the new text. \
         <code>expected_rev</code> is the TASK's <code>_rev</code>, as on \
         <code>task.modify</code>. A removed note is <code>not_found</code>; \
         <code>event.revert</code> puts the previous body back.",
    ),
    (
        "token.add",
        &["ref", "tool", "source", "confidence"],
        "<code>{short_id, measurement, replaced}</code>. Records AI token spend; never bumps \
         <code>_rev</code>. <code>total_tokens</code> is one unsplit count, refused beside \
         the split four (D167); a missing required field is refused together with every \
         other one missing. A repeated <code>idempotency_key</code> on the same task \
         returns the measurement it already banked, unchanged. Counts add up; with \
         <code>correct: true</code> this one replaces every self-report of the same \
         <code>actor</code> on the task, and only then the answer has <code>replaced</code>, \
         the counts that are gone, and <code>holder_unknown</code> when counts stayed \
         because nothing says who reported them. So send the total of all that actor spent \
         on the task, not of the last turn (D375).",
    ),
    (
        "token.remove",
        &["measurement_id"],
        "<code>{short_id, removed}</code>. Deletes one measurement by id, whoever recorded it \
         and however (D99). To put your own wrong count right, use <code>token.add</code> with \
         <code>correct</code>. <code>removed</code> is \
         the measurement object that is now gone.",
    ),
    (
        "dependency.add",
        &["ref", "depends_on"],
        "Dep state + <code>blocked</code>. Takes <code>task.modify</code>'s <code>expected_rev</code>: a stale one is a <code>conflict</code> and nothing is written.",
    ),
    (
        "dependency.remove",
        &["ref", "depends_on"],
        "Dep state + <code>blocked</code>. Takes <code>task.modify</code>'s <code>expected_rev</code>: a stale one is a <code>conflict</code> and nothing is written.",
    ),
    (
        "link.add",
        &["from", "to", "relation"],
        "<code>{id, from, to, relation, metadata, created_at, created}</code> — one explicit edge \
         of the knowledge graph (D160). <code>from</code> and <code>to</code> are NODE references: \
         a task short id or uuid, a bare uuid, or <code>task:</code>/<code>memory:</code>/\
         <code>annotation:</code>/<code>project:</code> plus an id (a project also by name), and \
         they come back resolved as <code>&lt;type&gt;:&lt;uuid&gt;</code>. <code>relation</code> \
         is one of <code>references</code>, <code>supersedes</code>, \
         <code>implements_decision</code>, <code>derived_from</code>, <code>contradicts</code>, \
         <code>duplicates</code> or <code>pins</code> (a task's ruling handed in full to every \
         session on it, D246); anything else is refused by name. Adding the same from/to/relation twice is idempotent \
         and answers <code>created: false</code> with the id the first call minted; a self-link \
         is refused and a cycle is not. <code>expected_rev</code> guards the <code>from</code> \
         endpoint when it has one (a task or a doc) and is ignored for an annotation or project, \
         which carry no rev.",
    ),
    (
        "link.remove",
        &["id"],
        "<code>{id, removed}</code>. By the link's own id — removing one that is not there is \
         <code>not_found</code>, not a no-op.",
    ),
    (
        "link.list",
        &[],
        "<code>{count, total, next_offset, links}</code> — the same paging shape as \
         <code>task.list</code> (D70), newest first. <code>ref</code> is a node reference and \
         matches EITHER endpoint, so a node's whole neighbourhood is one call; omit it to list \
         the store's links. <code>relation</code> narrows to one of the five. An omitted \
         <code>limit</code> defaults to 100 and a named one is clamped to 1,000.",
    ),
    (
        "graph.query",
        &["root"],
        "<code>{root, depth, select, nodes, edges, node_count, edge_count, truncated, \
         omitted_nodes, omitted_edges, include_inferred}</code> — one bounded projection of the \
         knowledge graph around <code>root</code> (D160), which is a node reference in \
         <code>link.add</code>'s grammar. With <code>root: null</code> and a <code>select</code> \
         (<code>blocked</code> or <code>orphans</code>) it answers a whole-store question \
         instead, under the same caps, and <code>depth</code> is refused. Nodes come back ordered by depth, kind then id and edges by relation, \
         <code>from</code> then <code>to</code>, so the same call twice is the same JSON. \
         <code>depth</code> is 0–4 (default 2), <code>max_nodes</code> 1–1,000 (default 250) and \
         <code>max_edges</code> 1–5,000 (default 750), each refused by name rather than clamped; \
         <code>truncated</code> and the two omitted counts say when a cap bit. Every edge names \
         its <code>kind</code> and <code>source</code>: <code>structural</code> for one read out \
         of the store, <code>inferred</code> with a <code>confidence</code> for the \
         <code>search_match</code> and <code>shared_tag</code> edges \
         <code>include_inferred</code> computes and nothing stores.",
    ),
];
