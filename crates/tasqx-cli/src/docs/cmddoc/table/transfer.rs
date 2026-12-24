//! Tokens, export and import, and sync.

use super::super::record::{ex, ex_norun, ex_norun_plain};
use super::super::{CmdDoc, Topic};

pub(super) const TRANSFER: &[CmdDoc] = &[
    CmdDoc {
        verb: "tokens",
        aliases: &[],
        method: "tokens.recompute + token.add",
        summary: "Record token spend after the fact, or repair stored attribution.",
        usage: "tasqx tokens recompute [--apply] | tasqx tokens add <ref> [--total N] [--in N] \
                [--out N] [--cache-read N] [--cache-creation N] [--tool TOOL] [--model MODEL] \
                [--correct] [--holder NAME]",
        examples: &[
            ex_norun(
                "tasqx tokens add 602 --total 37898",
                "a count that arrived after completion, as one unsplit number",
            ),
            ex_norun(
                "tasqx tokens add 602 --in 18400 --out 2600 --tool claude-code",
                "the same, split",
            ),
            ex_norun(
                "tasqx tokens add 602 --total 37898 --correct",
                "the right number, in place of the wrong one you added before",
            ),
            ex("tasqx tokens recompute"),
            ex_norun(
                "tasqx tokens recompute --apply",
                "write the repair, after reviewing the dry-run delta",
            ),
        ],
        notes: &[
            "`add` records a self-report at confidence `medium` — what `done`'s token flags record, for a count that arrives later. `--total` is one unsplit number, kept apart from the four buckets and counted in full by a budget; give it alone or give the split flags, never both.",
            "Counts add up, so a second `add` does not correct a wrong first one; `--correct` does. It replaces every self-report of yours on the task with this one, so give the total of all you spent on it, not of the last turn; `tasqx history` shows both numbers. Measured counts and those of another holder stay. An agent's connection is its own holder: `--holder NAME` corrects a count it reported. `--correct` exits 5 when you have no count there, and names who does.",
            "A bare `tasqx tokens recompute` prints the per-task delta and writes NOTHING; `--apply` is the explicit opt-in for the one verb in the API built to delete measurement rows.",
            "The pass runs two phases: rewrite the rows whose samples more than one task's window claims (`source=log-parse` only, self-report/OTLP never touched), and downgrade confidence to `low` for any task whose transcript is gone; then locate the transcript of every done Claude Code task with no measured (log-parse or OTLP) row and append a HIGH measurement if found. Tasks it cannot measure — no transcript found, or every sample contested — are reported as `skipped`.",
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
        notes: &["Canonical JSON; a filtered export trims edges leaving the set and reports `dropped_dependencies`.",
                 "The document carries `projects` and `default_project` too, so a restore gives back the store and not only its tasks.",
                 "A filter narrows `projects`/`docs`/`links`/`events` to what the exported tasks need — an unfiltered export still carries all of them; `--include-unscoped` widens a filtered one back to docs with no project.",
                 "The document carries the graph's explicit links too, so a restore gives back the edges and not only the nodes; a filtered export keeps a link only when BOTH its ends are in it, and counts the rest as `dropped_links`.",
                 "What a round trip leaves out is counted, never silent: `--out` names `removed_annotations` (a removed note's tombstone; its removal event travels), `skipped_events` (the bookkeeping a past import wrote about itself) and `dropped_events`, which on an unfiltered export is a removed doc's history before its removal. The first two stay out of the document, which would otherwise change on every import. A restore's own bookkeeping comes back as `events_logged`, and exporting the restored store gives the same document."],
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
        notes: &["A task whose number a DIFFERENT task here already holds keeps its id and takes the next free one; every move is printed and reported as `renumbered`. A task this store already holds keeps the number it has here. Quick-capture notes go by the same rule, printed with their first words and reported as `notes_renumbered`.",
                 "A memory doc whose `source` a DIFFERENT doc here already holds merges onto that doc rather than being refused: the stored id is kept, the later `modified` wins the text, and every merge is printed and reported as `docs_merged`.",
                 "Links are restored after everything they point at, counted in `links_imported`; a link naming an end neither the document nor this store holds refuses the whole import by name.",
                 "`--dry-run` runs the whole import against this store and rolls it back: every renumbering, merge and refusal prints exactly as a real import would, and the run ends with `nothing was written`.",
                 "`--merge` folds a second live store in rather than restoring over this one: a task this store already holds keeps its own annotations, checks, tags and edges and takes the payload's beside them, its `_rev` guard is skipped, and each of its fields follows the side whose event last wrote it, while tracked time from both sides adds up — one line per task names the fields that differed and where each came from, reported as `merged`. Without it the payload replaces a known task's child rows wholesale, which is what a restore wants.",
                 "A project this store already knows keeps its own non-empty description over the payload's — a project carries no `modified` stamp, so there is no later-wins call to make — reported as `project_description_conflicts`. `archived` is still taken from the payload either way.",
                 "Two stores that both completed one recurring task each spawned its next occurrence. With or without `--merge`, two tasks sharing their predecessor and dates fold into the older: it takes the other's notes, checks, tags and edges, the status of whichever copy changed it last and the tracked time of both copies' histories, and the fold is printed and reported as `deduplicated`."],
        see_also: &["export", "api"],
        topic: Topic::JsonApi,
    },
    CmdDoc {
        verb: "sync",
        aliases: &[],
        method: "store.import + store.export",
        summary: "Sync this store with its remote: pull, merge, push.",
        usage: "tasqx sync [--status] | tasqx sync setup [<connector>] [--set KEY=VALUE]... | \
                tasqx sync join [<join-code>]",
        examples: &[
            ex_norun(
                "tasqx sync setup",
                "offers the OneDrive, Dropbox and iCloud Drive folders on this computer",
            ),
            ex_norun(
                "tasqx sync setup dir --set path=/mnt/share/tasqx",
                "a shared folder as the remote",
            ),
            ex_norun("tasqx sync setup r2", "a Cloudflare R2 bucket; asks for each setting"),
            ex_norun("tasqx sync join", "on the first computer: show the join code of its R2 setup"),
            ex_norun(
                "tasqx sync join <join-code>",
                "on the other one: asks for the R2 secret and the passphrase",
            ),
            ex_norun_plain("tasqx sync"),
            ex_norun_plain("tasqx sync --status"),
            ex_norun(
                "tasqx config set sync.automatic true",
                "let a running `tasqx daemon` sync by itself",
            ),
        ],
        notes: &["`sync setup` without a connector asks. One key picks a OneDrive, Dropbox or iCloud Drive folder found on this computer, `p` another folder, `r` R2. tasqx makes its own folder, `tasqx-sync`, in a cloud folder and shows the path before it writes. For a new copy it proposes a passphrase of six random words, or takes your own; keep it, because without it nobody can read the copy. A folder that holds a tasqx copy is marked, one key joins it, and setup asks for its passphrase. That passphrase is tried on the copy first: a wrong one is asked for again, and nothing is saved. A copy that is not completely downloaded is waited for, a minute at most, and then refused with the reason. Without a terminal, name the connector and pass `--set`.",
                 "`sync join <join-code>` sets up R2 with the join code of another computer. The code holds the account ID, the bucket, the Access Key ID and the object key, and no secret: you type the R2 secret and the passphrase, which are tried on the copy before anything is saved. tasqx shows where a code leads and asks before it uses it. Capitals, dashes and spaces do not matter, and a mistyped code is refused. A code does not expire. `sync join` without a code shows the one of this computer. Without a terminal, put the secrets in `TASQX_SYNC_SECRET_ACCESS_KEY` and `TASQX_SYNC_PASSPHRASE`. A folder needs no code.",
                 "One remote per store. The remote is a connector, `tasqx-remote-<name>` on PATH; `sync setup` asks it what it needs, hands it your answers, and once it accepts them records its name in `<store>.sync.json` beside the store — never in config.toml, so two stores can sync to two remotes. The connector keeps its own settings and secrets; tasqx keeps none.",
                 "A secret field is never taken from `--set`, which shell history and `ps` would keep: answer it at the prompt, which does not echo, or put it in `TASQX_SYNC_<KEY>` (the key upper-cased, e.g. `TASQX_SYNC_SECRET_ACCESS_KEY`), read once and never stored.",
                 "Every snapshot is encrypted before the connector sees it (XChaCha20-Poly1305 under an Argon2id key), so a folder or a bucket only ever holds ciphertext. Your own passphrase is asked for twice at a prompt that does not echo, or read from `TASQX_SYNC_PASSPHRASE`; never `--set`. Every machine syncing with the remote needs the same one. It is kept in `<store>.sync.key` beside the store, readable by you alone, and `sync --status` says whether one is set. A snapshot that is not encrypted, or will not open with this passphrase, stops the sync before anything is merged.",
                 "`sync` pulls every snapshot the remote holds and merges each into this store exactly as `import --merge` does, then pushes the result back. When another machine pushed in between, it starts over from the pull, three attempts at most; what it merged stays merged either way.",
                 "A task whose number a different task here already holds takes another one, as with `import`, and `sync` names it: old number, title and new number. It prints ten at most, then how many more; `--json` holds them all, as `renumbered`. A quick-capture note that takes another number is named by its first words (`notes_renumbered`), and a recurring task's number that was folded away by the one that was kept (`deduplicated`), as `import` says them. Each line names the number that opens the task or note when it is printed; `taken: false` on an entry says that nothing has its old number any more. `sync --status` keeps the last sync that changed a number and its day, and `sync --status --json` lists all of it. A sync that failed or was stopped stays on record: the next one adds to it and prints only what is new.",
                 "Nothing is pushed when the remote already holds exactly this store. The last version synced and when are kept in the same `<store>.sync.json`, written only once the remote holds this store.",
                 "`sync.automatic` lets the daemon run `sync` by itself; it is off until you turn it on, with `y` at the end of `sync setup` and `sync join` or with `config set`. It works only while `tasqx daemon` runs, which neither tasqx nor the desktop app starts for you. It syncs 10 seconds after the last change, 2 minutes after the first of a long row, and every 5 minutes for what other computers sent, and downloads the whole copy each time. A failure is tried again after 5, 10, 20 and then every 30 minutes; one that only you can solve, such as a wrong passphrase or settings that lead to another place than before, waits until you sync or set up again. A `tasqx sync` you run goes first, and waits for one that is already sending. `sync --status` shows whether it is on, when it last ran, what it did, and why it failed; its `--json` has that as `automatic`.",
                 "Through a daemon the merge goes through the daemon, the store's one writer, and the sync state sits beside the daemon's store. The snapshot travels to it as a file path, not inline, so a store of any size syncs."],
        see_also: &["import", "export"],
        topic: Topic::JsonApi,
    },
];
