//! Settings, memory and notes.

use super::super::record::{ex, ex_norun};
use super::super::{CmdDoc, Topic};

pub(super) const SETTINGS: &[CmdDoc] = &[
    CmdDoc {
        verb: "config",
        aliases: &[],
        method: "— (registry + core.capabilities)",
        summary: "Read and change tasqx settings.",
        usage: "tasqx config <list|get <key>|describe <key>|set <key> <value>|unset <key>|path|store|edit>",
        examples: &[
            ex("tasqx config list"),
            ex("tasqx config get theme.name"),
            ex("tasqx config describe daemon.idle_timeout"),
            ex("tasqx config path"),
            ex("tasqx config store"),
            ex_norun("tasqx config set theme.name gruvbox", "writes config.toml, preserving your comments"),
            ex_norun("tasqx config edit", "full-screen editor; arrow through themes and watch them apply"),
        ],
        notes: &[
            "`describe` prints a setting's meaning, unit and default — for `daemon.idle_timeout` the number `get`/`list` show is minutes, and the unit is otherwise only visible in the daemon's own startup banner.",
            "`store` answers which store you are actually writing to, and why: through a daemon (whose store `$TASQX_DB`, when set, names too), in-process, or in-process because `$TASQX_DB` names a different store than the daemon on the default socket serves (D204).",
            "`list` shows both homes. Most settings live in `config.toml`; `default_project` lives in the store and is set with `tasqx use` (D21).",
            "Resolution order is `--flag`, then `$TASQX_*`, then `config.toml`, then the built-in default (D9). The SOURCE column names the layer that won.",
            "`edit` opens an interactive screen: up/down to move, enter to toggle a switch or open a theme picker, esc to leave. Moving through the theme list repaints the screen in that theme before anything is written.",
            "`edit` needs a real terminal. Piped or redirected it refuses and exits 2 rather than writing escape codes into your pipe — scripts should use `set`/`unset` (D26).",
            "`tokens.enabled` allows the daemon to attribute AI token usage from local tool transcripts; `otlp.enabled` (+ `otlp.port`) runs a local OTLP/HTTP receiver instead — see `tasqx manual reports` and `tasqx manual daemon`. Both require a running daemon; self-reported counts (`token.add`) work with both off.",
        ],
        see_also: &["use", "theme", "manual"],
        topic: Topic::GettingStarted,
    },
    CmdDoc {
        verb: "memory",
        aliases: &[],
        // `memory.import` is named in full, and as its own ` + ` part rather
        // than a seventh suffix, for two reasons: the verb reaches it and
        // nothing else does — the omission printed "no CLI verb reaches this
        // method" on the API reference under the one method whose documented
        // use is a command line (#647) — and a seventh suffix makes the
        // slash-joined token unbreakable past a 40-column manual page.
        method: "memory.search + get/add/remove/list/update + memory.import + memory.refresh",
        summary: "Store and search knowledge: docs, patterns, and your task annotations (D41).",
        usage: "tasqx memory <add <title> <body> [--source s] [--project p] [--standing]|search <words…> [--limit n] [--scope s] [--mode m] [--min-similarity n] [--source-prefix p] [--raw]|list [--limit n] [--offset n] [--project p] [--standing] [--include-unscoped] [--unscoped-only]|show <id>|update <id> [--title t] [--body b] [--source s] [--project p|--no-project] [--standing true|false] [--expected-rev n]|rm <id>|import <path> [--project p]|import --refresh|verify [<id>] [--project p]>",
        examples: &[
            ex("tasqx memory add \"Deploy runbook\" \"deploys go through the blue-green pipeline\""),
            ex("tasqx memory search blue-green"),
            ex_norun(
                "tasqx memory search D41 --mode lexical",
                "exact words only; an id with no word of three letters is always matched this way",
            ),
            ex_norun(
                "tasqx memory search 'pipel*' --raw",
                "FTS5 operator syntax: prefix search, AND/OR, column filters",
            ),
            ex_norun("tasqx memory list", "browse without a query, newest first"),
            ex_norun(
                "tasqx memory import docs/adr",
                "one doc per .md file; title from the first # heading",
            ),
            ex_norun(
                "tasqx memory import docs/adr --project ledger",
                "scopes every doc in the batch; a re-import naming a different project moves it (#657)",
            ),
            ex_norun(
                "tasqx memory import --refresh",
                "re-reads every imported doc whose file changed; takes no path",
            ),
            ex_norun(
                "tasqx memory verify",
                "flags docs citing files or functions gone from this checkout (D235)",
            ),
            ex_norun(
                "tasqx memory update 019f8422-7b3e-7c41-a2d9-6f1b0e5c8a12 --body \"corrected text\"",
                "in-place correction; add/remove leave the stale doc searchable or lose it for good",
            ),
            ex_norun(
                "tasqx memory rm 019f8422-7b3e-7c41-a2d9-6f1b0e5c8a12",
                "by the id search printed",
            ),
        ],
        notes: &[
            "A hit is two lines: the title, where it came from and the handle that opens it, then the words that matched — or, for a hit found by meaning alone, `≈` and its similarity before its closest passage. The handle is a doc's id, which `tasqx memory show <id>` reads, or `annotation on #N`, which `tasqx show N` opens — `memory show` refuses an annotation's id and names the task instead (exit 4).",
            "Search covers your imported docs AND task annotations, by meaning and by words (D196): an embedding model built into the binary finds a note that says the same thing in other words, and full-text search (bm25, with stemming: \"reviewing\" matches \"review\") finds the words themselves. --mode lexical is words only, --mode semantic meaning only; --min-similarity (0 to 1, default 0.30) is how close a match by meaning must be. Plain words are matched as phrases (hyphens and dots are safe); pass --raw for FTS5 operator syntax, which is words only. --source-prefix keeps only docs whose source starts with it, literally (D240). The response's total/has_more say what --limit left out.",
            "list browses every doc without a query — the enumeration search can't do without one — newest-modified first, paged the same way as `tasqx list`.",
            "update replaces title/body/source/project in place, guarded by the same optimistic-concurrency rev `tasqx modify` uses. rm is permanent; update is the correction path that keeps the id and doesn't pollute search with a stale duplicate.",
            "Import is one transaction: a bad file imports nothing, and re-importing a directory replaces docs from the same source instead of duplicating them. --project scopes the whole batch; omitted, an existing doc keeps whatever scope it already had (like --standing), a new one stays global, and naming a different project on a re-import moves the doc's scope there.",
            "`import --refresh` takes no path: it re-reads every doc that recorded an origin file (D180) whose file has changed since, keeping each doc's id, scope and standing flag and bumping its rev; a file that only got a newer timestamp counts as unchanged, because the bytes are compared. A doc whose file can no longer be read is named and kept, never deleted — the file may be on another machine or an unmounted volume — and the command still exits 0.",
            "A file's stored source is the git toplevel's directory name followed by its path inside that repo (clouter/README.md; a worktree uses its main checkout's name), or, outside a git work tree, the current directory's name followed by the path under it — so docs/, ./docs/ and its absolute path are one document per file from any starting directory, and on any machine whose checkout has the same directory name (independent clones under one name share keys and conflict; differently named checkouts get distinct keys), and two repos' README.md are two documents (D179, D203); an older spelling already in memory is named in a note rather than removed.",
            "Every doc a re-import replaced is named under the summary line, with the title it had. A doc whose recorded file still exists and is not the file being imported — two clones under one directory name — is not replaced: the whole import is refused with conflict (exit 5) naming it (D203).",
            "An MCP agent reaches the same store: tasqx_search_memory works even read-only, so agents can consult knowledge while executing tasks.",
            "A standing doc (`--standing`) is a ruling meant for every session of its scope — a correction given once, sent to MCP clients at session start — and `list --standing` shows them; more than 15 in one scope earns a hint to merge or retract (D156).",
        ],
        see_also: &["annotate", "mcp", "api"],
        topic: Topic::Automation,
    },
    CmdDoc {
        verb: "note",
        aliases: &[],
        method: "note.add + get/update/remove/promote",
        summary: "Jot down a quick note — an idea, a URL to read later — outside the backlog.",
        usage: "tasqx note <text…> [--project p] | tasqx note <id> [edit <text…>|archive|unarchive|rm|promote <task|memory> [--title t]]",
        examples: &[
            ex("tasqx note try the new tracing exporter"),
            ex_norun(
                "tasqx note https://example.com/blog/sqlite-tips --project infra",
                "a link to read later, filed under a project",
            ),
            ex_norun("tasqx note 3", "print note 3 whole"),
            ex_norun("tasqx note 3 edit try the OTLP exporter instead", "replace its text"),
            ex_norun("tasqx note 3 archive", "out of `tasqx notes`, kept under --archived"),
            ex_norun(
                "tasqx note 3 promote task --title \"Evaluate the OTLP exporter\"",
                "file it as a task; the note is archived",
            ),
            ex_norun("tasqx note 3 promote memory", "file it as a memory doc instead"),
            ex_norun("tasqx note 3 rm", "delete it for good"),
            ex_norun(
                "tasqx note -- -5 degrees tonight",
                "after --, a number or a leading dash is text",
            ),
        ],
        notes: &[
            "A note is not a task: it has no urgency, stays out of `@working`, `next` and the reports, and `memory search` never sees it. Notes have their own numbers, so note 3 and task 3 are different things.",
            "The text is stored verbatim, words joined by spaces; quote it to keep a shell from reading `#`, `*` or `?`. No `project:` sugar: a note's words are its own, so --project files it.",
            "The id comes first and the subverb after it, as on every task verb. Any other first word is text, so `tasqx note edit the readme` notes \"edit the readme\"; a subverb alone or followed by a number (`tasqx note archive 7`) is refused (exit 2) with the right spelling. A number followed by text is refused (exit 2): `tasqx note 42 \"…\"` once annotated task 42, and that is `tasqx annotate 42 \"…\"` now. After `--` every word is text: `tasqx note -- 7` notes \"7\". A flag the subverb does not take is a usage error (exit 2), wherever it stands.",
            "`promote task` files a task in the note's project (else your default), titled --title or the note's first line, the whole note as its first annotation when the title does not say all of it; `promote memory` files a memory doc. Either way the note is archived with a pointer to what it became, in one transaction. Promotion is final: a promoted note cannot be promoted again or unarchived.",
            "`rm` is permanent and `tasqx undo` does not cover notes; `archive` is the way to put one out of sight.",
        ],
        see_also: &["notes", "add", "memory", "annotate"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "notes",
        aliases: &[],
        method: "note.list",
        summary: "List your notes, newest first.",
        usage: "tasqx notes [--links] [--archived|--all] [--search <text>] [--project p]",
        examples: &[
            ex("tasqx notes"),
            ex("tasqx notes --links"),
            ex_norun("tasqx notes --search exporter --all", "a substring, ignoring case, in open and archived notes"),
        ],
        notes: &[
            "One line per note: its number, its first line, a link mark (`↗`, `L` without Unicode) when it holds an http:// or https:// link, its project and the day it was added. A note that is only a link is never cut, so it stays copyable; its row runs past the terminal instead.",
            "Open notes by default; --archived shows the archived ones (promoted notes among them), --all both. --search is a plain substring, not a ranked search.",
            "`tasqx note <id>` prints one note whole.",
            "On a terminal it opens a full-screen browser over the same notes instead, and the flags set where it opens; piped, or with --json, it prints the table. `j`/`k` move, `g`/`G` jump to the ends, `/` searches the text, `enter` reads a note whole (a link is shown whole, never opened), `esc` clears the search or leaves, `q` leaves. `a` archives or unarchives the note under the cursor, `t` and `m` promote it to a task or a memory doc, `x` removes it after a y/n, `l` keeps only the notes holding a link. Every write carries the revision the screen read, so a note changed elsewhere is a conflict on the screen, not a lost write. The dashboard's `N` opens the same browser.",
        ],
        see_also: &["note", "memory"],
        topic: Topic::Capturing,
    },
];
