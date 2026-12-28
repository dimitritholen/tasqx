//! Changing a task: finishing, triage, undo, redo and history.

use super::super::record::{ex, ex_norun, ex_norun_plain};
use super::super::{CmdDoc, Topic};

pub(super) const CHANGES: &[CmdDoc] = &[
    CmdDoc {
        verb: "done",
        aliases: &["d", "x", "complete"],
        method: "task.done",
        summary: "Complete one or more tasks.",
        usage: "tasqx done <ref…|range|filter> [--yes] [--force] [--holder ID] [--force-claim] [--client TOOL] [--session-id ID] \
                [--transcript-path PATH] [--tool TOOL] [--model MODEL] \
                [--input-tokens N] [--output-tokens N] [--cache-read-tokens N] \
                [--cache-creation-tokens N] [--total-tokens N]",
        examples: &[
            ex_norun("tasqx done 1", "completes; spawns the next recurrence if any"),
            ex_norun("tasqx done 1 3", "both or neither, and one `undo` takes both back"),
            ex_norun("tasqx done 44-49", "shows the open ones, and asks"),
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
                "self-report the turn's spend — the primary measurement channel",
            ),
        ],
        notes: &[
            "`3-6` and a filter take the open tasks in them; a filter that names a status takes those. The tasks are shown first, and only a `y` changes them. `--yes` leaves out the question; without a terminal or with `--json` it is needed. A task that changed while the question was open stops all of it. `done +2` is task 2, and `done '(+2)'` is every task with the tag `2`.",
            "A task whose dependencies are still open is refused, naming them. \
             --force completes it anyway; the override lands on the done event and \
             `tasqx report --outcomes` counts it under FORCED. Cancelling a \
             blocked task needs no flag.",
            "The correlation, --tool, --model and *-tokens flags are for one task; with several they are refused. The correlation flags carry the same meaning as on `start`, and are \
             recorded per occurrence: a task can start and finish many times, and \
             attribution pairs the two events of one interval.",
            "--tool/--model and the four *-tokens flags are the self-report channel: any present token count records a measurement, attributed to \
             --tool (or --client if --tool is omitted). --tool/--model alone, with no \
             count, still land on the completion event. Skip all of them and the \
             JSON response for one task carries a tokens_hint explaining what was not recorded, \
             for an agent to read; the terminal prints no line for it.",
        ],
        see_also: &["cancel", "reopen", "start"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "cancel",
        aliases: &["delete", "del", "rm"],
        method: "task.cancel",
        summary: "Cancel one or more tasks.",
        usage: "tasqx cancel <ref…|range|filter> [--yes] [--holder ID] [--force-claim]",
        examples: &[
            ex_norun("tasqx cancel 1", "a cancelled dependency releases its dependents"),
            ex_norun("tasqx cancel project:web +old", "shows the open ones, and asks"),
            ex_norun("tasqx delete 1", "same thing — tasqx has no hard delete; reverse it with `reopen`"),
        ],
        notes: &[
            "A range or a filter is read as by `done`, and asks first.",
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
            "Each row names the tool that filed it — the `client` an MCP add records — and the task it was found on (`--discovered-from`, a `derived_from` link). Settle each with `accept`, `decline` or `duplicate`. `tasqx list status:triage` is the same set as a table.",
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
            "A future `wait` or `scheduled` still holds it in backlog. `tasqx undo` puts it back in triage. A task not in triage exits 5.",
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
            "`tasqx undo` puts it back in triage; the reason note stays. A task not in triage exits 5.",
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
            "The proposal is cancelled, its notes move to the original (as `annotate --move` would) and a `duplicates` link joins the two. `tasqx undo` does not take it back: the newest event is the link, which it refuses by name.",
        ],
        see_also: &["triage", "accept", "decline"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "undo",
        aliases: &["u"],
        method: "event.revert + event.steps",
        summary: "Take back your last step, and the one before it when you run it again.",
        usage: "tasqx undo [STEP | --list [--limit N]]",
        examples: &[
            ex_norun("tasqx undo", "takes back your last step, and says which one"),
            ex_norun(
                "tasqx untag 42 api && tasqx undo",
                "the tag comes back off the shelf",
            ),
            ex_norun("tasqx undo --list", "the last steps, whose they are, and which ones can go back"),
            ex_norun("tasqx undo 412", "takes back step 412 and leaves the later ones"),
        ],
        notes: &[
            "A step is everything one command changed, and it goes back as a whole or not at all. Run `undo` again to go one step further back. Only your own steps count. `undo` skips an agent's without a word; one goes back when you name its number from `undo --list`.",
            "Fifteen operations are undoable — `add`, `start`, `done`, `cancel`, `modify`, `tag`, `stop`, `untag`, `undep`, `annotate`, `annotate --edit`, `annotate --move`, `adjust`, `accept` and `tokens add --correct`. Every other one exits 5 naming itself and the verb that does take it back (`claim` -> `tasqx release`, `archive` -> `tasqx unarchive`).",
            "Undoing a `done` puts the task back in the status it left, takes a running interval back off the total, and reopens the criteria the completion proved. A recurring task's next instance is removed with it when nothing has touched that instance; if it was touched, or the completion recorded a token measurement, undo refuses and says which. Undoing a `cancel` restores the status it left. Undoing a `modify` puts back every field it changed, and the answer lists them; a `modify` or `tag` recorded by an older tasqx did not note what it replaced, so undo refuses those and says so.",
            "Undoing an `add` cancels the task; it does not delete it. Its notes, checks, tags and dependencies stay on it: `tasqx list status:cancelled` finds it, and `tasqx reopen <ref>` brings it back whole. Its number and its project stay too. It refuses when somebody else runs a timer on the task or claims it, when a proposal was accepted, or when another task depends on it.",
            "Undoing an `annotate` removes the note for good, as `tasqx unannotate` does: its text goes from the history and from every export, and the answer shows it one last time. Your own store keeps the text for `tasqx redo`, until that brings it back or until `tasqx unannotate 42 <id>` with the note's full id, which `--json` prints. It goes from your other computers at the next sync.",
            "Undo APPENDS: the event it reverses stays in the log and a new `undo` event lands behind it, so `tasqx chart` and the audit trail read `X happened, then it was undone`.",
            "A step does not go back when a later one changed the same field, tag, note or clock. `due`, `scheduled`, `wait` and `remind` count as one field here, so a later `wait` stops an earlier `due`. Exit 5 names the later step. A change that was itself undone is not in the way.",
            "`tasqx redo` brings back what the last `undo` took back. `undo` itself never takes back an undo.",
            "What a sync, an import or an older tasqx changed is not a step. A plain `undo` looks past it, and the last line says that it did; `undo <number>` does not say so. If it changed the same field as your step, `undo` refuses, and an import can stop any step on the tasks it wrote.",
            "It takes back the last RECORDED step, which is not always the last command you typed. A command that changed nothing records nothing — `tasqx undep 1 2` where no such edge exists, or `tasqx start` on a task already running — so `undo` reaches past it to the step before. That is why the answer names what it undid: read it before assuming it hit what you were aiming at.",
            "Undoing a `start` stops the timer and counts no time. The timer that the start had stopped runs again; if you run another one since, undo refuses. It also refuses a `start` that took, renewed or ended a claim, because undo changes no claim: run `tasqx stop`, and then `tasqx release`, or `tasqx claim` for a claim that `--force-claim` ended.",
            "`undo` never skips a step by itself. When your last one is outside the undoable fifteen, such as a `reopen`, it refuses and gives the number of your step before that one, if it can go back: `tasqx undo <that number>`.",
        ],
        see_also: &["redo", "untag", "undep", "reopen", "history"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "redo",
        aliases: &[],
        method: "event.redo",
        summary: "Do again what your last `undo` took back, and go on when you run it again.",
        usage: "tasqx redo",
        examples: &[
            ex_norun("tasqx redo", "brings back what your last undo took back"),
            ex_norun("tasqx undo --list", "the undo that `redo` takes now has `redo` in the last column"),
        ],
        notes: &[
            "After three undos, three redos bring the steps back in the order you made them. Something new that you change ends that: then exit 4 says there is nothing to redo. What an agent changes does not end it. It is only in the way when it changed the same field, tag, note or clock, and then exit 5 names its step.",
            "A redo runs the command again now, with the values it had then. A redone `done` is completed now, a redone `start` starts the clock now, and a redone `stop` counts up to now. It is a step of its own, so `undo` takes it back again.",
            "A step comes back exactly as it was, or not at all, and then exit 5 says why. That is so for a `done` that passed checks, because the log does not keep their evidence, and for a later change on a note or a next task that a redo made anew. A redone `add` opens the task it had cancelled. A redone `done` of a repeating task makes its next task again, once.",
            "The text of an undone note comes back from this store only, as a new note with a new id, and the next sync takes it to your other computers. After `tasqx unannotate` with the old id there is no text left to bring back.",
            "`redo` changes no claim and stops no timer that the step did not stop. It refuses instead.",
        ],
        see_also: &["undo", "history"],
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
            "One row per recorded event: when, the operation, what it changed, and who did it when the caller said. Nothing is ever removed from the log, so an undone change reads as the change and then the `undo` that took it back, and `adjust --reason` and `reopen` show here too.",
            "It shows the newest 50 events unless `--limit` says otherwise; a full page ends with a line saying so. `--json` prints the `event.list` result as it came.",
        ],
        see_also: &["undo", "show", "adjust"],
        topic: Topic::Capturing,
    },
];
