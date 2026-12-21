//! Memory docs: writing, searching and reading them.

use super::{f, n, o, FieldDoc, MethodShape};

/// One near-duplicate in `memory.add`'s `similar` (D237).
pub(crate) const MEMORY_ADD_SIMILAR: &[FieldDoc] = &[
    f("id", "string", "The existing doc's uuid — what `memory.get` takes."),
    f("title", "string", "The existing doc's title."),
    f("similarity", "number", "How alike the two read: the new doc's embedding against the existing doc's closest chunk, rounded to three decimals; at or above the threshold D237 tuned."),
];

/// `memory.add`'s result.
pub const R_MEMORY_ADD: &[FieldDoc] = &[
    f(
        "id",
        "string",
        "The new doc's uuid — what a search hit carries and `memory.get` takes.",
    ),
    f("title", "string", "The doc's title, as stored."),
    n(
        "project",
        "string",
        "The project the doc is scoped to, or null for a global one (#134).",
    ),
    f(
        "standing",
        "boolean",
        "Whether the doc was stored as a standing ruling — one meant for every session of its scope (D156).",
    ),
    f("created", "string", "When it was stored."),
    o(
        "hint",
        "string",
        "Present only when this add pushed its scope past the soft cap on standing docs: a nudge to merge or retract one. Test for the key, not its value (D156).",
    ),
    o(
        "warnings",
        "array",
        "Present only when the doc is standing and its title is over 120 bytes: one line saying so, since a session whose handshake overflows sees only titles. A warning, never a refusal (D249).",
    ),
    f(
        "similar",
        "array",
        "Always present: up to three docs of the same project or none, with a vector in the search index, that look like this one, best first, each `{id, title, similarity}`; empty when none does. A warning only — the doc was stored either way (D237).",
    ),
    f(
        "similar_skipped",
        "boolean",
        "Always present: true when the comparison could not run, so `similar` is empty for that reason rather than because nothing looks alike; the doc was stored either way (D237).",
    ),
];

/// `memory.search`'s result.
pub const R_MEMORY_SEARCH: &[FieldDoc] = &[
    f("count", "integer", "How many hits came back."),
    f("total", "integer", "How many entries matched before `limit` truncated: every all-words match and every semantic one at or above the floor, counted once. An entry only the any-word list found is not counted unless those two found nothing (#132, D196)."),
    f("has_more", "boolean", "Whether a counted match (see `total`) is left in the ranked pool a cursor reaches; a hybrid search ranks at most 1,000 entries per list (D292)."),
    n("next_offset", "integer", "The `offset` that reads the next window of hits; null once the ranked pool is walked, and for `limit: 0` (D292)."),
    f("hits", "array", "The hits, best first: the all-words, any-word and semantic lists fused by weighted reciprocal rank, docs and annotations together (D196)."),
    n("matched", "string", "The FTS5 expression actually run — how `count: 0` is told apart from a store holding nothing on the subject. Null under `mode: semantic`, which runs none."),
    f("relaxed", "boolean", "Whether no entry held every word of a plain query and the any-word list ran (D193). In hybrid mode that list always runs for two content words or more and its hits say `partial`; under `mode: lexical` it runs only when no entry has every word, and then `matched` is that OR. Always false for `raw` and `mode: semantic`."),
    n("matched_any", "string", "The any-word OR expression, when it ran (#838): always in hybrid mode for a query of two content words or more, only as D193's fallback under `mode: lexical`."),
    n("semantic", "object", "The meaning side's `{model, min_similarity}`, or null when it did not run: `mode: lexical` or `raw`, a query with no word of three letters or more that is not a stopword (an id such as `D41`), fewer than half its content words known to the model whole, or nothing to compare against — `semantic_skipped` says which (D196)."),
    n("semantic_skipped", "object", "Why the meaning side did not run when the mode asked for it: `{code, reason, content_words, known_words}`; null when it ran, and under `mode: lexical` or `raw` (#838)."),
];

/// `memory.search`'s `semantic_skipped` object.
pub(crate) const R_MEMORY_SEARCH_SEMANTIC_SKIPPED: &[FieldDoc] = &[
    f("code", "string", "Why, as a stable code to branch on: `no_content_word` (no word of three letters or more — an id such as `D41`), `unknown_words` (fewer than half the content words are one whole vocabulary token, or none is known), `no_vectors` (nothing indexed in scope to compare against), `unavailable` (the meaning index could not be read this time; try again)."),
    f("reason", "string", "The same, in words for a person; its text may change."),
    f("content_words", "integer", "The query's content words: whitespace-separated words, trimmed of punctuation, with three letters or more and not a stopword — an identifier such as `D41` is not one."),
    f("known_words", "integer", "How many of them the model knows whole: every piece the tokenizer splits the word into, punctuation left out, is one vocabulary token, not `##` pieces and not `[UNK]`."),
];

/// `memory.search`'s `semantic` object.
pub(crate) const R_MEMORY_SEARCH_SEMANTIC: &[FieldDoc] = &[
    f("model", "string", "The embedding model's id: the table, its revision, the quantisation, and the tokenizer and chunker versions."),
    f("min_similarity", "number", "The floor a semantic hit's best chunk reached, rounded to three decimals (default 0.30)."),
];

/// One search hit — a doc or an annotation, with its snippet and rank.
pub const MEMORY_HIT_ROW: &[FieldDoc] = &[
    f("id", "string", "The doc's id, or the annotation's."),
    f("kind", "string", "`doc` or `annotation` — which store the hit came from."),
    f("title", "string", "The doc's title; for an annotation, the task it is written on."),
    n("source", "string", "Where the doc came from (a file path, `task:#51`), or null."),
    f("snippet", "string", "The matching passage, with the hit in context — for a hit found by meaning alone, the start of its best chunk. Never the whole body."),
    f("rank", "number", "The negated fused `score` (D196). Lower is a better match and the hits arrive in ascending `rank`; the number is not comparable between searches and is not a threshold (D154)."),
    n("standing", "boolean", "For a doc hit, whether it is a standing ruling (D156); null on an annotation hit, which has no such flag."),
    n("project", "string", "Which project this hit is scoped to — a doc's own column, or the annotation's task's — or null for global knowledge (#657)."),
    n("stale", "boolean", "true when the doc's origin file no longer matches what was imported; null for annotations and docs with no origin (D180)."),
    n("stale_refs", "array", "For a doc hit, the paths and `path::symbol` refs it cites that are gone from the git toplevel of the caller's `workdir`; empty when none are, or none can be checked. Null on an annotation hit and when no `workdir` was given (D235)."),
    f("modified", "string", "When the entry last changed: a doc's `modified`, an annotation's `created` (annotations carry no modified time, so an edit does not move it, the same rule `graph.query` uses for a node) — what a date window filters hits on (D219)."),
    f("via", "string", "Which side found it: `lexical` (words — all of them, which `matched` explains, or only some, which `partial` says and `matched_any` explains), `semantic` (meaning; `similarity` explains it) or `both` (D196)."),
    n("similarity", "number", "Its best chunk's cosine to the query, to three decimals — also on a hit the words found, when the entry has a vector; null when it has none or the semantic side did not run."),
    f("score", "number", "The fused score: Σ weight/(20 + rank) over the lists it is on — every word 1.0, any word 0.35, meaning 1.3 (D196, #838). Higher is better."),
    f("partial", "boolean", "true when the only words that found it are D193's any-word list: it lacks some of the query's words. `relaxed` is true when any hit on the page is."),
];

/// One knowledge doc. The same row `memory.get` and `store.export` both answer with.
pub const DOC_EXPORT_ROW: &[FieldDoc] = &[
    f("id", "string", "The doc's uuid."),
    n("source", "string", "Where it came from — the path `memory.import` keyed on, or null."),
    f("title", "string", "The doc's title."),
    f("body", "string", "The body, stored verbatim (D41): whole, unless `memory.get` was given `max_body_bytes` or `body_offset`, which slice it (D305)."),
    f("created", "string", "When it was first stored."),
    f("modified", "string", "When it last changed."),
    n("project", "string", "The project it is scoped to, or null."),
    f("_rev", "integer", "The row's revision counter, bumped by every write. Send it back as `expected_rev` to make a change conditional."),
    f("standing", "boolean", "Whether it is a standing ruling, meant for every session of its scope (D156). Stated on every doc, so a restore carries it."),
    n("origin_path", "string", "The absolute path of the file `memory.import` read this doc from, or null when no import set one (D180)."),
    n("origin_mtime", "integer", "That file's modification time in unix seconds when it was read, or null (D180)."),
    n("origin_size", "integer", "That file's size in bytes when it was read, or null (D180)."),
];

/// What `memory.get` adds to [`DOC_EXPORT_ROW`]: a read-time check, so not
/// part of the row a backup carries (D235).
pub const MEMORY_GET_REFS: &[FieldDoc] = &[
    n("stale_refs", "array", "The paths and `path::symbol` refs the doc cites that are gone from the git toplevel of the caller's `workdir`; empty when none are, or none can be checked; null when no `workdir` was given (D235)."),
];

/// `memory.get`'s slice markers (D305), present only when `max_body_bytes` or
/// `body_offset` was given and the answer is not the whole body.
pub const MEMORY_GET_SLICE: &[FieldDoc] = &[
    o("body_offset", "integer", "Where this body starts in the doc, in bytes: the `body_offset` asked for, stepped back to a character boundary. Present only when one was given (D305)."),
    o("body_bytes", "integer", "The whole body's size in bytes. Present only when this answer is not the whole body (D305)."),
    o("body_truncated", "boolean", "Present and true only when the body was cut before its end (D305)."),
    o("next_body_offset", "integer", "The `body_offset` that reads on from the cut. Present exactly when `body_truncated` is (D305)."),
];

/// `memory.remove`'s result.
pub const R_MEMORY_REMOVE: &[FieldDoc] = &[
    f("id", "string", "The doc that is gone."),
    f(
        "removed",
        "boolean",
        "Always true on success. Removal is permanent and outside `undo`.",
    ),
];

/// `memory.rulings`' result (D332).
pub const R_MEMORY_RULINGS: &[FieldDoc] = &[
    n("project", "string", "The project the rulings are for, read off `workdir`, else the default project. Null when neither names one, and then only unscoped rulings are listed."),
    n("inference", "string", "How the project was found: `working directory` or `default project`."),
    n("section", "string", "The packed text: the standing rulings, then recent notes of the project while there is room. Null when there is nothing to show, or when `max_bytes` is too small for even the notice that rulings were left out; `omitted` tells the two apart."),
    f("shown", "integer", "How many standing rulings `section` lists, by title at least."),
    f("gist", "integer", "How many of those carry their first paragraph."),
    f("omitted", "integer", "How many standing rulings `section` leaves out. Always 0 without `max_bytes`."),
    f("bytes", "integer", "The size of `section` in bytes."),
    f("budget", "integer", "The byte budget it was packed to: `max_bytes`, or the default. Only `max_bytes` is a hard bound."),
];

/// `memory.list`'s result.
pub const R_MEMORY_LIST: &[FieldDoc] = &[
    f("count", "integer", "How many docs came back."),
    f("total", "integer", "How many docs the scope holds."),
    n(
        "next_offset",
        "integer",
        "The `offset` that fetches the next page; null once nothing is left.",
    ),
    f("docs", "array", "The docs, newest-modified first."),
];

/// One row of the doc browser: recency metadata and a preview, not the body (#133).
pub const MEMORY_LIST_ROW: &[FieldDoc] = &[
    f("id", "string", "The doc's uuid."),
    f("title", "string", "Its title."),
    n("source", "string", "Where it came from, or null."),
    n("project", "string", "The project it is scoped to, or null."),
    f("created", "string", "When it was stored."),
    f("modified", "string", "When it last changed — the column this list sorts by."),
    f("_rev", "integer", "The row's revision counter, bumped by every write. Send it back as `expected_rev` to make a change conditional."),
    f("body_preview", "string", "The opening of the body, or all of it when the body is short (`body_truncated` says which) — browsing pays for a preview, not a payload."),
    f("body_truncated", "boolean", "Whether the preview is shorter than the body."),
    f("standing", "boolean", "Whether it is a standing ruling (D156) — on every row, not only on a page filtered by `standing`."),
];

/// `memory.update`'s result.
pub const R_MEMORY_UPDATE: &[FieldDoc] = &[
    f("id", "string", "The doc that changed."),
    f("title", "string", "Its title after the update."),
    n("source", "string", "Its source after the update, or null."),
    n("project", "string", "Its project after the update, or null."),
    f("standing", "boolean", "The standing flag as it now stands, whether this call set it, cleared it or left it alone (D156)."),
    f("_rev", "integer", "The row's revision counter, bumped by every write. Send it back as `expected_rev` to make a change conditional."),
    f("modified", "string", "When the update landed."),
    o("warnings", "array", "Present only when this call changed a standing doc's title, or made a doc standing, and the title is over 120 bytes: one line saying so. An update that touches neither never warns (D249)."),
];

/// The shape of each method documented here.
pub(super) const SHAPES: &[MethodShape] = &[
    (
        "memory.add",
        &[
            ("result", R_MEMORY_ADD),
            ("result.similar[]", MEMORY_ADD_SIMILAR),
        ],
    ),
    (
        "memory.search",
        &[
            ("result", R_MEMORY_SEARCH),
            ("result.hits[]", MEMORY_HIT_ROW),
            ("result.semantic", R_MEMORY_SEARCH_SEMANTIC),
            ("result.semantic_skipped", R_MEMORY_SEARCH_SEMANTIC_SKIPPED),
        ],
    ),
    (
        "memory.get",
        &[
            ("result", DOC_EXPORT_ROW),
            ("result", MEMORY_GET_REFS),
            ("result", MEMORY_GET_SLICE),
        ],
    ),
    ("memory.remove", &[("result", R_MEMORY_REMOVE)]),
    ("memory.rulings", &[("result", R_MEMORY_RULINGS)]),
    (
        "memory.list",
        &[
            ("result", R_MEMORY_LIST),
            ("result.docs[]", MEMORY_LIST_ROW),
        ],
    ),
    ("memory.update", &[("result", R_MEMORY_UPDATE)]),
];
