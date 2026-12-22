//! `memory.*`: the frozen answers.

use crate::case::{case, Case};
use crate::vocabulary::{nul, nul_of, opt, req, req_of, Field, Shape, Ty};
use serde_json::json;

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
const R_MEMORY_ADD: Shape = &[&[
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
const R_MEMORY_SEARCH: Shape = &[&[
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
const R_MEMORY_REMOVE: Shape = &[&[req("id", Ty::Str), req("removed", Ty::Bool)]];

/// One doc, whole. The same eight columns `store.export` emits per doc, because
/// they are the same row — a per-document read and a whole-store dump that
/// disagreed about what a document IS would be two answers to one question.
const R_MEMORY_GET: Shape = &[DOC_EXPORT_ROW, MEMORY_GET_REFS, MEMORY_GET_SLICE];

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
const R_MEMORY_LIST: Shape = &[&[
    req("count", Ty::Int),
    req("total", Ty::Int),
    nul("next_offset", Ty::Int),
    req_of("docs", Ty::Array, &[MEMORY_LIST_ROW]),
]];
const R_MEMORY_UPDATE: Shape = &[&[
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
const R_MEMORY_IMPORT: Shape = &[&[
    req("imported", Ty::Int),
    req("replaced", Ty::Int),
    req("unchanged", Ty::Int),
    req_of("docs", Ty::Array, &[IMPORTED_DOC_ROW]),
    // #972: additive — each doc a replace overwrote, always present.
    req_of("replaced_docs", Ty::Array, &[REPLACED_DOC_ROW]),
    // D357: only of a `path`. Its rows need a symlink, which a test cannot
    // make on every machine, so tests/memory/import_path.rs holds those.
    opt("aliases_skipped", Ty::Array),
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

/// D357: one doc whose origin file was read and not taken.
const FAILED_DOC_ROW: &[Field] = &[
    req("id", Ty::Str),
    nul("source", Ty::Str),
    req("origin_path", Ty::Str),
    req("reason", Ty::Str),
];

/// D332: the packed standing rulings.
const R_MEMORY_RULINGS: Shape = &[&[
    nul("project", Ty::Str),
    nul("inference", Ty::Str),
    nul("section", Ty::Str),
    req("shown", Ty::Int),
    req("gist", Ty::Int),
    req("omitted", Ty::Int),
    req("bytes", Ty::Int),
    req("budget", Ty::Int),
]];
const R_MEMORY_REFRESH: Shape = &[&[
    req("checked", Ty::Int),
    req_of("refreshed", Ty::Array, &[REFRESHED_DOC_ROW]),
    req_of("missing", Ty::Array, &[MISSING_DOC_ROW]),
    // D357: additive, always present.
    req_of("failed", Ty::Array, &[FAILED_DOC_ROW]),
    req("unchanged", Ty::Int),
    req("rekeyed", Ty::Array),
    req("rekey_blocked", Ty::Array),
]];

pub(super) const CASES: &[Case] = &[
    case(
        "memory.add",
        "one doc, beside a look-alike so `similar` has a row",
        |e| {
            e.memory_add(&json!({ "title": "the freeze", "body": "v1 is stable" }))
                .expect("seed a look-alike (D237)");
            e.memory_search(&json!({ "query": "index the look-alike" }))
                .expect("a search stores its vector");
            json!({ "title": "the freeze", "body": "v1 is stable", "source": "DESIGN.md" })
        },
        R_MEMORY_ADD,
    ),
    // #101: the conditional `hint` has no other fixture — it appears only
    // on the add that carries its scope PAST `STANDING_SOFT_CAP`, so the
    // setup has to fill the scope first. Without this case the key is a
    // line of documentation nothing type-checks.
    case(
        "memory.add",
        "a standing doc that crosses the soft cap, so the consolidation `hint` appears",
        |e| {
            for i in 0..tasqx_core::engine::STANDING_SOFT_CAP {
                e.memory_add(&json!({
                    "title": format!("ruling {i}"),
                    "body": "one line",
                    "standing": true,
                }))
                .expect("seed a standing doc");
            }
            e.memory_add(&json!({ "title": "one too many", "body": "the line over the cap" }))
                .expect("seed a look-alike (D237)");
            e.memory_search(&json!({ "query": "index the look-alike" }))
                .expect("a search stores its vector");
            json!({ "title": "one too many", "body": "the line over the cap", "standing": true })
        },
        R_MEMORY_ADD,
    ),
    case(
        "memory.search",
        "a hit across docs and annotations",
        |e| {
            e.memory_add(&json!({
                "title": "the freeze",
                "body": "conformance is the contract of record",
                "source": "DESIGN.md",
            }))
            .expect("doc");
            json!({ "query": "conformance", "limit": 10, "scope": "all", "raw": false })
        },
        R_MEMORY_SEARCH,
    ),
    case(
        "memory.search",
        "the meaning list alone, which runs no expression (D196)",
        |e| {
            e.memory_add(&json!({
                "title": "incident log",
                "body": "login errors after the SSO change",
            }))
            .expect("doc");
            json!({ "query": "authentication problems", "mode": "semantic", "min_similarity": 0.3 })
        },
        R_MEMORY_SEARCH,
    ),
    case(
        "memory.get",
        "one doc, whole — the body a search hit only excerpts",
        |e| {
            let added = e
                .memory_add(&json!({
                    "title": "the freeze",
                    "body": "conformance is the contract of record",
                    "source": "DESIGN.md",
                }))
                .expect("doc");
            json!({ "id": added["id"] })
        },
        R_MEMORY_GET,
    ),
    case(
        "memory.get",
        "D305: a slice from an offset, cut, so every marker is observed",
        |e| {
            let added = e
                .memory_add(&json!({ "title": "long", "body": "abcdefghij" }))
                .expect("doc");
            json!({ "id": added["id"], "body_offset": 2, "max_body_bytes": 3 })
        },
        R_MEMORY_GET,
    ),
    case(
        "memory.remove",
        "an existing doc, by id",
        |e| {
            let added = e
                .memory_add(&json!({ "title": "throwaway", "body": "gone soon" }))
                .expect("doc");
            json!({ "id": added["id"] })
        },
        R_MEMORY_REMOVE,
    ),
    case(
        "memory.import",
        "a two-doc batch, one replacing by source and one without",
        |e| {
            // #972: a replace, so `replaced_docs` carries a row to check.
            e.memory_add(&json!({ "title": "old", "body": "zero", "source": "a.md" }))
                .expect("doc");
            json!({ "docs": [
                { "title": "one", "body": "first", "source": "a.md" },
                { "title": "two", "body": "second" },
            ]})
        },
        R_MEMORY_IMPORT,
    ),
    // D357: `aliases_skipped` is there only for a `path`.
    case(
        "memory.import",
        "a folder the engine reads itself, one doc of it changed since",
        |e| {
            static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "tasqx-conformance-import-{}-{seq}",
                std::process::id()
            ));
            std::fs::create_dir_all(&dir).expect("scratch dir");
            std::fs::write(dir.join("a.md"), "# one\n\nfirst").expect("a doc file");
            let call = json!({ "path": dir.to_string_lossy() });
            e.memory_import(&call).expect("the first import");
            std::fs::write(dir.join("a.md"), "# one\n\nedited").expect("edit it");
            call
        },
        R_MEMORY_IMPORT,
    ),
    case(
        "memory.refresh",
        "one doc whose file was edited, one gone, one emptied, one untouched",
        |e| {
            // A dir per CALL, not per process: several tests walk
            // `cases()` and they run on parallel threads, so one setup
            // clearing a shared directory would delete the files another
            // had just written.
            static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "tasqx-conformance-refresh-{}-{seq}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("scratch dir");
            let write = |name: &str, text: &str| {
                let path = dir.join(name);
                std::fs::write(&path, text).expect("write a doc file");
                path
            };
            let edited = write("edited.md", "# edited\n\nbefore");
            let doomed = write("doomed.md", "# doomed\n\nstill here");
            let emptied = write("emptied.md", "# emptied\n\nstill here");
            let steady = write("steady.md", "# steady\n\nunchanged");
            // No `origin_mtime`/`origin_size`, so every doc takes the byte
            // compare rather than the metadata fast filter — the arm that
            // has to be right, and the one a second-granularity mtime
            // cannot make flaky.
            let doc = |title: &str, body: &str, path: &std::path::Path| {
                json!({
                    "title": title,
                    "body": body,
                    "source": format!("docs/{}", path.file_name().unwrap().to_string_lossy()),
                    "origin_path": path.to_string_lossy(),
                })
            };
            e.memory_import(&json!({ "docs": [
                doc("edited", "# edited\n\nbefore", &edited),
                doc("doomed", "# doomed\n\nstill here", &doomed),
                doc("emptied", "# emptied\n\nstill here", &emptied),
                doc("steady", "# steady\n\nunchanged", &steady),
            ]}))
            .expect("import four docs off real files");
            std::fs::write(&edited, "# edited\n\nafter").expect("edit one");
            std::fs::remove_file(&doomed).expect("delete one");
            std::fs::write(&emptied, "").expect("empty one");
            json!({})
        },
        R_MEMORY_REFRESH,
    ),
    case(
        "memory.rulings",
        "one project ruling, for a directory named after the project",
        |e| {
            e.project_create(&json!({ "name": "home" }))
                .expect("project");
            e.memory_add(&json!({
                "title": "Standing ruling",
                "body": "Quarterly key rotation.",
                "project": "home",
                "standing": true
            }))
            .expect("standing doc");
            json!({ "workdir": "/no/such/home", "max_bytes": 1000 })
        },
        R_MEMORY_RULINGS,
    ),
    case(
        "memory.list",
        "a page of docs, newest-modified first",
        |e| {
            e.memory_add(&json!({ "title": "one", "body": "first" }))
                .expect("doc");
            json!({ "limit": 10, "offset": 0 })
        },
        R_MEMORY_LIST,
    ),
    case(
        "memory.update",
        "an existing doc, correcting its body in place",
        |e| {
            let added = e
                .memory_add(&json!({ "title": "the freeze", "body": "v1 is stable" }))
                .expect("doc");
            json!({ "id": added["id"], "body": "v1 is stable, corrected" })
        },
        R_MEMORY_UPDATE,
    ),
];
