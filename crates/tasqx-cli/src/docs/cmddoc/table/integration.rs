//! Tokens, export and import, sync, the API, the daemon and its screens, MCP, the guides and setup.

use super::super::record::{ex, ex_norun, ex_norun_plain, exn};
use super::super::{CmdDoc, Topic};

pub(super) const INTEGRATION: &[CmdDoc] = &[
    CmdDoc {
        verb: "tokens",
        aliases: &[],
        method: "tokens.recompute + token.add",
        summary: "Record token spend after the fact, or repair stored attribution (D50, D167).",
        usage: "tasqx tokens recompute [--apply] | tasqx tokens add <ref> [--total N] [--in N] \
                [--out N] [--cache-read N] [--cache-creation N] [--tool TOOL] [--model MODEL]",
        examples: &[
            ex_norun(
                "tasqx tokens add 602 --total 37898",
                "a count that arrived after completion, as one unsplit number",
            ),
            ex_norun(
                "tasqx tokens add 602 --in 18400 --out 2600 --tool claude-code",
                "the same, split",
            ),
            ex("tasqx tokens recompute"),
            ex_norun(
                "tasqx tokens recompute --apply",
                "write the repair, after reviewing the dry-run delta",
            ),
        ],
        notes: &[
            "`add` records a self-report at confidence `medium` — what `done`'s token flags record, for a count that arrives later (D167). `--total` is one unsplit number, kept apart from the four buckets and counted in full by a budget; give it alone or give the split flags, never both.",
            "A bare `tasqx tokens recompute` prints the per-task delta and writes NOTHING; `--apply` is the explicit opt-in for the one verb in the API built to delete measurement rows.",
            "The pass runs two phases: rewrite D50-refusal rows (`source=log-parse` only, self-report/OTLP never touched), and downgrade confidence to `low` for any task whose transcript is gone; then locate the transcript of every done Claude Code task with no measured (log-parse or OTLP) row and append a HIGH measurement if found. Tasks it cannot measure — no transcript found, or every sample contested — are reported as `skipped`.",
            "Stop any daemon on the store before `--apply`: the verb parses transcripts and runs in-process only (a daemon refuses it over the socket), and applying beside a live daemon is two writers — convergence on rerun is the safety net, not a license.",
        ],
        see_also: &["report", "done", "api"],
        topic: Topic::Automation,
    },
    CmdDoc {
        verb: "export",
        aliases: &[],
        method: "store.export",
        summary: "Dump tasks as canonical JSON.",
        usage: "tasqx export [filter…] [--include-unscoped] [--out PATH]",
        examples: &[
            ex("tasqx export"),
            ex("tasqx export project:work"),
            ex_norun("tasqx export --out backup.json", "to a file, replaced whole"),
        ],
        notes: &["Canonical JSON; a filtered export trims edges leaving the set and reports `dropped_dependencies` (D12).",
                 "The document carries `projects` and `default_project` too, so a restore gives back the store and not only its tasks (D37).",
                 "A filter narrows `projects`/`docs`/`links`/`events` to what the exported tasks need — an unfiltered export still carries all of them; `--include-unscoped` widens a filtered one back to docs with no project (D171).",
                 "The document carries the graph's explicit links too, so a restore gives back the edges and not only the nodes; a filtered export keeps a link only when BOTH its ends are in it, and counts the rest as `dropped_links` (D181).",
                 "What a round trip leaves out is counted, never silent: `--out` names `removed_annotations` (a removed note's tombstone; its removal event travels), `skipped_events` (the bookkeeping a past import wrote about itself) and `dropped_events`, which on an unfiltered export is a removed doc's history before its removal (D197). The first two stay out of the document, which would otherwise change on every import. A restore's own bookkeeping comes back as `events_logged`, and exporting the restored store gives the same document (D207)."],
        see_also: &["import", "api"],
        topic: Topic::JsonApi,
    },
    CmdDoc {
        verb: "import",
        aliases: &[],
        method: "store.import",
        summary: "Load tasks from a JSON file or stdin.",
        usage: "tasqx import <file|-> [--dry-run] [--merge]",
        examples: &[
            ex_norun("tasqx import backup.json", "from a file"),
            ex_norun("tasqx export | tasqx import -", "from stdin"),
            ex_norun("tasqx import backup.json --dry-run", "preview it first"),
            ex_norun("tasqx import other-machine.json --merge", "fold in another store"),
        ],
        notes: &["A task whose number a DIFFERENT task here already holds keeps its id and takes the next free one; every move is printed and reported as `renumbered` (D177). A task this store already holds keeps the number it has here.",
                 "A memory doc whose `source` a DIFFERENT doc here already holds merges onto that doc rather than being refused: the stored id is kept, the later `modified` wins the text, and every merge is printed and reported as `docs_merged` (D183).",
                 "Links are restored after everything they point at, counted in `links_imported`; a link naming an end neither the document nor this store holds refuses the whole import by name (D181).",
                 "`--dry-run` runs the whole import against this store and rolls it back: every renumbering, merge and refusal prints exactly as a real import would, and the run ends with `nothing was written` (D184).",
                 "`--merge` folds a second live store in rather than restoring over this one: a task this store already holds keeps its own annotations, checks, tags and edges and takes the payload's beside them, its `_rev` guard is skipped, and each of its fields follows the side whose event last wrote it, while tracked time from both sides adds up — one line per task names the fields that differed and where each came from, reported as `merged` (D185, D189). Without it the payload replaces a known task's child rows wholesale, which is what a restore wants.",
                 "A project this store already knows keeps its own non-empty description over the payload's — a project carries no `modified` stamp, so there is no later-wins call to make — reported as `project_description_conflicts` (D190). `archived` is still taken from the payload either way.",
                 "Two stores that both completed one recurring task each spawned its next occurrence. With or without `--merge`, two tasks sharing their predecessor and dates fold into the older: it takes the other's notes, checks, tags and edges, the status of whichever copy changed it last and the tracked time of both copies' histories, and the fold is printed and reported as `deduplicated` (D191)."],
        see_also: &["export", "api"],
        topic: Topic::JsonApi,
    },
    CmdDoc {
        verb: "sync",
        aliases: &[],
        method: "store.import + store.export",
        summary: "Sync this store with its remote: pull, merge, push.",
        usage: "tasqx sync [--status] | tasqx sync setup <connector> [--set KEY=VALUE]...",
        examples: &[
            ex_norun(
                "tasqx sync setup dir --set path=/mnt/share/tasqx",
                "a shared folder as the remote",
            ),
            ex_norun("tasqx sync setup r2", "a Cloudflare R2 bucket; asks for each setting"),
            ex_norun_plain("tasqx sync"),
            ex_norun_plain("tasqx sync --status"),
        ],
        notes: &["One remote per store. The remote is a connector, `tasqx-remote-<name>` on PATH (D198); `sync setup` asks it what it needs, hands it your answers, and once it accepts them records its name in `<store>.sync.json` beside the store — never in config.toml, so two stores can sync to two remotes. The connector keeps its own settings and secrets; tasqx keeps none (D201).",
                 "A secret field is never taken from `--set`, which shell history and `ps` would keep: answer it at the prompt, which does not echo, or put it in `TASQX_SYNC_<KEY>` (the key upper-cased, e.g. `TASQX_SYNC_SECRET_ACCESS_KEY`), read once and never stored.",
                 "Every snapshot is encrypted before the connector sees it (XChaCha20-Poly1305 under an Argon2id key, D202), so a folder or a bucket only ever holds ciphertext. `sync setup` asks for the passphrase twice at a prompt that does not echo, or reads `TASQX_SYNC_PASSPHRASE`; never `--set`. Every machine syncing with the remote needs the same one. It is kept in `<store>.sync.key` beside the store, readable by you alone, and `sync --status` says whether one is set. A snapshot that is not encrypted, or will not open with this passphrase, stops the sync before anything is merged.",
                 "`sync` pulls every snapshot the remote holds and merges each into this store exactly as `import --merge` does (D185, D189, D197), then pushes the result back. When another machine pushed in between, it starts over from the pull, three attempts at most; what it merged stays merged either way.",
                 "A task whose number a different task here already holds takes another one, as with `import` (D177), and `sync` names it: old number, title and new number. It prints ten at most, then how many more; `--json` holds them all, as `renumbered`. `sync --status` keeps the last renumbering and its day, and `sync --status --json` lists all of it (D349).",
                 "Nothing is pushed when the remote already holds exactly this store. The last version synced and when are kept in the same `<store>.sync.json`, written only once the remote holds this store.",
                 "Through a daemon the merge goes through the daemon, the store's one writer, and the sync state sits beside the daemon's store. The snapshot travels to it as a file path, not inline, so a store of any size syncs."],
        see_also: &["import", "export"],
        topic: Topic::JsonApi,
    },
    CmdDoc {
        verb: "api",
        aliases: &[],
        method: "(any)",
        summary: "One JSON envelope in on stdin → one out on stdout.",
        usage: "tasqx api   # one JSON envelope on stdin → one on stdout",
        examples: &[
            ex_norun("tasqx api <<< '{\"tasqx\":\"1\",\"id\":\"1\",\"method\":\"task.list\",\"params\":{}}'", "call any method"),
        ],
        notes: &[
            "The stdio one-shot transport; the envelope key is `\"tasqx\":\"1\"`.",
            "--socket is refused here rather than honoured (DESIGN.md D73): `api` runs against an in-process engine, never a daemon. --theme is likewise never read — there is nothing here to render.",
        ],
        see_also: &["mcp", "daemon", "export"],
        topic: Topic::JsonApi,
    },
    CmdDoc {
        verb: "daemon",
        aliases: &[],
        method: "(serves all)",
        summary: "Long-lived single-writer server.",
        usage: "tasqx daemon [--db PATH]",
        examples: &[ex_norun("tasqx daemon", "bind the socket/named pipe and serve")],
        notes: &["Long-lived single-writer; one-shot commands auto-route through it. Ctrl-C stops it cleanly."],
        see_also: &["watch", "api"],
        topic: Topic::Daemon,
    },
    CmdDoc {
        verb: "watch",
        aliases: &[],
        method: "task.list + push",
        summary: "Live-updating task view.",
        usage: "tasqx watch [filter…]",
        examples: &[ex_norun("tasqx watch project:work", "live view; needs a running daemon")],
        notes: &[],
        see_also: &["daemon", "list"],
        topic: Topic::Daemon,
    },
    CmdDoc {
        verb: "board",
        aliases: &[],
        method: "task.list + push + lifecycle verbs",
        summary: "Live kanban in your browser: drag a card to change the task.",
        usage: "tasqx board [--port PORT] [--no-open] [--scope read|write]",
        examples: &[
            ex_norun("tasqx board", "open the board; needs a running daemon"),
            ex_norun("tasqx board --scope read", "a wall screen: every change refused"),
        ],
        notes: &[
            "Serves one page on 127.0.0.1 only, behind a secret token and an Origin check, and repaints from the daemon's pushes. Single-user and local: behind a reverse proxy, authentication is the proxy's job.",
            "A drag sends the verb you would type (start, stop, done, reopen, cancel, or a priority, wait or scheduled change) with the card's revision. The card's panel edits checks, notes, due, estimate, wait, scheduled and dependencies the same way, so a task changed elsewhere since is refused rather than overwritten. Events record `board` as the actor. --scope read refuses every write server-side.",
            "`--port` or `board.port` fixes the port and keeps the token between runs, so a bookmark survives; otherwise a free port and a new token each run.",
        ],
        see_also: &["watch", "daemon"],
        topic: Topic::Daemon,
    },
    CmdDoc {
        verb: "mcp",
        aliases: &[],
        method: "memory.rulings + (subset)",
        summary: "Serve MCP over stdio with an operator-selected scope.",
        usage: "tasqx mcp serve [--scope read|write] [--tools full|core] [--legacy-tools] | tasqx mcp instructions [--scope read|write] | tasqx mcp selftest [--client claude|codex|gemini|cursor]",
        examples: &[
            ex_norun("tasqx mcp serve", "serve read-only over stdio JSON-RPC"),
            ex_norun("tasqx mcp serve --scope write", "serve with explicit write access"),
            ex_norun("tasqx mcp serve --scope write --tools core", "list only the ten work-session tools"),
            ex_norun("tasqx mcp instructions", "the handshake string the session prompt carries from here, with its counts"),
            ex_norun("tasqx mcp selftest", "smoke-test the server against what is known of each client"),
            ex_norun("tasqx mcp selftest --client codex", "the same for one client"),
        ],
        notes: &[
            "Scope configures the local process; it is not authentication. Omitted scope is read-only.",
            "Sixteen tools, grouped by effect (D291): reads never share a tool with writes, and every permanent delete is `tasqx_remove`. `--tools core` lists only the ten a work session uses; `--legacy-tools` also lists the one-verb tools of earlier releases, each description naming its replacement. Every tool, alias or not, answers either way.",
            "`instructions` prints the handshake string for the current directory: what `initialize` sends, plus under `--scope write` the freshness line only the `session` prompt carries (D314). Then one line: rulings, shown, with gist, omitted, and bytes against the cap. `--json` gives instructions, project, inference, shown, gist, omitted, bytes and cap. Under `--scope write` it reports the freshness line from a dry sweep (\"would be refreshed\"), refreshing no docs and changing no data (opening the store migrates it, like any tasqx command); the docs are shown as stored, before that pending refresh, so a changed imported ruling can differ from what the `session` prompt shows once the session's sweep has run.",
            "`instructions` reads through a running daemon like every other read; `serve` never does, and refuses --socket (D73, D332).",
            "`selftest` starts this binary's own server on a temporary store, lists its tools and works one task through it: add, next, brief, start, annotate, complete (D331). It compares the listing with the published or tested rules of each client. It checks which schema keywords are used, not their values. It starts no AI client, uses no network, and never touches your store, config or daemon. `unknown` means no source says how the client behaves; it is not a pass and not a failure. Exit 1 when a client would reject a tool, the loop fails, or the instructions lack what the loop needs. `--json` adds every rule's source and date.",
        ],
        see_also: &["api", "daemon", "setup"],
        topic: Topic::Automation,
    },
    CmdDoc {
        verb: "docs",
        aliases: &[],
        method: "— (no store)",
        summary: "Open the exhaustive browser guide (self-contained HTML).",
        usage: "tasqx docs [--out PATH | --no-open | --stdout] [--screen NAME]",
        examples: &[
            ex_norun("tasqx docs", "open the browser guide"),
            ex("tasqx docs --stdout"),
            exn("tasqx docs --screen list", "one captured screen, standalone"),
        ],
        notes: &[
            "The exhaustive browser guide (self-contained HTML). For a quick in-terminal guide, `tasqx manual`.",
            "`--screen NAME` writes ONE captured screen instead of the guide: a standalone page carrying the guide's terminal styling and nothing else, to `--out` or to stdout. It is the page `scripts/snap.sh` turns into a PNG, and an unknown name exits 2 listing every screen there is.",
        ],
        see_also: &["manual"],
        topic: Topic::GettingStarted,
    },
    CmdDoc {
        verb: "about",
        aliases: &[],
        method: "— (no store)",
        summary: "Who made tasqx, where to find it, and what build this is.",
        usage: "tasqx about [--notices]",
        examples: &[
            ex("tasqx about"),
            exn("tasqx about --notices", "the third-party licence texts"),
        ],
        notes: &[
            "Six lines: the author, two links, the build this binary was made from, the store it would open, and `times UTC` — every clock tasqx reads and prints is UTC, including one typed without an offset (D132). The build is the string `tasqx --version` prints — the crate version plus the commit — and reads `unknown` on a build from a source tarball, which has no git to ask.",
            "It opens no store and no network. The store line is the path a command WOULD open, resolved without creating anything, so asking where things live never authors a data directory.",
            "A credits screen is not data, so there is no API method and `--json` is declined with a note (D31's carve-out list, D127).",
            "`--notices` prints the third-party notices instead: the attribution and licence texts of the embedding model memory search uses, which is compiled into the binary (D196). It is the `NOTICE` file the release archives carry, so an install that kept only the binary still has it.",
        ],
        see_also: &["manual", "docs"],
        topic: Topic::GettingStarted,
    },
    CmdDoc {
        verb: "manual",
        aliases: &["man"],
        method: "— (no store)",
        summary: "Browse the complete guide in your terminal.",
        usage: "tasqx manual [<command|topic>]",
        examples: &[
            ex("tasqx manual"),
            ex("tasqx manual init"),
            ex("tasqx manual filters"),
        ],
        notes: &["No store, no network. `tasqx docs` is the fuller browser guide."],
        see_also: &["docs"],
        topic: Topic::GettingStarted,
    },
    CmdDoc {
        verb: "completions",
        aliases: &[],
        method: "— (no store)",
        summary: "Turn on Tab completion for your shell.",
        usage: "tasqx completions [<shell>]",
        examples: &[
            // Safe: printing reads nothing and writes nothing, so
            // `tests/help.rs` executes it for real. The redirect is NoRun —
            // that guard runs on the developer's own machine, and a Safe one
            // would append to their real `.bashrc` every time the suite ran.
            ex("tasqx completions bash"),
            ex_norun(
                "tasqx completions bash >> ~/.bashrc",
                "the printed line is one line for exactly this",
            ),
        ],
        notes: &[
            "tasqx never edits a startup file: add the printed line yourself. `tasqx manual completion` names the file for each shell.",
        ],
        see_also: &["manual", "docs"],
        // Its own topic rather than `GettingStarted`, because the prose a user
        // needs here does not fit in a verb's notes: five activation lines and
        // their files, a variable that is not the one every clap tutorial names, and the fact that a Tab press reads the
        // store. `tasqx manual completion` is where all of that lives.
        topic: Topic::Completion,
    },
    CmdDoc {
        verb: "setup",
        aliases: &[],
        method: "— (no store)",
        summary: "Install the Claude Code, Codex and Gemini integrations: the MCP server and the bundled skills.",
        usage: "tasqx setup [--list | --yes [--force]] [--only NAME]... [--home DIR]",
        examples: &[
            // Safe: `--list` only reads each tool's MCP config and skill files.
            // Every example that installs is NoRun — `tests/help.rs` runs the
            // Safe ones on the developer's own machine.
            exn("tasqx setup --list", "what is installed; writes nothing"),
            ex_norun(
                "tasqx setup",
                "a checklist: space ticks, enter installs what is ticked",
            ),
            ex_norun(
                "tasqx setup --yes",
                "installs everything not installed, and keeps a skill you edited",
            ),
            ex_norun(
                "tasqx setup --yes --force --only retro",
                "replaces the retro skill with the copy this build carries",
            ),
        ],
        notes: &[
            "Two items per tool: `mcp` registers `tasqx mcp serve --scope write` at user level by running the tool's own `mcp add`; `tasqx-workflow` is a skill written to `~/.claude/skills`, `~/.codex/skills` or `~/.gemini/skills` (`<name>/SKILL.md`) from a copy compiled into this binary, so it matches the tasqx you run (D159). Claude Code also gets the `retro` skill, which relies on Claude Code's own subagents and is not installed for Codex or Gemini (D310).",
            "Each tool is offered only when `claude`, `codex` or `gemini` is on PATH; with none, a hint says how to install one. Their items are named `codex:mcp`, `gemini:tasqx-workflow` and so on for --only; Claude's stay bare (`mcp`, `retro`).",
            "A skill that exists and is not byte-equal to the bundled copy reads `differs` — an older copy and your own edit look the same — and is kept unless you pass --force or tick it on the screen. So is an MCP registration that runs anything else, such as the read-only `tasqx mcp serve`; replacing it runs `claude mcp remove` first.",
            "It never writes a tool's config file itself (`~/.claude.json`, `~/.codex/config.toml`, `~/.gemini/settings.json`). Piped, with no flags, it prints the list and exits 0.",
            "With --home DIR, setup and the tools it runs write user config under DIR only, past any `CLAUDE_CONFIG_DIR`, `CODEX_HOME` or `GEMINI_CLI_HOME` you have set. Links inside DIR are followed, so a linked file is written where it points. Reads are not confined: a tool can still read its system-wide settings (D316).",
            crate::setup::RIPWIRE_INSTALL_HINT,
        ],
        see_also: &["mcp"],
        topic: Topic::Automation,
    },
];
