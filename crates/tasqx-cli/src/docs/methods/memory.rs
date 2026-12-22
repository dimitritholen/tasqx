//! Memory documents and notes.

use super::Row;

pub(super) const MEMORY: &[Row] = &[
    (
        "memory.add",
        &["title", "body"],
        "<code>{id, title, project, standing, created}</code>. Body stored verbatim (D41). \
         <code>project</code> is optional free-standing scoping (#134); an unset doc stays \
         global rather than defaulting onto whatever project is current. \
         <code>standing</code> (default false) marks a ruling meant for every session of its \
         scope, and above fifteen such docs in one scope the result also carries a \
         <code>hint</code> to merge or retract (D156).",
    ),
    (
        "memory.get",
        &["id"],
        "<code>{id, title, body, source, project, rev, created, modified}</code> — one doc \
         whole, by the id a search hit carries, unless <code>max_body_bytes</code> or \
         <code>body_offset</code> slices the body; a cut names <code>next_body_offset</code> \
         (D305). A caller who slices here owns the write-back: <code>memory.update</code> \
         stores what it is sent. An annotation id is refused, naming the task to read it from.",
    ),
    (
        "memory.search",
        &["query"],
        "<code>{count, total, has_more, hits, matched, matched_any, relaxed, semantic}</code> — docs + \
         annotations ranked by meaning and by words (D196): an embedding model built into the \
         binary lists entries whose best passage is at least <code>min_similarity</code> (0 to \
         1, default 0.30) close to the query, FTS5 lists them by bm25, stemmed (porter \
         tokenizer, #128) so \"reviewing\" matches a doc that only says \"review\", and the \
         lists are fused by weighted reciprocal rank. Each hit says <code>via</code> (<code>lexical</code>, \
         <code>semantic</code>, <code>both</code>), its <code>similarity</code> and fused \
         <code>score</code>; <code>rank</code> is the negated score, lower is better. \
         <code>mode</code> is <code>hybrid</code> (default), <code>lexical</code> (words only, \
         as <code>raw</code> always is) or <code>semantic</code>; a query with no word of three \
         letters (an id such as <code>D41</code>) is matched by words alone, and \
         <code>semantic</code> is null. <code>matched</code> is the FTS5 expression actually \
         run, which is how <code>count: 0</code> is told apart from a store holding nothing on \
         the subject. In hybrid mode the same words joined with OR run as a third list, \
         weighted below the others (<code>matched_any</code>); a hit only it found says \
         <code>partial</code>, and <code>relaxed</code> is true when one is on the page \
         (D193). Under <code>mode: lexical</code> the OR runs only when nothing holds \
         every word, as before. \
         <code>total</code> is every entry either side matched before <code>limit</code> truncates (#132), and \
         <code>project</code> scopes to one project's docs plus its tasks' annotations (#134), and \
         <code>source_prefix</code> keeps only docs whose stored source starts with it, literally \
         and case-sensitively, before the page and <code>total</code> (D240). \
         Each hit carries its own <code>project</code> too (null for global knowledge, #657), so a \
         store-wide search says which project it came from.",
    ),
    (
        "memory.remove",
        &["id"],
        "<code>{id, removed}</code>.",
    ),
    (
        "memory.import",
        &["docs"],
        "In place of <code>docs</code> a call may give the <code>path</code> of a folder that \
         tasqx reads itself (D357). <code>{imported, replaced, docs}</code>, each doc \
         <code>{id, title, source, project, replaced, _rev}</code>. One transaction; same \
         <code>source</code> replaces IN PLACE (id and creation date kept), bumps that doc's \
         <code>_rev</code> (D143) and is counted in <code>replaced</code>; a batch naming one \
         <code>source</code> twice is refused whole (D174). <code>project</code> scopes every doc \
         in the batch (#657): omitted, an existing doc keeps its prior scope (like \
         <code>standing</code>) and a new one lands global; named, it moves an existing doc's \
         scope on re-import, the same way <code>memory.update --project</code> would.",
    ),
    (
        "memory.refresh",
        &[],
        "<code>{checked, refreshed, missing, failed, unchanged, rekeyed, rekey_blocked}</code> — re-reads every doc that \
         recorded an origin file (D180) whose file has changed since, through the same upsert a \
         re-import uses: id and creation date kept, <code>rev</code> bumped (D143), \
         <code>project</code> and <code>standing</code> left alone. Stored mtime and size are \
         the fast filter and the bytes are the truth, so a <code>touch</code> counts as \
         <code>unchanged</code>, which counts content: a legacy source re-keyed to its D203 key is listed under <code>rekeyed</code> and still bumps <code>rev</code>. A doc whose file cannot be read is listed under \
         <code>missing</code> and left exactly as it is — nothing is ever deleted. \
         A file without text is listed under <code>failed</code> and its doc keeps its title and body (D357), \
         and so is a doc that changed while the files were read: it is not written over (D370). \
         <code>dry_run</code> reports the same answer and writes nothing.",
    ),
    (
        "memory.rulings",
        &[],
        "<code>{project, inference, section, shown, gist, omitted, bytes, budget}</code> — the \
         standing rulings that hold in <code>workdir</code> (the caller's directory), packed as \
         one text, <code>section</code> (D332). It is what an MCP session's handshake and \
         <code>tasqx mcp instructions</code> carry, for a client that is not an MCP host. \
         <code>ref</code> puts a task's pinned docs first and ranks the rest for it (D246). \
         <code>max_bytes</code> bounds the text and counts what it leaves out in \
         <code>omitted</code>; without it every ruling is listed.",
    ),
    (
        "memory.list",
        &[],
        "<code>{count, total, next_offset, docs}</code> — the same paging shape as \
         <code>task.list</code> (#133). Browses docs newest-modified first, without a query; \
         each row carries a <code>body_preview</code>, not the full body, and a \
         <code>standing</code> flag; <code>standing</code> filters to only standing docs \
         (<code>true</code>) or only the rest (<code>false</code>), omitted for all (D156). \
         <code>include_unscoped</code> (needs <code>project</code>) adds the docs with no project \
         to that project's; <code>unscoped_only</code> lists only those and is refused with \
         <code>project</code> (D250).",
    ),
    (
        "memory.update",
        &["id"],
        "<code>{id, title, source, project, standing, rev, modified}</code> — replaces a doc's \
         fields IN PLACE (#135), the correction path <code>memory.remove</code>'s permanence has \
         none of. <code>standing</code> sets or clears the flag and bumps <code>rev</code> like \
         any other edit (D156). <code>expected_rev</code> is <code>task.modify</code>'s \
         optimistic-concurrency guard, unchanged: mismatched, it is a <code>conflict</code> \
         naming both revs.",
    ),
    (
        "note.add",
        &["body"],
        "The note: <code>{id, short_id, body, project, status, promoted_to, created, modified, \
         _rev, has_links, promoted_task_short_id}</code> (D241). A quick-capture note is neither a task nor a memory \
         doc: it scores no urgency, stays out of <code>@working</code> and reports, and \
         <code>memory.search</code> never sees it. Its <code>short_id</code> comes from its own \
         counter. <code>project</code> must name a live project.",
    ),
    (
        "note.list",
        &[],
        "<code>{count, total, next_offset, notes}</code> — the D70 page, newest first, bodies \
         whole unless <code>max_body_bytes</code> cuts one (D148's <code>body_truncated</code> \
         and <code>body_bytes</code>). <code>status</code> is <code>open</code> (default), <code>archived</code> or \
         <code>all</code>; <code>links</code> keeps only bodies holding an \
         <code>http://</code> or <code>https://</code> link; <code>query</code> is a \
         case-insensitive substring, not a ranked search (D241).",
    ),
    (
        "note.get",
        &["id"],
        "One note, by uuid or short id, cut like <code>note.list</code>'s rows when \
         <code>max_body_bytes</code> is given (D241).",
    ),
    (
        "note.update",
        &["id"],
        "The note after the change. <code>status: archived</code> archives it and \
         <code>open</code> brings it back; <code>expected_rev</code> mismatched is a \
         <code>conflict</code> naming both revs (D241).",
    ),
    (
        "note.remove",
        &["id"],
        "<code>{id, short_id, removed}</code> — deletes the note for good; \
         <code>event.revert</code> refuses it (D241). <code>expected_rev</code> mismatched is a \
         <code>conflict</code>, and the note stays.",
    ),
    (
        "note.promote",
        &["id", "to"],
        "<code>{note, task|doc}</code> — in one transaction, <code>to: task</code> files a \
         task through <code>task.add</code>'s own write (the note's project, else the \
         default), with the full body as its first annotation when the title does not say all \
         of it; <code>to: memory</code> files a doc through <code>memory.add</code>'s. The \
         title is <code>title</code> or the body's first line cut at 80 characters. The note is \
         archived with <code>promoted_to</code> naming what it became by uuid; promotion is \
         terminal, so a promoted note is refused and cannot be reopened (D241).",
    ),
];
