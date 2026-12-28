//! What the Task page says beyond its fields: how a task moves, and how its
//! urgency is scored.

use tasqx_core::urgency::{AGE_CAP, AGE_PER_DAY, DUE_RAMP_DAYS, DUE_WEIGHT, PRIORITY_TERMS};

use crate::docs::cli_ref::screen_cmd;
use crate::docs::grid;
use crate::docs::parts::{describe, h2, p, pre_plain};
use crate::docs::term::term_screen;

/// The status machine, as `engine/task/` enforces it. `triage` (D238) sits
/// above the box: a proposal that `task.triage` accepts into it or cancels.
/// `backlog` and `pending` are one box because every write that stores `pending` — stop,
/// the D6 auto-stop, reopen — is read back through `effective_status`, so no
/// arrow may end in `pending` alone (PR #56 review). A raw string, so
/// the first line keeps its indentation (a `"\` continuation strips it).
pub(super) const LIFECYCLE: &str = r"
                          task.add
                              │
            status: triage    │
          ┌───────────────────┤
          v                   │
   ┌─────────────┐            │
   │   triage    ├─ accept ──>│
   └─────────────┘            │
     decline, duplicate:      │
     to cancelled             │
 ┌─ open ─────────────────────┼─────────────────────────────┐
 │                            v                             │
 │  ┌────────────────────────────────────────────────────┐  │
 │  │ backlog  while a future wait or scheduled date     │  │
 │  │          holds it                                  │  │
 │  │ pending  otherwise — the clock and task.modify     │  │
 │  │          move a task between the two               │  │
 │  └────────────────────────────────────────────────────┘  │
 │     │                  ^                          ^      │
 │     │ task.start       │ task.stop, or            │      │
 │     │ (pending only)   │ another task.start       │      │
 │     v                  │ without keep             │      │
 │  ┌──────────────────────────┐                     │      │
 │  │          active          │                     │      │
 │  └──────────────────────────┘                     │      │
 └────────────┬──────────────────────┬───────────────┼──────┘
              │ task.done from       │ task.cancel   │
              │ pending or active    │ from any      │
              │                      │ open status   │
              v                      v               │
         ┌─────────┐           ┌───────────┐         │
         │  done   │           │ cancelled │         │
         └─────────┘           └───────────┘         │
              │                      │               │
              └──────────────────────┴───────────────┘
                            task.reopen";

const STATUSES: &str = "\
A task has six statuses. Four are open: `triage`, `backlog`, `pending` and `active`. Two are \
closed: `done` and `cancelled`. Each arrow names the method that makes the move.";

/// Paragraphs, with a blank line between them.
const MOVES: &str = "\
`triage` holds a proposal. `task.add` with `status: \"triage\"` files one, and no clock moves it. \
It is outside `@working`, `task.next` and the urgency ranking, but it still blocks the tasks that \
depend on it. `task.start` and `task.done` refuse it. `task.triage` settles it: `accept` moves it \
into the box, and `decline` and `duplicate` cancel it.

`backlog` and `pending` are read against the clock. A task is in `backlog` while its `wait` or \
`scheduled` date is in the future, and in `pending` once neither is. So a task you add, stop or \
reopen with a future date is in `backlog`. The clock never moves an `active`, `done` or \
`cancelled` task.

`task.start` stops the task that was running, unless you send `keep`. It is refused when it \
names an `actor` and another named actor's clock is running. A task whose claim is still live is \
never stopped by somebody else's start.

`event.revert` takes back the newest change: a start, a stop, an accepted or declined proposal, a cancel. \
Of an `add` it makes a `cancelled` task. \
`task.reopen` puts a cancelled proposal back in `triage`, and any other closed task in the box.";

/// Trusted markup, for its link.
const BLOCKED: &str = "\
<strong>Blocked</strong> is not a status. It is the \
<a href=\"#obj-dependency\"><code>blocked</code></a> flag, true while an open task waits on a task \
that is not closed. <code>task.done</code> refuses a blocked task unless you send \
<code>force</code>.";

pub(super) fn lifecycle() -> String {
    let moves: String = MOVES.split("\n\n").map(|text| p(&describe(text))).collect();
    [
        h2("obj-task-lifecycle", "Lifecycle"),
        p(&describe(STATUSES)),
        pre_plain(LIFECYCLE.trim_start_matches('\n')),
        moves,
        p(BLOCKED),
    ]
    .concat()
}

pub(super) fn urgency() -> String {
    let above = p(
        "<code>urgency</code> is one fixed sum of three terms, rounded to one decimal. \
         You cannot change the weights.",
    );
    let below = p(
        "<code>tasqx why</code> prints the terms for one task. <code>task.get</code> \
         with <code>explain: true</code> answers them as \
         <a href=\"#obj-task-fields\"><code>urgency_breakdown</code></a>.",
    );
    [
        h2("obj-task-urgency", "Urgency"),
        above,
        urgency_terms(),
        below,
        term_screen(&screen_cmd("why"), "why"),
    ]
    .concat()
}

fn urgency_terms() -> String {
    let priority: Vec<String> = PRIORITY_TERMS
        .iter()
        .map(|(name, _, w)| format!("<code>{name}</code> {w:.1}"))
        .collect();
    let due = format!(
        "{DUE_WEIGHT:.0} once the due date is reached or past. Before that \
         {DUE_WEIGHT:.0} × (1 − days left ÷ {DUE_RAMP_DAYS:.0}), and never below 0: a date more \
         than {DUE_RAMP_DAYS:.0} days away adds nothing. No due date, 0."
    );
    let age = format!("{AGE_PER_DAY} per day since <code>created</code>, at most {AGE_CAP:.1}.");
    let row = |term: &str, score: String| vec![term.to_string(), score];
    let rows = [
        row("Priority", priority.join(", ")),
        row("Due date", due),
        row("Age", age),
    ];
    grid::table(&["Term", "Score"], &rows)
}
