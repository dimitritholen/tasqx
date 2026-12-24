//! The API, the daemon and its screens, MCP, the guides and setup.

use super::super::record::{ex, ex_norun, exn};
use super::super::{CmdDoc, Topic};

pub(super) const INTEGRATION: &[CmdDoc] = &[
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
            "--socket is refused here rather than honoured: `api` runs against an in-process engine, never a daemon. --theme is likewise never read — there is nothing here to render.",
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
        notes: &["Long-lived single-writer; one-shot commands auto-route through it. Ctrl-C stops it cleanly.",
                 "Nothing starts it for you. While it runs it also delivers reminders and, with `sync.automatic` on, runs `tasqx sync` by itself."],
        see_also: &["watch", "api", "sync"],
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
            "Sixteen tools, grouped by effect: reads never share a tool with writes, and every permanent delete is `tasqx_remove`. `--tools core` lists only the ten a work session uses; `--legacy-tools` also lists the one-verb tools of earlier releases, each description naming its replacement. Every tool, alias or not, answers either way.",
            "`instructions` prints the handshake string for the current directory: what `initialize` sends, plus under `--scope write` the freshness line only the `session` prompt carries. Then one line: rulings, shown, with gist, omitted, and bytes against the cap. `--json` gives instructions, project, inference, shown, gist, omitted, bytes and cap. Under `--scope write` it reports the freshness line from a dry sweep (\"would be refreshed\"), refreshing no docs and changing no data (opening the store migrates it, like any tasqx command); the docs are shown as stored, before that pending refresh, so a changed imported ruling can differ from what the `session` prompt shows once the session's sweep has run.",
            "`instructions` reads through a running daemon like every other read; `serve` never does, and refuses --socket.",
            "`selftest` starts this binary's own server on a temporary store, lists its tools and works one task through it: add, next, brief, start, annotate, complete. It compares the listing with the published or tested rules of each client. It checks which schema keywords are used, not their values. It starts no AI client, uses no network, and never touches your store, config or daemon. `unknown` means no source says how the client behaves; it is not a pass and not a failure. Exit 1 when a client would reject a tool, the loop fails, or the instructions lack what the loop needs. `--json` adds every rule's source and date.",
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
            "Six lines: the author, two links, the build this binary was made from, the store it would open, and `times`: the time zone of this computer, which every time you type or read here is in. It is UTC when the computer is, or when it does not say its zone; set `TZ` for another one. The build is the string `tasqx --version` prints — the crate version plus the commit — and reads `unknown` on a build from a source tarball, which has no git to ask.",
            "It opens no store and no network. The store line is the path a command WOULD open, resolved without creating anything, so asking where things live never authors a data directory.",
            "A credits screen is not data, so there is no API method and `--json` is declined with a note.",
            "`--notices` prints the third-party notices instead: the attribution and licence texts of the embedding model memory search uses, which is compiled into the binary. It is the `NOTICE` file the release archives carry, so an install that kept only the binary still has it.",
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
            "Two items per tool: `mcp` registers `tasqx mcp serve --scope write` at user level by running the tool's own `mcp add`; `tasqx-workflow` is a skill written to `~/.claude/skills`, `~/.codex/skills` or `~/.gemini/skills` (`<name>/SKILL.md`) from a copy compiled into this binary, so it matches the tasqx you run. Claude Code also gets the `retro` skill, which relies on Claude Code's own subagents and is not installed for Codex or Gemini.",
            "Each tool is offered only when `claude`, `codex` or `gemini` is on PATH; with none, a hint says how to install one. Their items are named `codex:mcp`, `gemini:tasqx-workflow` and so on for --only; Claude's stay bare (`mcp`, `retro`).",
            "A skill that exists and is not byte-equal to the bundled copy reads `differs` — an older copy and your own edit look the same — and is kept unless you pass --force or tick it on the screen. So is an MCP registration that runs anything else, such as the read-only `tasqx mcp serve`; replacing it runs `claude mcp remove` first.",
            "It never writes a tool's config file itself (`~/.claude.json`, `~/.codex/config.toml`, `~/.gemini/settings.json`). Piped, with no flags, it prints the list and exits 0.",
            "With --home DIR, setup and the tools it runs write user config under DIR only, past any `CLAUDE_CONFIG_DIR`, `CODEX_HOME` or `GEMINI_CLI_HOME` you have set. Links inside DIR are followed, so a linked file is written where it points. Reads are not confined: a tool can still read its system-wide settings.",
            crate::setup::RIPWIRE_INSTALL_HINT,
        ],
        see_also: &["mcp"],
        topic: Topic::Automation,
    },
];
