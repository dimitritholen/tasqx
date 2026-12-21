//! `memory.*`: the frozen answers.

use crate::vocabulary::{nul, nul_of, opt, req, req_of, Field, Shape, Ty};

pub(super) const DOC_EXPORT_ROW: &[Field] = &[
    req("id", Ty::Str),
    nul("source", Ty::Str),
    req("title", Ty::Str),
    req("body", Ty::Str),
    req("created", Ty::Str),
    req("modified", Ty::Str),
    // #134/#135: additive, so a pre-#134 export/get still typechecks.
    nul("project", Ty::Str),
    req("_rev", Ty::Int),
    // #101: additive — every doc states whether it is standing, so a restore
    // carries the flag and a reader never has to infer it from absence.
    req("standing", Ty::Bool),
    // #788/D180: the origin file this doc was imported from. Nullable on
    // every read, because a doc `memory.add` wrote has no file behind it —
    // and stated rather than omitted, so "no origin" and "an older build"
    // are not the same answer.
    nul("origin_path", Ty::Str),
    nul("origin_mtime", Ty::Int),
    nul("origin_size", Ty::Int),
];
pub(super) const MEMORY_HIT_ROW: &[Field] = &[
    req("id", Ty::Str),
    req("kind", Ty::Str),
    req("title", Ty::Str),
    nul("source", Ty::Str),
    req("snippet", Ty::Str),
    req("rank", Ty::Num),
    // #101: additive, and NULL on an annotation hit — `standing` is a
    // property of a doc, and the UNION the two arms form needs the column on
    // both sides regardless.
    nul("standing", Ty::Bool),
    // #657: which project this hit belongs to (null for global knowledge) —
    // a doc's own column, or the annotation's task's, same split `source`
    // already draws.
    nul("project", Ty::Str),
    // #790/D180: whether a doc hit's origin file has moved on since it was
    // imported — null on an annotation hit and on a doc `memory.add` wrote,
    // which has no origin file to compare against.
    nul("stale", Ty::Bool),
    // D235: the cited paths and symbols gone from the caller's `workdir`,
    // read at read time — null on an annotation hit and with no `workdir`.
    nul("stale_refs", Ty::Array),
    // #807/D219: when the entry last changed — a doc's `modified`, an
    // annotation's `created` (an edit does not move it). Always set; the desktop date filter
    // reads it.
    req("modified", Ty::Str),
    // D196: which list found the hit (`lexical`, `semantic`, `both`), its
    // best chunk's cosine (null with no vector or no semantic side), and the
    // fused score `rank` is the negation of.
    req("via", Ty::Str),
    nul("similarity", Ty::Num),
    req("score", Ty::Num),
    // #838: the hit's only word evidence is D193's any-word list — it lacks
    // some of the query's words.
    req("partial", Ty::Bool),
];
pub(super) const R_MEMORY_ADD: Shape = &[&[
    req("id", Ty::Str),
    req("title", Ty::Str),
    // #134: additive, nullable — a doc with no `project` stays unscoped.
    nul("project", Ty::Str),
    // #101: additive — the add echoes the flag it stored.
    req("standing", Ty::Bool),
    req("created", Ty::Str),
    // #101: present ONLY when this add pushed its scope past
    // `STANDING_SOFT_CAP` — a consolidation hint, so absence is the ordinary
    // answer and a client tests for the key rather than reading its value.
    opt("hint", Ty::Str),
    // D249: present only for a standing doc whose title is over 120 bytes.
    opt("warnings", Ty::Array),
    // D237, additive: always present, empty when nothing looks alike.
    req_of(
        "similar",
        Ty::Array,
        &[&[
            req("id", Ty::Str),
            req("title", Ty::Str),
            req("similarity", Ty::Num),
        ]],
    ),
    // D237, additive: whether the comparison could not run (and `similar`
    // is empty for that reason, not because nothing looks alike).
    req("similar_skipped", Ty::Bool),
]];
pub(super) const R_MEMORY_SEARCH: Shape = &[&[
    req("count", Ty::Int),
    // #132: every row the MATCH found before `limit` truncated, and the same
    // comparison already done as a boolean for a caller that wants only that.
    req("total", Ty::Int),
    req("has_more", Ty::Bool),
    // D292, additive: the offset of the next window, null on the last one.
    nul("next_offset", Ty::Int),
    req_of("hits", Ty::Array, &[MEMORY_HIT_ROW]),
    // The FTS5 expression this search actually ran (D69), so `count: 0` can be
    // told apart from a store that holds nothing on the subject. Null only
    // under `mode: semantic`, which runs no expression (D196) — a mode no v1
    // client sends.
    nul("matched", Ty::Str),
    // D193: no entry held every word and the any-word list ran — under
    // `mode: lexical` in place of the all-words search (`matched` is then
    // that OR), in hybrid mode beside it (`matched_any`).
    req("relaxed", Ty::Bool),
    // #838: the any-word expression, when it ran.
    nul("matched_any", Ty::Str),
    // D196: the meaning side's model and floor, or null when it did not run.
    nul_of("semantic", Ty::Object, SEARCH_SEMANTIC),
    // #838: why meaning did not run when it was asked for.
    nul_of("semantic_skipped", Ty::Object, SEARCH_SEMANTIC_SKIPPED),
]];
const SEARCH_SEMANTIC_SKIPPED: Shape = &[&[
    req("code", Ty::Str),
    req("reason", Ty::Str),
    req("content_words", Ty::Int),
    req("known_words", Ty::Int),
]];
const SEARCH_SEMANTIC: Shape = &[&[req("model", Ty::Str), req("min_similarity", Ty::Num)]];
pub(super) const R_MEMORY_REMOVE: Shape = &[&[req("id", Ty::Str), req("removed", Ty::Bool)]];

/// One doc, whole. The same eight columns `store.export` emits per doc, because
/// they are the same row — a per-document read and a whole-store dump that
/// disagreed about what a document IS would be two answers to one question.
pub(super) const R_MEMORY_GET: Shape = &[DOC_EXPORT_ROW, MEMORY_GET_REFS, MEMORY_GET_SLICE];

/// D235: what a read adds to the stored row — a check against the working
/// tree, so `store.export` does not carry it.
const MEMORY_GET_REFS: &[Field] = &[nul("stale_refs", Ty::Array)];

/// D305: the slice markers, [`ANNOTATION_CAP`]'s reason one read over —
/// optional, present only when `max_body_bytes` or `body_offset` was given
/// and the answer is not the whole body, so a read that names neither keeps
/// the shape it always had.
const MEMORY_GET_SLICE: &[Field] = &[
    opt("body_offset", Ty::Int),
    opt("body_bytes", Ty::Int),
    opt("body_truncated", Ty::Bool),
    opt("next_body_offset", Ty::Int),
];

/// #133: one row of `memory.list` — recency metadata plus a short preview, not
/// the full body (a browse page of whole bodies is the thing `memory.search`'s
/// own budget reasoning already ruled out for search hits, one method over).
const MEMORY_LIST_ROW: &[Field] = &[
    req("id", Ty::Str),
    req("title", Ty::Str),
    nul("source", Ty::Str),
    nul("project", Ty::Str),
    req("created", Ty::Str),
    req("modified", Ty::Str),
    req("_rev", Ty::Int),
    req("body_preview", Ty::Str),
    req("body_truncated", Ty::Bool),
    // #101: additive, on every row and not only on a filtered page.
    req("standing", Ty::Bool),
];
pub(super) const R_MEMORY_LIST: Shape = &[&[
    req("count", Ty::Int),
    req("total", Ty::Int),
    nul("next_offset", Ty::Int),
    req_of("docs", Ty::Array, &[MEMORY_LIST_ROW]),
]];
pub(super) const R_MEMORY_UPDATE: Shape = &[&[
    req("id", Ty::Str),
    req("title", Ty::Str),
    nul("source", Ty::Str),
    nul("project", Ty::Str),
    // #101: additive — the update echoes the flag as it now stands, whether
    // this call set it, cleared it or left it alone.
    req("standing", Ty::Bool),
    req("_rev", Ty::Int),
    req("modified", Ty::Str),
    // D249: present only when the call made a standing title over 120 bytes.
    opt("warnings", Ty::Array),
]];
const IMPORTED_DOC_ROW: &[Field] = &[
    req("id", Ty::Str),
    req("title", Ty::Str),
    nul("source", Ty::Str),
    // #657: the batch's own `project`, echoed per doc like `memory.add`'s own
    // result already does — null when the import named none.
    nul("project", Ty::Str),
    req("replaced", Ty::Bool),
    req("unchanged", Ty::Bool),
    req("_rev", Ty::Int),
];
pub(super) const R_MEMORY_IMPORT: Shape = &[&[
    req("imported", Ty::Int),
    req("replaced", Ty::Int),
    req("unchanged", Ty::Int),
    req_of("docs", Ty::Array, &[IMPORTED_DOC_ROW]),
    // #972: additive — each doc a replace overwrote, always present.
    req_of("replaced_docs", Ty::Array, &[REPLACED_DOC_ROW]),
]];
const REPLACED_DOC_ROW: &[Field] = &[
    req("id", Ty::Str),
    req("source", Ty::Str),
    req("previous_title", Ty::Str),
];

/// One doc `memory.refresh` re-read from its file (#789).
const REFRESHED_DOC_ROW: &[Field] = &[req("id", Ty::Str), nul("source", Ty::Str)];

/// One doc whose origin file the sweep could not read. `origin_path` is
/// required and non-null: the row exists because that path was stored, and a
/// report that cannot say which file is gone reports nothing.
const MISSING_DOC_ROW: &[Field] = &[
    req("id", Ty::Str),
    nul("source", Ty::Str),
    req("origin_path", Ty::Str),
];

/// D332: the packed standing rulings.
pub(super) const R_MEMORY_RULINGS: Shape = &[&[
    nul("project", Ty::Str),
    nul("inference", Ty::Str),
    nul("section", Ty::Str),
    req("shown", Ty::Int),
    req("gist", Ty::Int),
    req("omitted", Ty::Int),
    req("bytes", Ty::Int),
    req("budget", Ty::Int),
]];
pub(super) const R_MEMORY_REFRESH: Shape = &[&[
    req("checked", Ty::Int),
    req_of("refreshed", Ty::Array, &[REFRESHED_DOC_ROW]),
    req_of("missing", Ty::Array, &[MISSING_DOC_ROW]),
    req("unchanged", Ty::Int),
    req("rekeyed", Ty::Array),
    req("rekey_blocked", Ty::Array),
]];
