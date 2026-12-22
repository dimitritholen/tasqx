//! Parameters of the memory docs that come from files.

use super::ParamDoc;

pub(super) const MEMORY_FILES: &[ParamDoc] = &[
    (
        "memory.import",
        "docs",
        "array of object",
        "",
        "Required unless <code>path</code> is given. The documents to store, each <code>{title, body, source?}</code>. One transaction: same <code>source</code> replaces in place, keeping the doc's id and creation date (D143); a batch naming one <code>source</code> twice is refused whole (D174). A doc may also carry <code>origin_path</code> (the absolute path of the file it was read from), <code>origin_mtime</code> (that file's modification time in unix seconds) and <code>origin_size</code> (its size in bytes) — all optional, stored as given and overwritten on every re-import, never used as identity (D180). A replace whose stored doc recorded a different <code>origin_path</code> that still exists is refused whole with <code>conflict</code>, naming the doc and both files (D203); every doc a replace did overwrite is named under <code>replaced_docs</code>. A doc whose title and body already match the stored one is left alone (no new <code>rev</code>, no event) and counted under <code>unchanged</code> (#86).",
    ),
    (
        "memory.import",
        "path",
        "string",
        "",
        "In place of <code>docs</code>: the absolute path of a folder, or of one <code>.md</code> file, on the computer tasqx runs on. tasqx reads the files itself, by the rules of <code>tasqx memory import</code>: the <code>.md</code> files directly in the folder, with the source and origin of each filled in. A file outside a git repository is keyed on its whole path; when no doc has a file's key and exactly one was imported from that same file, that doc is the one updated, and it keeps its <code>source</code>. At most 2,000 files and 64 MiB; reading stops at a limit and the folder is refused. When a file cannot be imported nothing is, and <code>error.data.failed</code> lists each as <code>{path, reason}</code>. Give <code>docs</code> or <code>path</code>, not both. No MCP tool and no board call takes it (D357).",
    ),
    (
        "memory.import",
        "project",
        "string",
        "",
        "Scopes every doc in the batch (#657) — one value for the whole import, not per-doc. Omitted, a new doc lands global and an existing one (a re-import) keeps whatever scope it already had, like <code>standing</code>; named, it MOVES an existing doc's scope on re-import.",
    ),
    (
        "memory.refresh",
        "id",
        "string",
        "",
        "Refresh this one doc and look at no other (D357). A doc that was not imported from a file is a <code>bad_request</code>.",
    ),
    (
        "memory.refresh",
        "dry_run",
        "boolean",
        "false",
        "Check every doc and report, without writing anything. The same answer the real sweep would give — which docs would be re-read, which files are gone — so it can be looked at before a store full of documents is rewritten.",
    ),
];
