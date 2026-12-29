//! The commands of a first session: a project, a task, the working set and what to do next.

use super::super::record::{ex, ex_norun, exn};
use super::super::{CmdDoc, Topic};

pub(super) const DAILY: &[CmdDoc] = &[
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
                "a proposal, held out of @working until accepted",
            ),
        ],
        notes: &[
            "Inline sugar: `+tag`, `project:p` (or `proj:`), `!high`, `due:…`, `scheduled:…` (or `sched:`), `wait:…`, `repeat:…` (or `every:`/`recur:`), `remind:…`, `est:4h` (or `estimate:`). A phone number such as `+31612345678` is no tag and stays in the title.",
            "A bare add lands in the default project (`tasqx use` to change it).",
            "--triage files the task as a proposal: it stays out of `@working`, `next` and the urgency ranking until `tasqx accept`. --discovered-from links it to the task it was found on. When `mcp.add_status` is `triage`, a task an agent adds over MCP without a status lands in triage too.",
            "Anywhere a command takes a `<ref>`, it accepts either the short id you see in the table (`1`) or the full UUID. Short ids are for your fingers; UUIDs are stable forever and are what `export` carries.",
        ],
        see_also: &["modify", "use", "list", "next"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "modify",
        aliases: &["mod", "m", "edit"],
        method: "task.modify",
        summary: "Change one or more tasks — set fields or --clear them.",
        usage: "tasqx modify <ref…|range|filter> [words/sugar…] [--yes] [--project p] [--due d] [--move-due 1w] [--scheduled s] [--wait w] [-p H|M|L] [-t tag]… [--repeat r] [--remind r] [-e est] [--tracked t] [--budget-tokens n] [--clear <field>]… [--expected-rev N] [--holder ID] [--force-claim]",
        examples: &[
            ex_norun("tasqx modify 42 due:friday !high est:4h", "set fields"),
            ex_norun("tasqx modify 42 --clear due --clear remind", "clear fields"),
            ex_norun("tasqx modify 42 43 --priority L", "several tasks, with flags"),
            ex_norun("tasqx modify +ci --priority L", "shows the open ones, and asks"),
            ex_norun("tasqx modify +ops --move-due 1w", "each a week after its own date"),
            ex_norun("tasqx modify 42 repeat:\"every monday\"", "set a recurrence"),
        ],
        notes: &[
            "Setting is `due:friday`/`--due friday`; removal is only ever `--clear <field>` — there is no magic empty value.",
            "Bare words replace the title, and the old one is printed under the card. A field without a value (`modify 4 due:`) is a `bad_request`: nothing changes.",
            "`--clear` covers the steering fields only. `modify 42 +api` adds a tag; taking one off is `tasqx untag 42 api`.",
            "`title` and `status` are absent from `--clear` on purpose: a task without a title is not a task, and lifecycle moves through `start`/`done`/`cancel` so their invariants hold. Naming a field in both a set and a `--clear` is a `bad_request`, not a precedence puzzle.",
            "Numbers after the first are more tasks: all of them change as one step, or none does. The change is then made with flags, and a due date with a sign (`+1w`; `--move-due` moves each from its own date), --expected-rev, --holder and --force-claim are refused: those are for one task. A title that starts with a number goes in quotes: `modify 2 \"3 apples\"`.",
            "`--move-due` takes days, weeks, months or years: `3d`, `1w`, `-2mo`, `1y`. A day stays a day, a time stays the same on the clock, and a relative reminder moves along; `scheduled` and `wait` stay. A task without a due date is refused when you typed its number, and left out of a range or a filter.",
            "A range (`3-6`) or a filter is read as by `done`, and asks first. Behind a filter every word is a part of it, `+x` and `due:friday` also: the change is only what the flags say. `-t` there adds a tag; in `tasqx list`, `-t` means without the tag `t`.",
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
            "An active task with no progress for longer than `tasks.stalled_after` (24 hours) has the mark `▷` and `stalled 3d`, and a line under the table says what to do about it. `tasqx list @stalled` lists them.",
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
            "Done and cancelled tasks are left out unless your filter names a status, the same rule `report` applies to cancelled tasks. `tasqx agenda status:done` shows them.",
            "Today is the day on your computer. A task is on the date you typed: `--due 2026-08-05` is under the 5th in every time zone.",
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
            "Tasks in an archived project are left out unless the filter names the project: `tasqx next project:old` reaches an archived `old`. `tasqx unarchive old` puts the whole project back.",
            "Active tasks without progress are named under the answer, with the commands to finish, stop or go on. tasqx never stops one by itself.",
            "`--card` prints the picked task as a fixed 72-column box-drawn card meant to be \
             pasted into a document (a chat, a PR); `--ascii` draws its borders with `+ - |`. \
             The default screen is unchanged.",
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
            "`--panels tasks,burndown` narrows the `--json` document to those panels, on that one call — it does not touch `dashboard.panels` or the interactive screen. The task rows are row-capped per group with `total`/`truncated` alongside them, because the list tracks the store's size rather than the screen's. The five panel names of an older screen — `now`, `next`, `due`, `blocked`, `recent` — still parse, and all mean `tasks`, which is where their rows went.",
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
            "`j`/`k` or the arrows move, `g`/`G` jump to the ends. Enter opens the task under its own row; there `j`/`k`/space/`b` scroll and `esc` or `q` puts the list back as it was. `s` starts the task under the cursor, from the list or while you read it — the one key on this screen with a side effect, and the same single-active rule `tasqx start` follows. `q` leaves.",
            "`/` opens the search on the header line: a fuzzy SUBSEQUENCE match over id, title, project and tags, so `wac` finds `Write API conformance tests`, and a term found whole ranks above the same letters scattered. Whitespace splits it into terms that must all match. Every letter is a letter there; up/down or ctrl-p/ctrl-n move, ctrl-u clears, ctrl-w deletes a word, and Enter or `esc` goes back to the list with the filter kept. `esc` in the list clears the filter, and only then leaves.",
            "Leaving without starting a task exits 0: `pick` is a browser, and a browser you close is not a failed run — `tasqx pick && …`, a prompt indicator and any script that opens it to look all survive `q`. A filter that matches no task still exits 4, and so does an empty working set: that is a request `pick` could not serve, not a session you ended.",
            "It needs a real terminal on stdin AND stdout, so `tasqx pick | …` and `$(tasqx pick)` refuse with exit 2 rather than writing escape codes into your pipe. Non-interactively, `tasqx next` answers the same question and `tasqx start <ref>` acts on it.",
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
            "tasqx runs the official `claude` or `codex` found on your PATH, on this terminal, and waits for it. It holds no AI and no credentials of its own: the agent is logged in your way.",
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
            "`tasqx work --agent claude` registers this one command for the session's `SessionStart` and `SessionEnd` events through `--settings`, without touching `~/.claude`. The command never varies; the event is read from the JSON the agent writes on stdin.",
            "Codex gets `tasqx hook codex` the same way from `tasqx work --agent codex`, through `-c hooks.*`, without touching `~/.codex`. Codex runs a hook only once you trust it: run `/hooks` in codex once and trust `tasqx hook codex`. Until then codex skips it silently, and `tasqx work` finds the session from its rollout after codex exits, and says so once.",
            "It acts only inside the `tasqx work` session it was registered for: without `TASQX_WORK_TASK`, or for claude when the input's `session_id` is not `TASQX_WORK_SESSION`, it does nothing. Codex picks its own session id, so on `SessionStart` `tasqx hook codex` hands that id to `tasqx work`, which records it on the task when codex exits. Nothing else is recorded yet. A work session's tokens are measured from its transcript when the task completes, by a running daemon with `tasqx config set tokens.enabled true` (off by default); until such a daemon runs, the session stays unmeasured, and it is measured once one does, while its transcript is still on disk.",
            "It never breaks the agent: input it cannot read or an event it does not know is one line on stderr, and it exits 0. You do not run it yourself.",
        ],
        see_also: &["work"],
        topic: Topic::Automation,
    },
];
