//! Reading one task and working on it: start, stop, claim, release and adjust.

use super::super::record::{ex, ex_norun, ex_norun_plain};
use super::super::{CmdDoc, Topic};

pub(super) const WORKING: &[CmdDoc] = &[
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
];
