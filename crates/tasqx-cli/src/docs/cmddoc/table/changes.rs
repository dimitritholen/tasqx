//! Changing a task: finishing, triage, undo, history, notes, tags and dependencies.

use super::super::record::{ex, ex_norun, ex_norun_plain};
use super::super::{CmdDoc, Topic};

pub(super) const CHANGES: &[CmdDoc] = &[
    CmdDoc {
        verb: "done",
        aliases: &["d", "x", "complete"],
        method: "task.done",
        summary: "Complete one or more tasks.",
        usage: "tasqx done <ref…> [--force] [--holder ID] [--force-claim] [--client TOOL] [--session-id ID] \
                [--transcript-path PATH] [--tool TOOL] [--model MODEL] \
                [--input-tokens N] [--output-tokens N] [--cache-read-tokens N] \
                [--cache-creation-tokens N] [--total-tokens N]",
        examples: &[
            ex_norun("tasqx done 1", "completes; spawns the next recurrence if any"),
            ex_norun("tasqx done 1 3", "both or neither, and one `undo` takes both back"),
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
        usage: "tasqx cancel <ref…> [--holder ID] [--force-claim]",
        examples: &[
            ex_norun("tasqx cancel 1", "a cancelled dependency releases its dependents"),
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
            "Undoing an `annotate` removes the note for good, as `tasqx unannotate` does: its text goes from the history and from every export, and the answer shows it one last time. Your own store keeps the text for a later redo, until `tasqx unannotate 42 <id>` with the note's full id, which `--json` prints. It goes from your other computers at the next sync.",
            "Undo APPENDS: the event it reverses stays in the log and a new `undo` event lands behind it, so `tasqx chart` and the audit trail read `X happened, then it was undone`.",
            "A step does not go back when a later one changed the same field, tag, note or clock. `due`, `scheduled`, `wait` and `remind` count as one field here, so a later `wait` stops an earlier `due`. Exit 5 names the later step. A change that was itself undone is not in the way.",
            "There is no redo, and `undo` never takes back an undo.",
            "What a sync, an import or an older tasqx changed is not a step. A plain `undo` looks past it, and the last line says that it did; `undo <number>` does not say so. If it changed the same field as your step, `undo` refuses, and an import can stop any step on the tasks it wrote.",
            "It takes back the last RECORDED step, which is not always the last command you typed. A command that changed nothing records nothing — `tasqx undep 1 2` where no such edge exists, or `tasqx start` on a task already running — so `undo` reaches past it to the step before. That is why the answer names what it undid: read it before assuming it hit what you were aiming at.",
            "Undoing a `start` stops the timer and counts no time. The timer that the start had stopped runs again; if you run another one since, undo refuses. It also refuses a `start` that took, renewed or ended a claim, because undo changes no claim: run `tasqx stop`, and then `tasqx release`, or `tasqx claim` for a claim that `--force-claim` ended.",
            "`undo` never skips a step by itself. When your last one is outside the undoable fifteen, such as a `reopen`, it refuses and gives the number of your step before that one, if it can go back: `tasqx undo <that number>`.",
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
            "One row per recorded event: when, the operation, what it changed, and who did it when the caller said. Nothing is ever removed from the log, so an undone change reads as the change and then the `undo` that took it back, and `adjust --reason` and `reopen` show here too.",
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
             verbatim; so does a bare `tasqx annotate <ref>` when stdin is a pipe. On a \
             terminal a bare `annotate <ref>` opens `$VISUAL` or `$EDITOR` (else `vi`); an empty \
             or unchanged file stores nothing. Empty stdin is refused. A note that is just `-` \
             can no longer be written as an argument. `--edit` takes the same forms, the editor \
             pre-filled with the note's current text.",
            "A note is named by its full id, a unique prefix of 8+ characters, or the `[n]` \
             position `tasqx show` prints beside it, oldest first. A prefix shared by \
             two notes exits 5 and lists them; notes written within about a minute share \
             their first eight characters, so the position is the short way.",
            "Wrote something you shouldn't have? `tasqx unannotate <ref> <annotation>` \
             scrubs it — there is no other way back.",
            "Put it on the wrong task? `--move <annotation> --to <task>` sends the note \
             there with its id, text and timestamp, and `tasqx undo` puts it back.",
            "Wrote something wrong? `--edit <annotation>` replaces that note's text in \
             place: its id, timestamp and position stay, so a corrected first note \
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
            "A HARD delete: the text is overwritten in the store, not merely hidden — \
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
        summary: "Attach tags to one or more tasks.",
        usage: "tasqx tag <ref…> <tag…>",
        examples: &[
            ex_norun("tasqx tag 1 api release", "two tags, one call"),
            ex_norun("tasqx tag 1 +api", "the leading + is optional — same tag either way"),
            ex_norun("tasqx tag 1 3 +2026", "two tasks; a tag of digits needs its +"),
        ],
        notes: &[
            "A tag is written the same way here as in `add`/`modify` sugar: `+api` and `api` name one tag, and duplicates collapse.",
            "Re-adding a tag the task already has is not an error — the answer for one task is its resulting tag set. Several tasks change as one step, or none does.",
        ],
        see_also: &["untag", "modify", "list", "show"],
        topic: Topic::Capturing,
    },
    CmdDoc {
        verb: "untag",
        aliases: &[],
        method: "tag.remove",
        summary: "Remove tags from one or more tasks.",
        usage: "tasqx untag <ref…> <tag…>",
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
];
