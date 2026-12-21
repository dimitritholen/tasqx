//! Checks, git, briefs, reports, charts and themes.

use super::super::record::{ex, ex_norun};
use super::super::{CmdDoc, Topic};

pub(super) const READING: &[CmdDoc] = &[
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
];
