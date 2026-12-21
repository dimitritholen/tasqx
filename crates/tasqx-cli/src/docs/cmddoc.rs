//! The single source of command documentation (DESIGN spec 2026-07-17).
//!
//! One `CmdDoc` per CLI subcommand. Three surfaces render from it: clap's
//! `after_help` (both `-h` and `--help`), `tasqx manual`, and the HTML `docs`
//! verb table. The guards at the bottom assert it stays in lockstep with the
//! real clap surface, so an undocumented verb — or a broken example — fails the
//! build rather than shipping.

#[derive(Clone, Copy)]
pub enum RunKind {
    /// Idempotent / read-only. The integration guard executes it on a temp DB.
    Safe,
    /// Mutating, long-running, or illustrative. Structurally checked only.
    NoRun,
}

#[derive(Clone, Copy)]
pub struct Example {
    pub cmd: &'static str,
    pub note: Option<&'static str>,
    /// Whether the executable-examples guard runs this for real. It is read by
    /// `tests/help.rs`, which selects the `Safe` entries straight out of
    /// `COMMAND_REF`. It used to be `#[allow(dead_code)]` because that guard
    /// hand-copied its own list — and that copy had drifted to thirteen of the
    /// twenty-seven Safe examples before the crate grew a lib target the test
    /// could import.
    pub run: RunKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Topic {
    GettingStarted,
    Projects,
    Capturing,
    Dates,
    Filters,
    Screens,
    Reminders,
    Reports,
    Daemon,
    Automation,
    JsonApi,
    Completion,
}

impl Topic {
    pub const ALL: [Topic; 12] = [
        Topic::GettingStarted,
        Topic::Projects,
        Topic::Capturing,
        Topic::Dates,
        Topic::Filters,
        Topic::Screens,
        Topic::Reminders,
        Topic::Reports,
        Topic::Daemon,
        Topic::Automation,
        Topic::JsonApi,
        Topic::Completion,
    ];
    pub fn slug(&self) -> &'static str {
        match self {
            Topic::GettingStarted => "getting-started",
            Topic::Projects => "projects",
            Topic::Capturing => "capturing",
            Topic::Dates => "dates",
            Topic::Filters => "filters",
            Topic::Screens => "screens",
            Topic::Reminders => "reminders",
            Topic::Reports => "reports",
            Topic::Daemon => "daemon",
            Topic::Automation => "automation",
            Topic::JsonApi => "json-api",
            Topic::Completion => "completion",
        }
    }
    pub fn title(&self) -> &'static str {
        match self {
            Topic::GettingStarted => "Getting started",
            Topic::Projects => "Projects",
            Topic::Capturing => "Capturing tasks",
            Topic::Dates => "Dates & recurrence",
            Topic::Filters => "Filter grammar",
            Topic::Screens => "Screens & browsing",
            Topic::Reminders => "Reminders",
            Topic::Reports => "Reports & charts",
            Topic::Daemon => "Daemon & watch",
            Topic::Automation => "Automation (MCP & API)",
            Topic::JsonApi => "JSON API",
            Topic::Completion => "Shell completion",
        }
    }
}

pub struct CmdDoc {
    pub verb: &'static str,
    pub aliases: &'static [&'static str],
    pub method: &'static str,
    pub summary: &'static str,
    pub usage: &'static str,
    pub examples: &'static [Example],
    pub notes: &'static [&'static str],
    pub see_also: &'static [&'static str],
    pub topic: Topic,
}

// Ergonomic shorthands for the table below.
use RunKind::{NoRun, Safe};
const fn ex(cmd: &'static str) -> Example {
    Example {
        cmd,
        note: None,
        run: Safe,
    }
}
/// A `Safe` example with a note. Was `#[allow(dead_code)]` for as long as every
/// annotated example happened to be `NoRun`; `archive` is the first Safe one
/// that needs a note, so the allow is gone.
const fn exn(cmd: &'static str, note: &'static str) -> Example {
    Example {
        cmd,
        note: Some(note),
        run: Safe,
    }
}
const fn ex_norun(cmd: &'static str, note: &'static str) -> Example {
    Example {
        cmd,
        note: Some(note),
        run: NoRun,
    }
}
/// A `NoRun` example with no note. `ex_norun` requires one — there was no
/// plain `NoRun` shorthand, so four call sites that had nothing to say
/// passed `""` just to get the `NoRun` behavior, and `after_help` rendered
/// that empty note as a dangling `# ` (#229 item 14).
const fn ex_norun_plain(cmd: &'static str) -> Example {
    Example {
        cmd,
        note: None,
        run: NoRun,
    }
}

pub const COMMAND_REF: &[CmdDoc] = &[
    CmdDoc {
        verb: "init",
        aliases: &[],
        method: "project.create",
        summary: "Create a project — just a name, no folder.",
        usage: "tasqx init <name> [--desc <text>]",
        examples: &[
            ex("tasqx init keuken-verbouwen"),
            ex("tasqx init work --desc \"Day job\""),
            ex_norun("tasqx init home && tasqx use home", "claim then set default"),
        ],
        notes: &[
            "A project is just a name in the store — no folder is created.",
            "init claims the default project only if the store has none yet.",
        ],
        see_also: &["use", "add", "projects"],
        topic: Topic::Projects,
    },
    CmdDoc {
        verb: "add",
        aliases: &["a", "new"],
        method: "task.add",
        summary: "Capture a task — title plus inline sugar.",
        usage: "tasqx add <title…> [--project p] [--due d] [--scheduled s] [--wait w] [-p H|M|L] [-t tag]… [--repeat r] [--remind r] [-e est] [--budget-tokens n] [--triage] [--discovered-from id]",
        examples: &[
            ex("tasqx add Buy milk"),
            ex("tasqx add Ship it due:friday +api !high --project work"),
            ex("tasqx add Water plants repeat:\"every 3 days\""),
            ex_norun("tasqx add Call bank due:\"friday 9am\" --remind -30m", "reminder 30m before due"),
            ex_norun(
                "tasqx add Retry the flaky e2e test --triage --discovered-from 42",
                "a proposal, held out of @working until accepted (D238)",
            ),
        ],
        notes: &[
            "Inline sugar: `+tag`, `project:p` (or `proj:`), `!high`, `due:…`, `scheduled:…` (or `sched:`), `wait:…`, `repeat:…` (or `every:`/`recur:`), `remind:…`, `est:4h` (or `estimate:`).",
            "A bare add lands in the default project (`tasqx use` to change it).",
            "--triage files the task as a proposal: it stays out of `@working`, `next` and the urgency ranking until `tasqx accept` (D238). --discovered-from links it to the task it was found on. Tasks an agent adds over MCP land in triage when `mcp.add_status` is `triage`.",
            "Anywhere a command takes a `<ref>`, it accepts either the short id you see in the table (`1`) or the full UUID. Short ids are for your fingers; UUIDs are stable forever and are what `export` carries.",
        ],
        see_also: &["modify", "use", "list", "next"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "modify",
        aliases: &["mod", "m", "edit"],
        method: "task.modify",
        summary: "Change a task — set fields or --clear them.",
        usage: "tasqx modify <ref> [words/sugar…] [--project p] [--due d] [--scheduled s] [--wait w] [-p H|M|L] [-t tag]… [--repeat r] [--remind r] [-e est] [--tracked t] [--budget-tokens n] [--clear <field>]… [--expected-rev N] [--holder ID] [--force-claim]",
        examples: &[
            ex_norun("tasqx modify 42 due:friday !high est:4h", "set fields"),
            ex_norun("tasqx modify 42 --clear due --clear remind", "clear fields"),
            ex_norun("tasqx modify 42 repeat:\"every monday\"", "set a recurrence"),
        ],
        notes: &[
            "Setting is `due:friday`/`--due friday`; removal is only ever `--clear <field>` — there is no magic empty value.",
            "`--clear` covers the steering fields only. `modify 42 +api` adds a tag; taking one off is `tasqx untag 42 api`.",
            "`title` and `status` are absent from `--clear` on purpose: a task without a title is not a task, and lifecycle moves through `start`/`done`/`cancel` so their invariants hold. Naming a field in both a set and a `--clear` is a `bad_request`, not a precedence puzzle.",
            "`--expected-rev` fails with conflict (exit 5) if the task moved on.",
        ],
        see_also: &["add", "show", "why", "untag"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "list",
        aliases: &["ls", "l"],
        method: "task.list",
        summary: "List tasks matching a filter.",
        usage: "tasqx list [filter…] [--sort key]… [--limit N] [--offset N] [--fields f,…] [--holder ID]",
        examples: &[
            ex("tasqx list"),
            ex("tasqx list project:work status:pending +api"),
            ex("tasqx list due.before:friday"),
        ],
        notes: &[
            "Bare `tasqx` is `tasqx list` over the working set.",
            "A value containing a space is double-quoted, and the quotes must reach tasqx: `tasqx list 'project:\"Home Renovation\"'`. Nothing is guessed back together: a shell-stripped `project:Home Renovation` is the project `Home` plus a title word.",
            "A bare word matches the title, case-insensitively, and several must all appear: `tasqx list weekly review`. Quote a phrase to match it as one, `tasqx list '\"memory explorer\"'`, or spell it `title:review`. `status:any` (or `status:all`) lists every status, done and cancelled included.",
            "`--sort`, `--limit`, `--offset` and `--fields` map straight onto `task.list`'s own params (`core.capabilities` names all five) — `tasqx list --sort due --limit 20 --fields short_id,title,due`. An unknown sort key or field name is refused, naming the valid set.",
            "The piped table (no TTY) is a fixed 100 cells wide; on a terminal it sizes to `$COLUMNS` (clamped 40–160) or the terminal's own width, whichever it can read. Widen a truncated title with `COLUMNS=200 tasqx list` or narrow the row with `--fields`.",
        ],
        see_also: &["next", "report", "show"],
        topic: Topic::Filters,
    },
    CmdDoc {
        verb: "agenda",
        aliases: &["ag", "cal"],
        method: "task.list",
        summary: "What is coming up, when — `list` ordered by time.",
        usage: "tasqx agenda [filter…] [--days N]",
        examples: &[
            // `Safe`, and it runs against the same scratch store the `add`
            // examples above have already filled — including `add Ship it
            // due:friday`, so `safe_examples_all_exit_zero` renders a real day
            // group rather than an empty agenda.
            ex("tasqx agenda"),
            ex("tasqx agenda --days 3"),
            ex("tasqx agenda project:work"),
        ],
        notes: &[
            "A task is placed on the EARLIER of its `due` and `scheduled` — the first day it asks anything of you — and the WHEN column says which of the two that was.",
            "Overdue tasks are always shown, whatever `--days` says: a horizon is a question about the future.",
            "This view holds a row back for exactly two reasons, and both are COUNTED under the table rather than dropped in silence: no date at all, and past the horizon. Each count names the way to see them — the horizon line quotes the exact `--days` that reaches the furthest one, or, when the row is further out than the widest window `--days` accepts, says so and points at `tasqx list`.",
            "Done and cancelled tasks are left out unless your filter names a status, the same rule `report` applies to cancelled tasks (D24). `tasqx agenda status:done` shows them.",
            "Days are UTC days, because a date typed without a time is stored as midnight UTC; grouping by local time would file `--due 2026-08-05` under the 4th west of Greenwich.",
        ],
        see_also: &["list", "next", "add", "modify"],
        // Its own topic page is the one about `due`/`scheduled`, which is the
        // entire subject of this verb — and until now the only topic in the
        // manual with no command on it.
        topic: Topic::Dates,
    },
    CmdDoc {
        verb: "next",
        aliases: &[],
        method: "task.next",
        summary: "The one highest-urgency unblocked task.",
        usage: "tasqx next [filter…] [--card [--ascii]] [--holder ID]",
        examples: &[
            ex("tasqx next"),
            ex("tasqx next project:work"),
            ex("tasqx next --card"),
        ],
        notes: &[
            "The single highest-urgency unblocked task — the \"what now\" button.",
            "A filter narrows `@working` rather than replacing it: `tasqx next project:work` still skips blocked and backlog tasks in that project, unlike `tasqx list project:work` which shows every status once a filter is given.",
            "Tasks in an archived project are left out (D215) unless the filter names the project: `tasqx next project:old` reaches an archived `old`. `tasqx unarchive old` puts the whole project back.",
            "`--card` prints the picked task as a fixed 72-column box-drawn card meant to be \
             pasted into a document (a chat, a PR); `--ascii` draws its borders with `+ - |`. \
             The default screen is unchanged (D146).",
        ],
        see_also: &["list", "why", "start"],
        topic: Topic::GettingStarted,
    },
    CmdDoc {
        verb: "dashboard",
        aliases: &["dash"],
        method: "task.list + report.summary + project.list + event.list",
        summary: "Open the overview screen, or ask for its panels as data.",
        usage: "tasqx dashboard [--json] [--panels <LIST>]",
        examples: &[
            // `NoRun` for the screen, and `Safe` for the document — the split
            // is the point of this verb. The executable-examples guard runs a
            // Safe example with `Command::output()`, which gives it a piped
            // stdout; that is the exact situation the screen refuses and the
            // exact situation `--json` is built for.
            ex_norun("tasqx dashboard", "open the overview screen"),
            exn(
                "tasqx --json dashboard",
                "the same panels as one JSON document",
            ),
        ],
        notes: &[
            "The same screen a bare `tasqx` opens on a terminal. Spelling it explicitly works even when `dashboard.enabled` is off — that setting protects the meaning of the BARE invocation, and typing the verb is not a breaking change to anything.",
            "It needs a terminal of at least 56x14 on stdin AND stdout, and says which it got when it refuses. A bare `tasqx` in a window that small falls back to the working-set table instead, silently: whoever typed nothing did not ask for a dashboard.",
            "`--json` skips both of those checks, because it opens no screen. It is the only verb where `--json` decides whether the terminal gate applies, and it is what makes the panel data reachable from a script.",
            "`--panels tasks,burndown` narrows the `--json` document to those panels, on that one call — it does not touch `dashboard.panels` or the interactive screen. The task rows are row-capped per group with `total`/`truncated` alongside them, because the list tracks the store's size rather than the screen's (#152). The five panel names D80 retired — `now`, `next`, `due`, `blocked`, `recent` — still parse, and all mean `tasks`, which is where their rows went.",
            "Read-only, with two exceptions: `p` opens `pick`, the task browser, over the working set — or, from a PROJECTS row, over that project. Enter there reads a task and `s` starts it, which brings you back here; `q` or `esc` there comes back having started nothing. `N` opens the notes browser `tasqx notes` opens, where a note can be archived, promoted or removed; closing it comes back here. `q`, `esc` and ctrl-c close the dashboard.",
            "Every key (also behind `?` in the screen itself): `1-7` focus a panel; `s` cycles the list order between urgency, due and touched; `tab`/`S-tab` cycle panels; `j`/`k` move the cursor; `g`/`G` jump to the first/last row; `r` refreshes now; `R` toggles auto-refresh; `w` cycles the days the burndown and the pulse cover; `enter` opens the row under the cursor; `N` browses your notes; `l` leaves and prints the task list.",
        ],
        see_also: &["list", "pick", "agenda", "chart"],
        topic: Topic::GettingStarted,
    },
    CmdDoc {
        verb: "pick",
        aliases: &["p", "fzf"],
        method: "task.list + task.get + task.start",
        summary: "Browse tasks on a full-screen list: read one, search them, start one.",
        usage: "tasqx pick [filter…] [--holder ID]",
        examples: &[
            // `NoRun`, like `config edit`, and for the same reason rather than
            // out of caution: the executable-examples guard runs each Safe
            // example with `Command::output()`, which gives it a piped stdout —
            // the exact situation this verb refuses with exit 2. There is no
            // non-interactive spelling of it to run instead, because the whole
            // command IS the screen. What the refusal does on that path is
            // covered for real by `help.rs::pick_refuses_a_piped_stdout_with_a_
            // nonzero_exit`, which drives the binary and asserts the code.
            ex_norun("tasqx pick", "browse the working set, and start a task from it"),
            ex_norun("tasqx pick project:work +api", "narrow the candidates first"),
        ],
        notes: &[
            "Each row is the row `tasqx list` prints: the running and blocked rail, the priority and urgency gauge, the title, the project, the deadline as a calendar day and the tags. The header names the filter and what the set holds — overdue, due today, running, blocked — as `list`'s summary does.",
            "`j`/`k` or the arrows move, `g`/`G` jump to the ends. Enter opens the task's `tasqx show` card; there `j`/`k`/space/`b` scroll and `esc` or `q` goes back to the list. `s` starts the task under the cursor, from the list or from its card — the one key on this screen with a side effect, and the same single-active rule `tasqx start` follows. `q` leaves.",
            "`/` opens the search on the header line: a fuzzy SUBSEQUENCE match over id, title, project and tags, so `wac` finds `Write API conformance tests`, and a term found whole ranks above the same letters scattered. Whitespace splits it into terms that must all match. Every letter is a letter there; up/down or ctrl-p/ctrl-n move, ctrl-u clears, ctrl-w deletes a word, and Enter or `esc` goes back to the list with the filter kept. `esc` in the list clears the filter, and only then leaves.",
            "Leaving without starting a task exits 0: `pick` is a browser, and a browser you close is not a failed run — `tasqx pick && …`, a prompt indicator and any script that opens it to look all survive `q`. A filter that matches no task still exits 4, and so does an empty working set: that is a request `pick` could not serve, not a session you ended.",
            "It needs a real terminal on stdin AND stdout, so `tasqx pick | …` and `$(tasqx pick)` refuse with exit 2 rather than writing escape codes into your pipe (D26). Non-interactively, `tasqx next` answers the same question and `tasqx start <ref>` acts on it.",
        ],
        see_also: &["next", "list", "start", "agenda"],
        topic: Topic::GettingStarted,
    },
    CmdDoc {
        verb: "work",
        aliases: &[],
        method: "task.brief + task.claim + task.start + task.stop + task.release",
        summary: "Launch your agent CLI (claude or codex) bound to a task.",
        usage: "tasqx work [<ref>] [--agent claude|codex]",
        examples: &[
            // `NoRun`: each one starts a real agent on your terminal.
            ex_norun("tasqx work", "choose the task in the browser, the agent you use"),
            ex_norun("tasqx work 12 --agent claude", "work on #12 with Claude Code"),
        ],
        notes: &[
            "tasqx runs the official `claude` or `codex` found on your PATH, on this terminal, and waits for it (D245). It holds no AI and no credentials of its own: the agent is logged in your way.",
            "Before the agent starts, the task is claimed for 24 hours and its timer started. The agent gets the task's brief, its acceptance checks and the project's standing rulings as start context, and `TASQX_WORK_TASK`, `TASQX_WORK_SESSION` and `TASQX_WORK_CONTEXT` in its environment. A task without checks tells the agent to ask you what \"done\" means first and to record it with `tasqx_modify_task` `add_check`.",
            "When the agent exits, the timer stops and the claim is released, also when it failed to start; if the store cannot be reached then, a warning names the `tasqx stop` and `tasqx release` to run. Its exit code is this command's. The agent is pointed at the same store: `TASQX_DB`, plus `TASQX_SOCK` when this command went through a daemon. The agent owns stdout, so `--json` does not apply.",
            "Without a ref, the `pick` browser opens over the working set, less tasks someone has claimed or that are running, with the cursor on what `tasqx next` would answer; enter launches. Without `--agent`, the remembered `work.agent` is used, else the one agent on your PATH, else one question among them, with the default under Enter. The answer is remembered; `tasqx config set work.agent codex` changes it.",
            "Leaving the browser or the question writes nothing. Off a terminal nothing is asked: a missing ref or agent is refused with exit 2, naming what to pass.",
        ],
        see_also: &["pick", "next", "brief", "claim"],
        topic: Topic::Automation,
    },
    CmdDoc {
        verb: "hook",
        aliases: &[],
        method: "— (no store)",
        summary: "The hook command `tasqx work` registers with the agent.",
        usage: "tasqx hook claude|codex",
        examples: &[
            // `NoRun`: the agent runs it, with its event JSON on stdin.
            ex_norun("tasqx hook claude", "what Claude Code runs on a session event"),
            ex_norun("tasqx hook codex", "what Codex runs on a session event"),
        ],
        notes: &[
            "`tasqx work --agent claude` registers this one command for the session's `SessionStart` and `SessionEnd` events through `--settings`, without touching `~/.claude` (D248). The command never varies; the event is read from the JSON the agent writes on stdin.",
            "Codex gets `tasqx hook codex` the same way from `tasqx work --agent codex`, through `-c hooks.*`, without touching `~/.codex` (D256). Codex runs a hook only once you trust it: run `/hooks` in codex once and trust `tasqx hook codex`. Until then codex skips it silently, and `tasqx work` finds the session from its rollout after codex exits, and says so once.",
            "It acts only inside the `tasqx work` session it was registered for: without `TASQX_WORK_TASK`, or for claude when the input's `session_id` is not `TASQX_WORK_SESSION`, it does nothing. Codex picks its own session id, so on `SessionStart` `tasqx hook codex` hands that id to `tasqx work`, which records it on the task when codex exits. Nothing else is recorded yet. A work session's tokens are measured from its transcript when the task completes, by a running daemon with `tasqx config set tokens.enabled true` (off by default); until such a daemon runs, the session stays unmeasured, and it is measured once one does, while its transcript is still on disk.",
            "It never breaks the agent: input it cannot read or an event it does not know is one line on stderr, and it exits 0. You do not run it yourself.",
        ],
        see_also: &["work"],
        topic: Topic::Automation,
    },
    CmdDoc {
        verb: "show",
        aliases: &["get"],
        method: "task.get",
        summary: "Show one task in full detail.",
        usage: "tasqx show <ref> [--card [--ascii]]",
        examples: &[ex("tasqx show 1"), ex("tasqx show 1 --card")],
        notes: &[
            "Full detail: tags, annotations, dependencies, blocked state, `_rev`.",
            "`--card` prints a fixed 72-column box-drawn card meant to be pasted into a \
             document (a chat, a PR); `--ascii` draws its borders with `+ - |`. The default \
             screen is unchanged (D146).",
        ],
        see_also: &["modify", "why", "annotate"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "why",
        aliases: &[],
        method: "task.get",
        summary: "Explain a task's urgency score.",
        usage: "tasqx why <ref> [--card [--ascii]]",
        examples: &[ex("tasqx why 1"), ex("tasqx why 1 --card")],
        notes: &[
            "Explains the urgency score component by component (DESIGN D1).",
            "`--card` prints the fixed 72-column box-drawn card (D146) first, with the \
             arithmetic underneath instead of the plain text header; `--ascii` draws the \
             card's borders with `+ - |`.",
        ],
        see_also: &["next", "show", "list"],
        topic: Topic::Reports,
    },
    CmdDoc {
        verb: "start",
        aliases: &["s"],
        method: "task.start",
        summary: "Mark a task active.",
        usage: "tasqx start <ref> [--keep] [--holder ID] [--client TOOL] [--session-id ID] [--transcript-path PATH]",
        examples: &[
            ex_norun("tasqx start 1", "single-active by default"),
            ex_norun("tasqx start 1 --keep", "keep others running"),
            ex_norun(
                "tasqx start 1 --client 'claude-code 2.1' --session-id $SID",
                "record who is working, for token attribution",
            ),
        ],
        notes: &[
            "The correlation flags are for AI agents: they tell the attribution \
             engine which session and transcript to measure this interval from. \
             Without them a task is never attributed and reports zero tokens.",
            "--session-id and --transcript-path require --client, which is what \
             selects the transcript parser. Given without it, attribution would \
             store a permanent zero instead of a measurement.",
        ],
        see_also: &["stop", "done", "next"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "stop",
        aliases: &["st"],
        method: "task.stop",
        summary: "Pause an active task.",
        usage: "tasqx stop <ref> [--holder ID] [--force-claim]",
        examples: &[ex_norun_plain("tasqx stop 1")],
        notes: &[],
        see_also: &["start", "done", "adjust"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "claim",
        aliases: &[],
        method: "task.claim",
        summary: "Claim a task so other agents skip it.",
        usage: "tasqx claim <ref> [--lease DURATION] [--holder ID]",
        examples: &[
            ex_norun(
                "tasqx claim 12 --holder builder-2",
                "hold #12 for builder-2 for 30 minutes",
            ),
            ex_norun("tasqx claim 12 --holder builder-2 --lease 2h", "renew it for two hours"),
        ],
        notes: &[
            "A claim is a lease (D236): 30m unless `--lease` names another length, at most 24h. Claiming again as the same holder renews it. Without `--holder` the shell holds it as `user`; over MCP the holder is the connection. `tasqx start --holder` starts a task claimed under a named holder, the timer itself staying the shell's; `next`, `list` and `pick` take `--holder` to see that holder's claims as yours.",
            "While the lease is live, a claim or `start` by anyone else exits 5 naming the holder and the expiry, and the task leaves their `next`, `pick` and `list --holder`. `tasqx list @claimed` lists every live claim.",
            "Nothing sweeps an expired lease: it is read against the clock, so once it runs out anyone can claim the task, and that claim is logged as a takeover. `done` and `cancel` end a claim; `tasqx release` gives one up.",
        ],
        see_also: &["release", "start", "next"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "release",
        aliases: &[],
        method: "task.release",
        summary: "Give a claim up.",
        usage: "tasqx release <ref> [--holder ID] [--force-claim]",
        examples: &[ex_norun(
            "tasqx release 12 --holder builder-2",
            "builder-2 is done with #12 without finishing it",
        )],
        notes: &[
            "Only the holder releases (D236): a task with no claim, or another holder's, exits 5. Completing or cancelling a task ends its claim without this.",
            "`--force-claim` releases a claim someone else holds — one left by an agent that crashed or reconnected under a new id — and the log records it as forced, under your holder.",
        ],
        see_also: &["claim"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "adjust",
        aliases: &[],
        method: "task.adjust_tracked",
        summary: "Correct a task's tracked time.",
        usage: "tasqx adjust <ref> <delta> --reason TEXT",
        examples: &[
            ex_norun(
                "tasqx adjust 1 -2h25m --reason 'idle gap'",
                "take off time the clock ran while nobody worked",
            ),
            ex_norun(
                "tasqx adjust 1 +30m --reason 'forgot to start'",
                "add time that never reached the clock",
            ),
        ],
        notes: &[
            "Works on any task, done included, so calibration in `report --outcomes` \
             can be corrected after the fact. A correction that would take the banked \
             total below zero is refused.",
            "Each correction is its own event with its reason, and `tasqx undo` takes \
             the newest one back. `show` prints the net of every correction beside the \
             total: `tracked 2h30m (adjusted -2h25m)`.",
        ],
        see_also: &["stop", "undo", "report"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "done",
        aliases: &["d", "x", "complete"],
        method: "task.done",
        summary: "Complete a task.",
        usage: "tasqx done <ref> [--force] [--holder ID] [--force-claim] [--client TOOL] [--session-id ID] \
                [--transcript-path PATH] [--tool TOOL] [--model MODEL] \
                [--input-tokens N] [--output-tokens N] [--cache-read-tokens N] \
                [--cache-creation-tokens N] [--total-tokens N]",
        examples: &[
            ex_norun("tasqx done 1", "completes; spawns the next recurrence if any"),
            ex_norun(
                "tasqx done 1 --force",
                "complete it although a dependency is still open; the override is recorded",
            ),
            ex_norun(
                "tasqx done 1 --client 'claude-code 2.1' --session-id $SID",
                "close the interval an agent opened with the same ids",
            ),
            ex_norun(
                "tasqx done 1 --tool claude-code --model claude-opus-5 \
                 --input-tokens 4200 --output-tokens 900",
                "self-report the turn's spend — the primary measurement channel (D50)",
            ),
        ],
        notes: &[
            "A task whose dependencies are still open is refused, naming them. \
             --force completes it anyway; the override lands on the done event and \
             `tasqx report --outcomes` counts it under FORCED (D150). Cancelling a \
             blocked task needs no flag.",
            "The correlation flags carry the same meaning as on `start`, and are \
             recorded per occurrence: a task can start and finish many times, and \
             attribution pairs the two events of one interval.",
            "--tool/--model and the four *-tokens flags are the self-report channel \
             (D50/D65): any present token count records a measurement, attributed to \
             --tool (or --client if --tool is omitted). --tool/--model alone, with no \
             count, still land on the completion event. Skip all of them and the \
             response carries a tokens_hint explaining what was not recorded — printed \
             under the Done line.",
        ],
        see_also: &["cancel", "reopen", "start"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "cancel",
        aliases: &["delete", "del", "rm"],
        method: "task.cancel",
        summary: "Cancel a task.",
        usage: "tasqx cancel <ref> [--holder ID] [--force-claim]",
        examples: &[
            ex_norun("tasqx cancel 1", "a cancelled dependency releases its dependents (D11)"),
            ex_norun("tasqx delete 1", "same thing — tasqx has no hard delete; reverse it with `reopen`"),
        ],
        notes: &[
            "There is no destructive delete. `delete`/`rm` are aliases for cancel: the task \
             keeps its history, stays in the event log, and `tasqx reopen <ref>` undoes it.",
        ],
        see_also: &["done", "reopen"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "reopen",
        aliases: &[],
        method: "task.reopen",
        summary: "Reopen a completed or cancelled task.",
        usage: "tasqx reopen <ref>",
        examples: &[ex_norun_plain("tasqx reopen 1")],
        notes: &[],
        see_also: &["done", "cancel"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "triage",
        aliases: &[],
        method: "task.triage_list",
        summary: "List the proposals waiting in triage, oldest first.",
        usage: "tasqx triage",
        examples: &[ex_norun_plain("tasqx triage")],
        notes: &[
            "Each row names the tool that filed it — the `client` an MCP add records — and the task it was found on (`--discovered-from`, a `derived_from` link). Settle each with `accept`, `decline` or `duplicate` (D238). `tasqx list status:triage` is the same set as a table.",
        ],
        see_also: &["accept", "decline", "duplicate", "add"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "accept",
        aliases: &[],
        method: "task.triage",
        summary: "Accept a proposal from triage: it becomes pending.",
        usage: "tasqx accept <ref>",
        examples: &[ex_norun_plain("tasqx accept 12")],
        notes: &[
            "A future `wait` or `scheduled` still holds it in backlog. `tasqx undo` puts it back in triage. A task not in triage exits 5 (D238).",
        ],
        see_also: &["triage", "decline", "duplicate"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "decline",
        aliases: &[],
        method: "task.triage",
        summary: "Decline a proposal from triage: it is cancelled.",
        usage: "tasqx decline <ref> [--reason text] [--holder id] [--force-claim]",
        examples: &[ex_norun(
            "tasqx decline 12 --reason \"out of scope for this release\"",
            "the reason is kept as a note on the task",
        )],
        notes: &[
            "`tasqx undo` puts it back in triage; the reason note stays. A task not in triage exits 5 (D238).",
        ],
        see_also: &["triage", "accept", "duplicate"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "duplicate",
        aliases: &[],
        method: "task.triage",
        summary: "Mark a proposal in triage a duplicate of another task.",
        usage: "tasqx duplicate <ref> --of <ref> [--holder id] [--force-claim]",
        examples: &[ex_norun(
            "tasqx duplicate 12 --of 7",
            "cancels 12, moves its notes and dependents to 7 and links the two",
        )],
        notes: &[
            "The proposal is cancelled, its notes move to the original (as `annotate --move` would) and a `duplicates` link joins the two. `tasqx undo` does not take it back: the newest event is the link, which it refuses by name (D238).",
        ],
        see_also: &["triage", "accept", "decline"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "undo",
        aliases: &["u"],
        method: "event.revert",
        summary: "Take back the last thing this store recorded.",
        usage: "tasqx undo",
        examples: &[
            ex_norun("tasqx undo", "reverses the newest event, and says which one"),
            ex_norun(
                "tasqx untag 42 api && tasqx undo",
                "the tag comes back off the shelf",
            ),
        ],
        notes: &[
            "It takes no ref, and that is the design: only the NEWEST event can be reversed exactly, because nothing has happened since to have read or overwritten what the inverse puts back.",
            "Twelve operations are undoable — `done`, `cancel`, `modify`, `tag`, `stop`, `untag`, `undep`, `annotate`, `annotate --edit`, `annotate --move`, `adjust` and `accept` (D238). Every other one exits 5 naming itself and the verb that does take it back (`start` -> `tasqx stop`, `archive` -> `tasqx unarchive`).",
            "Undoing a `done` puts the task back in the status it left, takes a running interval back off the total, and reopens the criteria the completion proved. A recurring task's next instance is removed with it when nothing has touched that instance; if it was touched, or the completion recorded a token measurement, undo refuses and says which. Undoing a `cancel` restores the status it left. Undoing a `modify` puts back every field it changed, and the answer lists them; a `modify` or `tag` recorded by an older tasqx did not note what it replaced, so undo refuses those and says so.",
            "Undo APPENDS: the event it reverses stays in the log and a new `undo` event lands behind it, so `tasqx chart` and the audit trail read `X happened, then it was undone`.",
            "There is no redo, so `tasqx undo` twice in a row exits 5: the second one would find the first undo as the newest event and the pair would toggle forever.",
            "It reverses the newest RECORDED event, which is not always the last command you typed. A command that changed nothing records nothing — `tasqx undep 1 2` where no such edge exists, or `tasqx start` on a task already running — so `undo` reaches past it to the previous change. That is why the answer names what it undid: read it before assuming it hit what you were aiming at.",
            "A single event outside the undoable twelve permanently blocks undo for everything BEFORE it, not just for itself: the newest event on an active store is often `add` or `start`, and once one of those lands, an annotation from ten seconds earlier can never be reached (#228.2). This is a same-breath affordance — undo the thing you just did — not an undo stack.",
        ],
        see_also: &["untag", "undep", "reopen", "chart", "history"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "history",
        aliases: &[],
        method: "event.list",
        summary: "Show what happened to one task, newest first.",
        usage: "tasqx history <ref> [--limit N]",
        examples: &[
            ex("tasqx history 1"),
            ex_norun("tasqx history 1 --limit 200", "further back than the newest 50"),
        ],
        notes: &[
            "One row per recorded event: when (UTC), the operation, what it changed, and who did it when the caller said. Nothing is ever removed from the log, so an undone change reads as the change and then the `undo` that took it back, and `adjust --reason` and `reopen` show here too.",
            "It shows the newest 50 events unless `--limit` says otherwise; a full page ends with a line saying so. `--json` prints the `event.list` result as it came.",
        ],
        see_also: &["undo", "show", "adjust"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "annotate",
        aliases: &[],
        method: "annotation.add + annotation.update + annotation.move",
        summary: "Attach a timestamped note to a task, correct one, or move it.",
        usage: "tasqx annotate <ref> [--edit <annotation>] [--move <annotation> --to <task>] [<text…>]",
        examples: &[ex_norun_plain("tasqx annotate 1 Called the plumber, waiting on a quote")],
        notes: &[
            "A long or multi-line note: `tasqx annotate <ref> -` reads the whole of stdin, \
             verbatim (D206); so does a bare `tasqx annotate <ref>` when stdin is a pipe. On a \
             terminal a bare `annotate <ref>` opens `$VISUAL` or `$EDITOR` (else `vi`); an empty \
             or unchanged file stores nothing. Empty stdin is refused. A note that is just `-` \
             can no longer be written as an argument. `--edit` takes the same forms, the editor \
             pre-filled with the note's current text.",
            "A note is named by its full id, a unique prefix of 8+ characters, or the `[n]` \
             position `tasqx show` prints beside it, oldest first (D211). A prefix shared by \
             two notes exits 5 and lists them; notes written within about a minute share \
             their first eight characters, so the position is the short way.",
            "Wrote something you shouldn't have? `tasqx unannotate <ref> <annotation>` \
             scrubs it — there is no other way back.",
            "Put it on the wrong task? `--move <annotation> --to <task>` sends the note \
             there with its id, text and timestamp (D211), and `tasqx undo` puts it back.",
            "Wrote something wrong? `--edit <annotation>` replaces that note's text in \
             place (D165): its id, timestamp and position stay, so a corrected first note \
             is still the card's Description, and `tasqx undo` puts the old text back.",
        ],
        see_also: &["show", "modify", "unannotate"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "unannotate",
        aliases: &[],
        method: "annotation.remove",
        summary: "Permanently scrub one annotation's text.",
        usage: "tasqx unannotate <ref> <annotation>",
        examples: &[ex_norun_plain(
            "tasqx unannotate 1 018f2f7e-...",
        )],
        notes: &[
            "A HARD delete (D113): the text is overwritten in the store, not merely hidden — \
             use it to take back a secret, a customer name, or a wrong root cause pasted into \
             a note by mistake. This also redacts the original `annotate` event's own body, \
             so `tasqx chart` (`event.list`) and `tasqx export` stop showing it too — not \
             only `tasqx show`.",
            "Name the note by the `[n]` position `tasqx show <ref>` prints, a unique id \
             prefix of 8+ characters, or its full id (`annotations[].id` in `--json`).",
            "`tasqx undo` does NOT cover this: the body is already gone from the log by the \
             time the removal event exists, so there is nothing left to restore.",
            "An unknown id, or one already removed, exits 4 (not_found) rather than answering \
             ok for nothing.",
        ],
        see_also: &["annotate", "show", "undo"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "tag",
        aliases: &[],
        method: "tag.add",
        summary: "Attach tags to a task.",
        usage: "tasqx tag <ref> <tag…>",
        examples: &[
            ex_norun("tasqx tag 1 api release", "two tags, one call"),
            ex_norun("tasqx tag 1 +api", "the leading + is optional — same tag either way"),
        ],
        notes: &[
            "A tag is written the same way here as in `add`/`modify` sugar: `+api` and `api` name one tag, and duplicates collapse.",
            "Re-adding a tag the task already has is not an error — the answer is the resulting tag set, so nothing has to be guessed.",
        ],
        see_also: &["untag", "modify", "list", "show"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "untag",
        aliases: &[],
        method: "tag.remove",
        summary: "Remove tags from a task.",
        usage: "tasqx untag <ref> <tag…>",
        examples: &[
            ex_norun("tasqx untag 1 api", "removes it, and prints what remains"),
            ex_norun("tasqx untag 1 api release", "all or nothing: one unknown tag removes neither"),
        ],
        notes: &[
            "Removing a tag the task does not have exits 4 and removes nothing, naming the tags it does have. A typo may not answer ok.",
            "There is no `--clear tags`: a tag comes off by name, which is why this verb exists.",
        ],
        see_also: &["tag", "show", "list"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "dep",
        aliases: &[],
        method: "dependency.add",
        summary: "Make one task depend on another.",
        usage: "tasqx dep <ref> <depends_on>",
        examples: &[ex_norun("tasqx dep 2 1", "task 2 waits on task 1")],
        notes: &["`<ref>` becomes blocked until `<depends_on>` is done or cancelled; a `<ref>` that is itself already closed is never blocked."],
        see_also: &["undep", "show"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "undep",
        aliases: &[],
        method: "dependency.remove",
        summary: "Remove a dependency edge.",
        usage: "tasqx undep <ref> <depends_on>",
        examples: &[ex_norun_plain("tasqx undep 2 1")],
        notes: &[],
        see_also: &["dep"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "use",
        aliases: &[],
        method: "project.use",
        summary: "Set the default project for bare adds.",
        usage: "tasqx use <name>",
        examples: &[ex_norun("tasqx use keuken-verbouwen", "move where a bare add lands")],
        notes: &["The project must already exist and not be archived. `tasqx projects` marks the default with `*`."],
        see_also: &["init", "projects", "add", "archive"],
        topic: Topic::Projects,
    },
    CmdDoc {
        verb: "archive",
        aliases: &[],
        method: "project.archive",
        summary: "Retire a project — out of rotation, tasks untouched.",
        usage: "tasqx archive <name>",
        examples: &[
            // `Safe`, and it is the only mutating example in the reference that
            // is: `safe_examples_all_exit_zero` runs the Safe set in
            // declaration order against a scratch store, where `init
            // keuken-verbouwen` (the first `init` example, and therefore that
            // store's default project) has already run. So this line executes
            // the default-clearing path for real on every test run, which is
            // the branch worth executing.
            exn(
                "tasqx archive keuken-verbouwen",
                "retire it; archiving your default project clears the default",
            ),
        ],
        notes: &[
            "Archiving is a shelf, not a delete: the tasks keep their history and their project, and `tasqx projects --all` still lists the project.",
            "An archived project is out of rotation for WRITES — `use` refuses it (exit 5), and so does an `add`/`modify` that names it, and so does a second `archive` of it (`project is already archived`, exit 5). No write may name an archived project, this one included; `store.import` restoring the flag from a document is the one write that still can. Reads are unaffected: `list`, `report` and `agenda` still show it and its tasks — archiving is a rotation change, not a hide.",
            "`tasqx unarchive <name>` is the way back (D215). `undo` does not reverse an archive: the archive may also have cleared your default project, which the log does not restore.",
            "Tasks in an archived project are left out of `tasqx next` and of `@working` — the working set is what to do next — unless the filter names the project, as in `tasqx next project:old`. `list`, `report` and `agenda` are unaffected.",
            "Archiving the project that IS the default clears the default: a bare `tasqx add` then has no project until `tasqx use <project>`. The line says which of the two happened.",
        ],
        see_also: &["projects", "use", "init"],
        topic: Topic::Projects,
    },
    CmdDoc {
        verb: "unarchive",
        aliases: &[],
        method: "project.unarchive",
        summary: "Put an archived project back into rotation.",
        usage: "tasqx unarchive <name>",
        examples: &[ex_norun(
            "tasqx unarchive keuken-verbouwen",
            "put it back among the projects `use`, `add` and `next` take",
        )],
        notes: &[
            "Only an archived project can be unarchived: a project that is not is a `conflict` (exit 5), an unknown name is exit 4. Its tasks never left, so nothing is restored besides the project itself.",
            "It does not re-point the default project an archive may have cleared; `tasqx use <name>` does that.",
        ],
        see_also: &["archive", "projects", "use"],
        topic: Topic::Projects,
    },
    CmdDoc {
        verb: "projects",
        aliases: &[],
        method: "project.list",
        summary: "List projects (default marked with `*`).",
        usage: "tasqx projects [--all]",
        examples: &[
            ex("tasqx projects"),
            ex("tasqx projects --all"),
        ],
        notes: &["`--all` is the only way to see an archived project: without it the table shows the live ones, which is what `add` and `use` will accept."],
        see_also: &["init", "use", "archive"],
        topic: Topic::Projects,
    },
    CmdDoc {
        verb: "check",
        aliases: &[],
        method: "check.add + check.set + check.remove",
        summary: "Acceptance criteria on a task: add, mark, drop.",
        usage: "tasqx check <add <ref> <criterion…>|set <ref> <check_id|position> <state> [--evidence e]|remove <ref> <check_id|position>>",
        examples: &[
            ex_norun("tasqx check add 1 the notes name every breaking change", "add a criterion"),
            ex_norun(
                "tasqx check set 1 019f-abc passed --evidence \"suite green\"",
                "mark it",
            ),
            ex_norun("tasqx check rm 1 019f-abc", "drop a criterion"),
            ex_norun("tasqx check set 1 2 failed", "the second criterion, by position"),
        ],
        notes: &[
            "tasqx NEVER RUNS a check. The criterion is a claim and the evidence is a citation; \
             both are stored verbatim and neither is interpreted. A hook you installed is what \
             runs commands, calling `check set` like any other client.",
            "Completing with a criterion still open or failed is not refused — nothing is \
             blocked — but `done` says so and `tasqx report --outcomes` counts it as an \
             unproven completion: only a task whose every check passed is proven.",
            "`failed` is a normal outcome. Use `rm` only when the criterion was the wrong thing \
             to ask; removing one the work failed hides the finding.",
        ],
        see_also: &["done", "show", "report"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "git",
        aliases: &[],
        method: "git.event",
        summary: "Let a pull request start or complete its task.",
        usage: "tasqx git event <opened|merged|closed> --branch <branch> [--pr <url>] [--sha <sha>] [--task <ref>]",
        examples: &[
            ex_norun(
                "tasqx git event opened --branch task/42-pricing --pr https://github.com/acme/web/pull/7",
                "a pending task becomes active",
            ),
            ex_norun(
                "tasqx git event merged --branch task/42-pricing --pr https://github.com/acme/web/pull/7 --sha 4f9c2e1",
                "complete it, the PR in the delivery note",
            ),
            ex_norun(
                "tasqx git event closed --branch fix-typo --pr https://github.com/acme/web/pull/8 --task 43",
                "a branch that names no task",
            ),
        ],
        notes: &[
            "tasqx never asks GitHub, or any network. Something that watched the PR reports \
             it: a script reading `gh pr view --json`, a CI step, a git hook.",
            "A branch named `task/<id>-<slug>` names its task, whatever follows the id \
             (`task/42-pricing-rebased`, `task/42-v3`). `--task` names it when the branch does not.",
            "`merged` completes the task only when every check passed (or it has none) and \
             nothing blocks it; otherwise the task stays open and a note names what did not \
             pass. `opened` on a task that cannot start, and `closed`, only add a note. Every \
             write is recorded under the actor `git`.",
            "Report `merged` again once the checks are fixed and it completes the task. A PR \
             starts its task once, and a task its merge completed that you reopened stays \
             open: a repeat never overrides you. When the task is claimed, the event acts \
             as the claim holder. An event whose outcome \
             already holds, or one a recorded merge settled (`closed` after `merged`), \
             changes nothing and says why.",
        ],
        see_also: &["done", "check", "show"],
        topic: Topic::Automation,
    },
    CmdDoc {
        verb: "brief",
        aliases: &[],
        method: "task.brief",
        summary: "Everything needed before starting a task, in one read.",
        usage: "tasqx brief <ref> [--memory-limit N] [--card [--ascii]]",
        examples: &[
            ex("tasqx brief 1"),
            ex("tasqx brief 1 --memory-limit 3"),
            ex("tasqx brief 1 --card"),
        ],
        notes: &[
            "The task, what each of its prerequisites concluded, what it blocks, and memory \
             found under a query tasqx derives from the task's own title, tags and project — \
             so nobody has to guess search terms.",
            "Half the memory page (rounded up) is reserved for knowledge docs, so a ruling is \
             never buried under a sibling task's own notes; annotations fill whatever slots \
             docs leave (D147).",
            "Memory is scoped to the task's project and does not widen when that finds \
             nothing: `tasqx memory search` is the wider read.",
            "`--card` prints a fixed 72-column box-drawn card meant to be pasted into a \
             document (a chat, a PR); `--ascii` draws its borders with `+ - |`. The default \
             screen is unchanged (D146).",
        ],
        see_also: &["show", "next", "memory"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "report",
        aliases: &[],
        method: "report.summary + report.outcomes",
        summary: "Summary counts, or outcomes, optionally grouped, as text or HTML.",
        usage: "tasqx report [group_by] [filter…] [--all] [--outcomes] [--since WHEN] \
                [--until WHEN] [--metrics list] [--html] [--with-notes] [--out FILE]",
        examples: &[
            ex("tasqx report"),
            ex("tasqx report project"),
            ex("tasqx report --all"),
            ex("tasqx report --metrics tokens_in,tokens_out,tokens_cache_read,tokens_cache_creation"),
            ex("tasqx report --since -7d"),
            ex("tasqx report --outcomes"),
            ex("tasqx report --outcomes project --since -30d"),
            ex_norun("tasqx report --html --out review.html", "self-contained HTML"),
            // The usage line always promised `[filter…]` alongside `--html`; for a
            // long time only the terminal path kept that promise. Documented as an
            // example so the scoped form is discoverable, not just legal.
            ex_norun("tasqx report +urgent --html --out sprint.html", "scoped HTML"),
            ex_norun(
                "tasqx report --html --since 2026-09-01 --until 2026-10-01 --out september.html",
                "HTML for one month",
            ),
        ],
        notes: &[
            "group_by ∈ project|status|priority. `--html` defaults to stdout.",
            "A filter scopes BOTH output modes — the HTML page and the terminal table \
             answer the same question.",
            "Cancelled tasks are not counted, unless you pass `--all` or your filter names a status.",
            "The terminal's TOKENS column names the largest of four buckets by volume; \
             `--metrics` naming a tokens_* bucket shows all four as their own columns instead, \
             same as `--html` and `--json`.",
            "`--since`/`--until` window `tracked_total` and the token buckets by WHEN the \
             time or spend happened (D97) — a different axis from `completed.after:`/\
             `completed.before:` in the filter, which selects tasks by completion date. \
             With `--html` they set the page's period instead (default: the 7 days ending today).",
            "`--html` leads with what changed in the period, then a standup, a per-project grid that \
             scopes the page, a net-flow chart, outcomes and a search over every task in scope (D212). \
             Annotation bodies stay out of the file unless you pass `--with-notes`; `--all` adds \
             cancelled tasks to its search; `--metrics` is refused with it.",
            "--socket is refused with `--html` (DESIGN.md D73): the HTML page renders from a direct local read of the store, never through a daemon.",
        ],
        see_also: &["chart", "list", "why"],
        topic: Topic::Reports,
    },
    CmdDoc {
        verb: "chart",
        aliases: &[],
        method: "event.list",
        summary: "Render throughput, heatmap, or burndown charts.",
        usage: "tasqx chart <throughput|heatmap|burndown> [filter…] [--weeks n|--days n] [--year] [--project p]",
        examples: &[
            ex("tasqx chart throughput"),
            ex("tasqx chart heatmap --year"),
            ex("tasqx chart burndown --days 30"),
            ex("tasqx chart burndown project:work"),
        ],
        notes: &[
            "--socket is refused here rather than honoured (DESIGN.md D73): charts render from a direct local read of the store, never through a daemon.",
            "Each subcommand takes the same filter DSL `list`/`report`/`agenda` do (DESIGN.md D173), e.g. `tasqx chart burndown project:work` — only that project's tasks and events count. Omit it for the whole store, the same default as before.",
            "`--project work` is shorthand for the `project:work` filter term above, kept for scripts already spelling it that way. The filter term is the more general form — it composes with a second predicate, which `--project` alone cannot.",
        ],
        see_also: &["report"],
        topic: Topic::Reports,
    },
    CmdDoc {
        verb: "theme",
        aliases: &[],
        method: "— (no store)",
        summary: "List or preview terminal themes.",
        usage: "tasqx theme <list|show [name]|set <name>>",
        examples: &[
            ex("tasqx theme list"),
            ex("tasqx theme show nord"),
        ],
        notes: &[
            "`theme list` marks the theme in effect with `*`, the mark `tasqx projects` puts on the default project.",
        ],
        see_also: &["report", "manual"],
        topic: Topic::Reports,
    },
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
        summary: "Jot down a quick note — an idea, a URL to read later — outside the backlog (D241).",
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
        summary: "List your notes, newest first (D241).",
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

/// Resolve a verb or alias to its record.
pub fn find(verb: &str) -> Option<&'static CmdDoc> {
    COMMAND_REF
        .iter()
        .find(|d| d.verb == verb || d.aliases.contains(&verb))
}

/// The plain-text block clap appends to a command's help (both `-h` and
/// `--help`). Empty string for an unknown verb, so `after_help("nope")`
/// harmlessly contributes nothing.
pub fn after_help(verb: &str) -> String {
    let Some(d) = find(verb) else {
        return String::new();
    };
    let mut s = String::new();
    s.push_str("EXAMPLES\n");
    for e in d.examples {
        s.push_str("  ");
        s.push_str(e.cmd);
        // #229 item 14: `ex_norun(cmd, "")` sets `note: Some("")`, so a
        // bare `if let Some` printed the `#` marker with nothing after it —
        // guarded here so an empty note can never render a dangling comment,
        // on top of fixing the four call sites that produced one.
        if let Some(n) = e.note.filter(|n| !n.is_empty()) {
            s.push_str("    # ");
            s.push_str(n);
        }
        s.push('\n');
    }
    if !d.notes.is_empty() {
        s.push('\n');
        for (i, n) in d.notes.iter().enumerate() {
            s.push_str(if i == 0 { "NOTE  " } else { "      " });
            s.push_str(n);
            s.push('\n');
        }
    }
    if !d.see_also.is_empty() {
        s.push_str("\nSee also: ");
        s.push_str(&d.see_also.join(" · "));
        s.push_str("        Full manual: tasqx manual\n");
    }
    s
}

#[cfg(test)]
pub fn verbs() -> Vec<&'static str> {
    COMMAND_REF.iter().map(|d| d.verb).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_record_has_usage_and_an_example() {
        for d in COMMAND_REF {
            assert!(!d.usage.trim().is_empty(), "{}: empty usage", d.verb);
            assert!(!d.examples.is_empty(), "{}: no examples", d.verb);
            for e in d.examples {
                assert!(
                    e.cmd.trim_start().starts_with("tasqx "),
                    "{}: example {:?} must start with `tasqx `",
                    d.verb,
                    e.cmd
                );
            }
        }
    }

    /// #229 item 14: `stop`, `reopen`, `undep` and `annotate`'s help pages
    /// printed an example with a trailing `#` and nothing after it —
    /// `ex_norun(cmd, "")` sets `note: Some("")`, and `after_help` printed
    /// the `#` marker unconditionally once `note` was `Some`, regardless of
    /// whether there was a comment to introduce. `--help` is the tool's own
    /// front door; a dangling `#` reads as truncated output.
    #[test]
    fn no_rendered_example_ends_in_a_dangling_comment_marker() {
        for d in COMMAND_REF {
            let text = after_help(d.verb);
            for line in text.lines() {
                assert!(
                    !line.trim_end().ends_with('#'),
                    "{}: an example line ends in a bare `#` with no comment \
                     after it: {line:?}",
                    d.verb
                );
            }
        }
    }

    /// `agenda`'s prose may promise a count only for something the footer
    /// actually counts.
    ///
    /// The shipped note read "Tasks with no date at all, tasks past the horizon
    /// and done/cancelled tasks are each COUNTED under the table" — and
    /// `render::Agenda` has no done/cancelled counter at all, because those rows
    /// are excluded on the wire by the composed filter and never reach the
    /// renderer. A reader with 500 done tasks looked for that count, found
    /// nothing, and could not tell an empty store from broken accounting: the
    /// exact ambiguity the counters exist to remove. The note even contradicted
    /// the next note in its own array, which correctly says done and cancelled
    /// are *left out* by the filter.
    ///
    /// Asserted over both prose surfaces at once, because they are separate
    /// strings that drifted together: this array and `command::Command::Agenda`'s
    /// doc comment (clap's long help). The rule is narrow on purpose — the
    /// counting sentence must not name the statuses — so rewording the promise
    /// keeps passing while re-adding the false claim does not.
    #[test]
    fn the_agenda_counting_promise_names_only_reasons_the_footer_counts() {
        let clap_about = include_str!("../command.rs");
        let agenda_about = clap_about
            .split("What is coming up, when (maps to task.list)")
            .nth(1)
            .expect("Command::Agenda's doc comment")
            .split("#[command(alias = \"ag\"")
            .next()
            .expect("the doc comment ends at the attribute");

        let notes = find("agenda").expect("agenda is documented").notes.concat();
        for (name, surface) in [
            ("cmddoc notes", notes.as_str()),
            ("clap help", agenda_about),
        ] {
            let mut checked = 0;
            for sentence in surface.split('.') {
                let lower = sentence.to_lowercase();
                if !lower.contains("counted") {
                    continue;
                }
                checked += 1;
                for status in ["done", "cancelled"] {
                    assert!(
                        !lower.contains(status),
                        "{name}: the agenda counts undated rows and rows past the horizon, \
                         and nothing else — a sentence promising a count for {status:?} \
                         sends the reader looking for a number that is not there: \
                         {sentence:?}"
                    );
                }
            }
            // Without this the guard passes vacuously the moment someone drops
            // the promise entirely, which is its own regression: D53's whole
            // claim is that nothing is dropped in silence.
            assert!(
                checked > 0,
                "{name} no longer promises anything is counted, so this guard is \
                 asserting nothing"
            );
        }
    }

    /// The `dashboard` page states how many panel names D80 retired, and that
    /// count belongs to `RETIRED_PANEL_NAMES`, not to a sentence.
    ///
    /// It said "The four panel names D80 retired" and then listed five of them
    /// in the same clause. Nothing could see it: the names were right, the
    /// array was right, and only the number between them was wrong — the exact
    /// shape a reader trusts and no gate reads.
    #[test]
    fn the_dashboard_note_counts_the_panel_names_d80_retired() {
        let retired = crate::tui::dashboard::model::RETIRED_PANEL_NAMES;
        let note = find("dashboard")
            .expect("dashboard is documented")
            .notes
            .iter()
            .find(|n| n.contains("D80 retired"))
            .expect("the dashboard page says which panel names D80 retired");

        let word = [
            "zero", "one", "two", "three", "four", "five", "six", "seven", "eight",
        ][retired.len()];
        assert!(
            note.contains(&format!("The {word} panel names D80 retired")),
            "the note miscounts the retired panels — there are {} ({retired:?}):\n{note}",
            retired.len()
        );
        for name in retired {
            assert!(
                note.contains(&format!("`{name}`")),
                "the note never names `{name}`, so the count and the list disagree:\n{note}"
            );
        }
    }

    #[test]
    fn find_resolves_verbs_and_aliases() {
        assert_eq!(find("init").unwrap().verb, "init");
        assert_eq!(find("a").unwrap().verb, "add"); // alias
        assert_eq!(find("edit").unwrap().verb, "modify"); // alias
        assert!(find("nope").is_none());
    }

    #[test]
    fn after_help_lists_examples_notes_and_see_also() {
        let h = after_help("init");
        assert!(h.contains("EXAMPLES"), "{h}");
        assert!(h.contains("tasqx init keuken-verbouwen"), "{h}");
        assert!(h.contains("See also"), "{h}");
        // plain text only — no ANSI escape bytes
        assert!(!h.contains('\x1b'), "after_help must be plain: {h:?}");
    }

    #[test]
    fn after_help_of_unknown_verb_is_empty() {
        assert_eq!(after_help("nope"), "");
    }

    /// #228.2: `undo --help` read as if it undid "the last thing" generally,
    /// but on any active store the newest event is almost always `add`,
    /// `done` or `modify` — none of the five undoable operations — so `undo`
    /// is unreachable in practice the moment one of those lands. The help
    /// must say so plainly rather than let the reader learn it from a
    /// `conflict` error every time.
    #[test]
    fn undo_help_says_one_blocking_event_walls_off_everything_before_it() {
        let h = after_help("undo");
        assert!(
            h.contains("permanently blocks undo"),
            "`undo --help` must say a non-undoable event permanently blocks \
             reaching back further, not just refuse the newest one: {h}"
        );
    }

    /// D24 changed what `tasqx report` counts, and a default that silently drops
    /// rows is only defensible if the surface says so. The existing drift guards
    /// compare verbs and aliases, not flags, so a flag can ship undocumented
    /// without anything going red — this pins the one flag whose absence would
    /// leave users unable to explain a count they think is wrong.
    #[test]
    fn report_documents_the_all_flag_and_the_cancelled_default() {
        let d = find("report").unwrap();
        assert!(
            d.usage.contains("--all"),
            "usage must offer --all: {}",
            d.usage
        );
        let notes = d.notes.join(" ").to_lowercase();
        assert!(
            notes.contains("cancelled"),
            "the notes must state the D24 default in the user's own vocabulary: {notes}"
        );
        // `after_help` is what a user actually reads at `tasqx report -h`.
        let h = after_help("report").to_lowercase();
        assert!(h.contains("--all"), "{h}");
        assert!(h.contains("cancelled"), "{h}");
    }

    /// Pull the flag-shaped tokens out of a usage line. Usage strings mix flags
    /// with placeholders and punctuation (`[--due d]`, `[-p H|M|L]…`), so the
    /// separators have to include the bracket/pipe family, not just whitespace.
    fn usage_flags(usage: &str) -> Vec<&str> {
        usage
            .split(|c: char| c.is_whitespace() || "[]<>|()…,".contains(c))
            .filter(|t| t.starts_with('-') && t.len() > 1)
            .collect()
    }

    /// The general form of the guard above. Until this existed, NOTHING in the
    /// repo inspected clap's arguments — `get_arguments` appeared zero times —
    /// so every one of the eighteen drift guards compared verbs, aliases and
    /// methods while a flag could ship entirely undocumented. That is how
    /// `--all` shipped: the suite stayed green with the flag absent from every
    /// user-facing surface, and the gap was found by a human reading the code.
    ///
    /// A flag the user can type must appear in the `usage` line of its verb, so
    /// `tasqx <verb> -h` names it. `--help`/`--version` are clap's own and carry
    /// no documentation obligation.
    #[test]
    fn every_clap_flag_is_documented_in_its_verbs_usage() {
        use clap::CommandFactory;
        let cmd = crate::Cli::command();
        let mut undocumented: Vec<String> = Vec::new();

        for sub in cmd.get_subcommands() {
            let verb = sub.get_name();
            let Some(doc) = find(verb) else { continue }; // covered by the verb guard
            for arg in sub.get_arguments() {
                let Some(long) = arg.get_long() else { continue };
                if matches!(long, "help" | "version") {
                    continue;
                }
                // Either spelling counts as documented: `add`'s usage names
                // `-p H|M|L`, and a reader who sees the short form knows the
                // option exists. The obligation is discoverability, not a
                // particular spelling.
                //
                // Matched against TOKENS, not as a substring. A `contains("-e")`
                // is satisfied by `--expected-rev`, which is how `modify -e`
                // first passed this guard while being genuinely undocumented —
                // the same lexical-vs-structural trap `Filter::constrains_status`
                // exists to avoid.
                let documented = usage_flags(doc.usage).iter().any(|tok| {
                    tok.trim_start_matches('-') == long
                        || arg.get_short().is_some_and(|c| {
                            tok.len() == 2 && tok.starts_with('-') && tok.ends_with(c)
                        })
                });
                if !documented {
                    undocumented.push(match arg.get_short() {
                        Some(c) => format!("{verb} --{long} (or -{c})"),
                        None => format!("{verb} --{long}"),
                    });
                }
            }
        }

        assert!(
            undocumented.is_empty(),
            "flags the CLI accepts but no usage line mentions:\n  {}",
            undocumented.join("\n  ")
        );
    }

    /// The guard above walks SUBCOMMANDS, so the four global flags — declared
    /// on the top-level `Cli` and accepted by every verb — sat structurally
    /// outside it: `--no-daemon` could vanish, or gain a sibling, with every
    /// gate green. Their documented home is the guide's "Global flags" table
    /// (`docs::verbs::GLOBAL_FLAGS`, which the Commands page renders); this binds
    /// that table to clap's own top-level argument list, both directions, so
    /// the table can neither omit a real global nor keep advertising a dead one.
    ///
    /// `--help`/`--version` are clap's own and carry no documentation
    /// obligation; the table names them anyway, and they are skipped on both
    /// sides rather than asserted.
    #[test]
    fn every_global_flag_is_documented_in_the_guides_global_table() {
        use clap::CommandFactory;
        let cmd = crate::Cli::command();
        let real: Vec<String> = cmd
            .get_arguments()
            .filter_map(|a| a.get_long())
            .filter(|l| !matches!(*l, "help" | "version"))
            .map(String::from)
            .collect();
        // Floor: the top-level surface is four flags today. Zero would mean
        // this guard is comparing nothing against nothing.
        assert!(
            real.len() >= 4,
            "the top-level Cli lost its global flags: {real:?}"
        );

        let documented: Vec<&str> = crate::docs::verbs::GLOBAL_FLAGS
            .iter()
            .flat_map(|(flag, _)| usage_flags(flag))
            .map(|tok| tok.trim_start_matches('-'))
            .filter(|l| !matches!(*l, "help" | "version"))
            .collect();

        let missing: Vec<&String> = real
            .iter()
            .filter(|l| !documented.contains(&l.as_str()))
            .collect();
        assert!(
            missing.is_empty(),
            "global flags the CLI accepts but the guide's Global flags table never names: {missing:?}"
        );
        let stale: Vec<&&str> = documented
            .iter()
            .filter(|l| !real.contains(&l.to_string()))
            .collect();
        assert!(
            stale.is_empty(),
            "the Global flags table documents flags the top-level Cli does not declare: {stale:?}"
        );
    }

    /// `see_also` is a cross-reference the reader is invited to follow, and
    /// nothing has ever checked that it names a real verb. A dangling entry
    /// renders as a normal suggestion in `-h` and in `tasqx manual`, so the
    /// reader types it, gets "unrecognized subcommand", and concludes the tool
    /// is broken rather than the doc. Aliases count: pointing at `ls` is fine.
    #[test]
    fn every_see_also_names_a_real_verb() {
        let known: Vec<&str> = COMMAND_REF
            .iter()
            .flat_map(|d| std::iter::once(d.verb).chain(d.aliases.iter().copied()))
            .collect();
        let mut dangling = Vec::new();
        for d in COMMAND_REF {
            for target in d.see_also {
                if !known.contains(target) {
                    dangling.push(format!("{} -> {target}", d.verb));
                }
            }
        }
        assert!(
            dangling.is_empty(),
            "see_also entries naming no real verb: {dangling:?}"
        );
    }

    /// `Topic::ALL` drives every topic page in `tasqx manual`. The compiler
    /// forces a new variant to gain `slug()` and `title()` arms — both are
    /// exhaustive matches — but it does NOT force membership in `ALL`, which is
    /// a plain array. A variant missing from it is invisible: its commands
    /// silently vanish from the manual's table of contents while every command
    /// still renders individually, so nothing looks wrong.
    #[test]
    fn topic_all_lists_every_topic() {
        // Distinctness via slug: `ALL` is the hand-written list, so a duplicate
        // entry would satisfy the declared length while dropping a topic.
        let mut slugs: Vec<&str> = Topic::ALL.iter().map(Topic::slug).collect();
        let before = slugs.len();
        slugs.sort_unstable();
        slugs.dedup();
        assert_eq!(slugs.len(), before, "Topic::ALL contains a duplicate");

        // Every topic a command actually claims must be reachable from ALL.
        let missing: Vec<&str> = COMMAND_REF
            .iter()
            .map(|d| d.topic.slug())
            .filter(|s| !slugs.contains(s))
            .collect();
        assert!(
            missing.is_empty(),
            "topics used by commands but absent from Topic::ALL: {missing:?}"
        );
    }

    /// The top-level guard above covers VERBS. Nothing covered a verb's
    /// SUB-subcommands, which are enumerated by hand inside a `usage` string —
    /// so adding `config store` left the documented usage line silently wrong,
    /// with every gate green. That is D30's rule (a list kept in sync by hand is
    /// a list that will drift) at the one nesting level it had not reached.
    ///
    /// Derived from clap, not from a second list: a new sub-subcommand joins
    /// this check the moment it exists.
    #[test]
    fn every_nested_subcommand_appears_in_its_verbs_usage_line() {
        use clap::CommandFactory;
        let cli = crate::Cli::command();
        for sub in cli.get_subcommands() {
            let nested: Vec<&str> = sub.get_subcommands().map(|c| c.get_name()).collect();
            if nested.is_empty() {
                continue;
            }
            let Some(doc) = COMMAND_REF.iter().find(|d| d.verb == sub.get_name()) else {
                continue;
            };
            let missing: Vec<&&str> = nested.iter().filter(|n| !doc.usage.contains(*n)).collect();
            assert!(
                missing.is_empty(),
                "`{}` has sub-subcommands its documented usage line never names: {missing:?}\n  \
                 usage: {}",
                sub.get_name(),
                doc.usage
            );
        }
    }

    /// The name guard above reaches one level down; nothing reached the FLAGS
    /// at that level. `every_clap_flag_is_documented_in_its_verbs_usage` walks
    /// `get_subcommands()` and never descends, so a flag on a sub-subcommand —
    /// `chart heatmap --year`, `memory search --raw`, `tokens recompute
    /// --apply` — carried no documentation obligation at all, which is the
    /// exact gap that let `--all` ship undocumented at the top level. Same
    /// rule, one nesting deeper: the flag must appear in the parent verb's
    /// usage line, the only place `tasqx <verb> -h` will show it. Recursive,
    /// so a third nesting level joins the moment it exists.
    #[test]
    fn every_nested_subcommand_flag_is_documented_in_its_verbs_usage() {
        use clap::CommandFactory;

        // (long, short) of every --flag on `cmd`'s descendants, help/version
        // excluded — clap's own, as in the top-level guard.
        fn nested_flags(cmd: &clap::Command, out: &mut Vec<(String, Option<char>)>) {
            for sub in cmd.get_subcommands() {
                for arg in sub.get_arguments() {
                    let Some(long) = arg.get_long() else { continue };
                    if matches!(long, "help" | "version") {
                        continue;
                    }
                    out.push((long.to_string(), arg.get_short()));
                }
                nested_flags(sub, out);
            }
        }

        let cli = crate::Cli::command();
        let mut seen = 0;
        let mut undocumented: Vec<String> = Vec::new();
        for sub in cli.get_subcommands() {
            let Some(doc) = find(sub.get_name()) else {
                continue; // covered by the verb guard
            };
            let mut flags = Vec::new();
            nested_flags(sub, &mut flags);
            seen += flags.len();
            for (long, short) in flags {
                // Token-matched with either spelling, same contract as the
                // top-level guard.
                let documented = usage_flags(doc.usage).iter().any(|tok| {
                    tok.trim_start_matches('-') == long
                        || short.is_some_and(|c| {
                            tok.len() == 2 && tok.starts_with('-') && tok.ends_with(c)
                        })
                });
                if !documented {
                    undocumented.push(format!("{} … --{long}", sub.get_name()));
                }
            }
        }

        // Floor: chart/memory/tokens/mcp carry eleven nested flags today. An
        // iteration that finds none is the guard silently unplugged, not a CLI
        // that lost its nesting.
        assert!(
            seen >= 10,
            "the nested-flag walk found only {seen} flags — did the recursion break?"
        );
        assert!(
            undocumented.is_empty(),
            "sub-subcommand flags no usage line mentions:\n  {}",
            undocumented.join("\n  ")
        );
    }

    #[test]
    fn command_ref_covers_exactly_the_clap_surface() {
        use clap::CommandFactory;
        let mut real: Vec<String> = crate::Cli::command()
            .get_subcommands()
            .map(|c| c.get_name().to_string())
            .collect();
        let mut doc: Vec<String> = verbs().iter().map(|s| s.to_string()).collect();
        real.sort();
        doc.sort();
        let missing: Vec<_> = real.iter().filter(|v| !doc.contains(v)).collect();
        assert!(
            missing.is_empty(),
            "verbs with no cmddoc entry: {missing:?}"
        );
        let invented: Vec<_> = doc.iter().filter(|v| !real.contains(v)).collect();
        assert!(
            invented.is_empty(),
            "cmddoc entries with no clap subcommand: {invented:?}"
        );
    }

    #[test]
    fn command_ref_aliases_match_clap() {
        use clap::CommandFactory;
        let cmd = crate::Cli::command();
        for d in COMMAND_REF {
            let sub = cmd
                .get_subcommands()
                .find(|c| c.get_name() == d.verb)
                .unwrap_or_else(|| panic!("no clap subcommand: {}", d.verb));
            let mut real: Vec<String> = sub.get_all_aliases().map(|a| a.to_string()).collect();
            let mut ours: Vec<String> = d.aliases.iter().map(|a| a.to_string()).collect();
            real.sort();
            ours.sort();
            assert_eq!(real, ours, "alias drift on `{}`", d.verb);
        }
    }

    /// tasqx audit 2026-09 #226.1: `add -h` (rendered from these notes) taught
    /// seven of the nine working sugar tokens and silently dropped `wait:`
    /// and `scheduled:`/`sched:` — the two with the largest behavioural
    /// consequence, since both park a new task in `backlog`. Bound to the
    /// parser the same way `docs/verbs/tests.rs`'s `documented_sugar_keys_match_the_parser`
    /// binds the HTML page, so a future alias the parser gains and this note
    /// does not name fails the build instead of rotting quietly a second time.
    #[test]
    fn add_notes_sugar_keys_match_the_parser() {
        let d = find("add").expect("add is documented");
        let mut documented: Vec<String> = Vec::new();
        for note in d.notes {
            for chunk in note.split('`').skip(1).step_by(2) {
                // A backtick span names a key by starting with it and then
                // trailing off (`due:…`) or naming an example value
                // (`project:p`) — the key is everything up to and including
                // the first colon, whichever spelling follows it.
                if let Some(i) = chunk.find(':') {
                    documented.push(chunk[..=i].to_string());
                }
            }
        }
        documented.sort();
        documented.dedup();
        let mut real: Vec<String> = crate::sugar::value_key_spellings()
            .iter()
            .map(|k| k.to_string())
            .collect();
        real.sort();
        assert_eq!(
            documented, real,
            "`add`'s cmddoc notes (what `add -h` and `tasqx manual capturing` \
             both render) have drifted from sugar::VALUE_KEYS"
        );
    }

    /// tasqx audit 2026-09 #226.3: the archive NOTE said "No verb may name an
    /// archived project, this one included" — but `list`, `report` and
    /// `agenda` all still show it and its tasks (verified against the
    /// binary); only WRITES are refused. The overbroad absolute is the first
    /// thing a user reads when deciding whether archiving is safe.
    #[test]
    fn archive_notes_scope_the_refusal_to_writes_and_mention_reads() {
        let d = find("archive").expect("archive is documented");
        let joined = d.notes.join(" ");
        assert!(
            !joined.contains("No verb may name an archived project"),
            "the archive NOTE must not claim every verb refuses an archived \
             project — list/report/agenda still show it: {joined}"
        );
        assert!(
            joined.contains("No write may name an archived project")
                || (joined.to_lowercase().contains("write") && joined.contains("archived")),
            "the archive NOTE must scope the refusal to writes: {joined}"
        );
        assert!(
            joined.contains("list") || joined.contains("read"),
            "the archive NOTE must say that reads (list/report/agenda) still \
             see an archived project and its tasks: {joined}"
        );
    }

    /// tasqx audit 2026-09 #226.6: neither `tasqx manual dashboard` nor the
    /// generated `tasqx docs` guide named a single one of the dashboard's key
    /// bindings beyond `p`/enter/q/esc/ctrl-c — the rest (`1-8`, `tab`/`S-tab`,
    /// `j`/`k`, `g`/`G`, `r`/`R`, `w`, `l`) lived only behind the in-screen `?`
    /// overlay. Checked against the live `KEYS` table, not retyped, so a
    /// binding added to the overlay and not to this note fails the build —
    /// the same docs-drift idiom `docs.rs` already applies to verbs.
    #[test]
    fn dashboard_notes_mention_every_key_binding() {
        let d = find("dashboard").expect("dashboard is documented");
        let joined = d.notes.join(" ");
        for key in crate::tui::dashboard::KEYS {
            let spelling = key.keys.split(" / ").next().unwrap_or(key.keys);
            assert!(
                joined.contains(spelling),
                "`tasqx manual dashboard` never mentions the `{}` binding \
                 (help: {:?}): {joined}",
                key.keys,
                key.help
            );
        }
    }

    /// tasqx audit 2026-09 #223: `tasqx manual config` never mentioned
    /// `tokens.*`/`otlp.*` — a reader who saw `otlp.enabled false default` in
    /// `config list` had nowhere in the manual to learn what it turns on.
    #[test]
    fn config_notes_mention_tokens_and_otlp() {
        let d = find("config").expect("config is documented");
        let joined = d.notes.join(" ");
        for token in ["tokens.enabled", "otlp.enabled"] {
            assert!(
                joined.contains(token),
                "`tasqx manual config` must mention `{token}`: {joined}"
            );
        }
    }

    /// D124: both pages that describe `pick`'s keys say `s` starts and Enter
    /// reads. Enter used to start, and a page nobody re-read after the change
    /// is a page telling the reader to press the key that no longer does it.
    #[test]
    fn pick_and_dashboard_notes_say_s_starts_and_enter_reads() {
        // Positive, per page: each must say what Enter and `s` DO, in the
        // words the screen's own key table uses, rather than merely avoid two
        // old phrasings.
        for (verb, enter) in [
            ("pick", "Enter opens the task's `tasqx show` card"),
            ("dashboard", "Enter there reads a task"),
        ] {
            let joined = find(verb).expect("documented").notes.join(" ");
            assert!(joined.contains(enter), "`tasqx manual {verb}`: {joined}");
            assert!(
                joined.contains("`s` start"),
                "`tasqx manual {verb}`: {joined}"
            );
            let lower = joined.to_lowercase();
            assert!(
                !lower.contains("enter starts") && !lower.contains("enter there starts"),
                "`tasqx manual {verb}` still says Enter starts: {joined}"
            );
        }
    }

    /// D128: `tasqx manual pick` renders from these notes, and they carried
    /// D55's rule — that leaving exits 4 — for the whole life of the browser
    /// D124 made. Both halves are asserted, because saying only "exit 0" would
    /// let the refusal quietly go with it.
    #[test]
    fn pick_notes_say_leaving_exits_0_and_a_refusal_still_does_not() {
        let joined = find("pick").expect("pick is documented").notes.join(" ");
        assert!(
            joined.contains("exits 0"),
            "`tasqx manual pick` must say leaving is exit 0: {joined}"
        );
        assert!(
            !joined.contains("both exit 4"),
            "`tasqx manual pick` still states D55's rule: {joined}"
        );
        assert!(
            joined.contains("still exits 4"),
            "`tasqx manual pick` must keep the empty-set refusal non-zero: {joined}"
        );
    }

    /// `pick --help`'s own clap doc comment already documents ctrl-n/ctrl-p
    /// navigation; `tasqx manual pick` (rendered from these notes, not from
    /// clap's doc comment) did not.
    #[test]
    fn pick_notes_mention_ctrl_navigation() {
        let d = find("pick").expect("pick is documented");
        let joined = d.notes.join(" ");
        for token in ["ctrl-n", "ctrl-p"] {
            assert!(
                joined.contains(token),
                "`tasqx manual pick` must mention `{token}`: {joined}"
            );
        }
    }
}
