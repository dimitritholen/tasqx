//! Memory docs that come from files: `memory.import` and `memory.refresh`.

use super::{f, n, o, FieldDoc, MethodShape};

/// `memory.import`'s result.
pub const R_MEMORY_IMPORT: &[FieldDoc] = &[
    f("imported", "integer", "How many docs the batch carried, unchanged ones included."),
    f(
        "replaced",
        "integer",
        "How many of those replaced a doc with the same `source`, in place, because its title, body or named project differed.",
    ),
    f(
        "unchanged",
        "integer",
        "How many matched a stored doc's title and body exactly and were left alone: no new `rev`, no event, not in `replaced_docs` (#86).",
    ),
    f("docs", "array", "One row per document in the batch."),
    f(
        "replaced_docs",
        "array",
        "One row per existing doc the batch replaced in place, naming the title it had before — always present, empty when nothing was replaced (#972).",
    ),
    o(
        "aliases_skipped",
        "array",
        "Only when the call gave a `path`: the links in the folder that lead to a file already in the batch, and so are no doc of their own. One `{source, via}` per file, with the links in `via`; empty when there were none (D357).",
    ),
];

/// One doc an import batch replaced in place (#972).
pub const REPLACED_DOC_ROW: &[FieldDoc] = &[
    f("id", "string", "The replaced doc's id, which it keeps."),
    f("source", "string", "The source it is keyed on."),
    f(
        "previous_title",
        "string",
        "The title it had before this import replaced it.",
    ),
];

/// One document of an import batch, and whether it replaced one in place.
pub const IMPORTED_DOC_ROW: &[FieldDoc] = &[
    f("id", "string", "The doc's id — the one it already had when it was replaced in place."),
    f("title", "string", "Its title."),
    n("source", "string", "The source it was keyed on."),
    n("project", "string", "The batch's `project`, echoed per doc — null when the import named none (#657)."),
    f("replaced", "boolean", "Whether this row replaced an existing doc rather than creating one (D143)."),
    f("unchanged", "boolean", "Whether this row matched the stored doc exactly and was left alone, `_rev` as it was (#86)."),
    f("_rev", "integer", "The row's revision counter, bumped by every write. Send it back as `expected_rev` to make a change conditional."),
];

/// `memory.refresh`'s result (#789).
pub const R_MEMORY_REFRESH: &[FieldDoc] = &[
    f(
        "checked",
        "integer",
        "How many docs named an origin file and were examined. `refreshed`, `missing`, `failed` and `unchanged` account for all of them.",
    ),
    f(
        "refreshed",
        "array",
        "The docs whose file had changed and were re-read from it.",
    ),
    f(
        "missing",
        "array",
        "The docs whose file could not be read — gone, renamed, or on a volume that is not mounted. Reported, never removed.",
    ),
    f(
        "failed",
        "array",
        "Always present. The docs that did not get the text of their file: it has none, as an editor or a sync tool can leave it for a moment (D357), or the doc changed while the files were read, and what is stored is newer (D370). They keep the title and body they have.",
    ),
    f(
        "unchanged",
        "integer",
        "How many docs still matched their file, byte for byte. Their content was not rewritten; a doc whose legacy source was re-keyed is still counted here and does bump its `rev`, and is listed under `rekeyed` (D257).",
    ),
    f(
        "rekeyed",
        "array",
        "Always present. Docs whose legacy source (a strict path-suffix of the key the file gets now, `README.md` for `repo/README.md`) was re-keyed to the D203 key, `{id, from, to}`, whether or not the file changed. Bumps `rev`; `dry_run` reports without writing (D257).",
    ),
    f(
        "rekey_blocked",
        "array",
        "Always present. Docs that would have been re-keyed but whose new key another doc already holds, `{id, from, to, held_by}`. Left as they were (D257).",
    ),
];

/// One doc a refresh re-read from its file.
pub const REFRESHED_DOC_ROW: &[FieldDoc] = &[
    f(
        "id",
        "string",
        "The doc's id, unchanged — a refresh replaces the text in place.",
    ),
    n(
        "source",
        "string",
        "The source it is keyed on, or null for a doc that has an origin file and no source.",
    ),
];

/// One doc whose origin file a refresh could not read.
pub const MISSING_DOC_ROW: &[FieldDoc] = &[
    f(
        "id",
        "string",
        "The doc, still stored with the text it already had.",
    ),
    n("source", "string", "The source it is keyed on, or null."),
    f(
        "origin_path",
        "string",
        "The file that could not be read, as the import recorded it (D180).",
    ),
];

/// One doc whose origin file a refresh read and did not take.
pub const FAILED_DOC_ROW: &[FieldDoc] = &[
    f(
        "id",
        "string",
        "The doc, still stored with the text it already had.",
    ),
    n("source", "string", "The source it is keyed on, or null."),
    f(
        "origin_path",
        "string",
        "The file, as the import recorded it (D180).",
    ),
    f(
        "reason",
        "string",
        "Why its text was not taken, in words: `it has no text`, or `the document changed while the files were read`.",
    ),
];

/// The shape of each method documented here.
pub(super) const SHAPES: &[MethodShape] = &[
    (
        "memory.import",
        &[
            ("result", R_MEMORY_IMPORT),
            ("result.docs[]", IMPORTED_DOC_ROW),
            ("result.replaced_docs[]", REPLACED_DOC_ROW),
        ],
    ),
    (
        "memory.refresh",
        &[
            ("result", R_MEMORY_REFRESH),
            ("result.refreshed[]", REFRESHED_DOC_ROW),
            ("result.missing[]", MISSING_DOC_ROW),
            ("result.failed[]", FAILED_DOC_ROW),
        ],
    ),
];
