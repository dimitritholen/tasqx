//! What hangs on a task: notes, tags and dependencies.

use super::super::record::{ex_norun, ex_norun_plain};
use super::super::{CmdDoc, Topic};

pub(super) const ATTACHED: &[CmdDoc] = &[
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
