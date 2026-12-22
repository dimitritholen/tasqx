# Mutation testing

A green test suite tells you the tests **ran**. It does not tell you they would
have **noticed** if the code were wrong. Mutation testing answers the second
question: it edits the source in small, plausible ways — flips a `<` to `<=`,
deletes a `!`, makes a function return a constant — and reports every edit the
suite still accepted.

That report is the useful artefact. An edit nobody caught is a piece of
behaviour nothing asserts.

## Why this repo bothers

Three times in one week a change here shipped with a fully green suite and a
hand-run mutation pass found a real gap:

- a CLI flag could be severed from its only consumer;
- `backlog` could be dropped from two generated SQL `IN` lists, so a reminder on
  a waiting task would silently never fire;
- a test had stopped running entirely.

All three share a shape: the failure is **silent**. Nothing crashes, nothing
turns red — a user just gets a plausible-looking answer to a question they did
not ask. That is the class of bug mutation testing catches and review does not,
which is why it is now a config file instead of somebody's shell history.

## Running it

```sh
cargo install cargo-mutants     # once
cargo mutants                   # scope + timeouts come from .cargo/mutants.toml
```

A bare `cargo mutants` is the whole command — `.cargo/mutants.toml` carries the
scope, the timeouts, and `cap_lints`. Useful variations:

```sh
cargo mutants --list                       # what would be tested, without testing it
cargo mutants --jobs 6                     # parallelise (time on your own box)
cargo mutants --file crates/tasqx-core/src/filter/parser.rs   # one file while iterating
cargo mutants --in-place                   # skip the tree copy; faster, dirties the tree
```

Results land in `mutants.out/`, with `missed.txt`, `caught.txt`, `timeout.txt`
and `unviable.txt` broken out.

**Exit codes 2 and 3 are reports**, not failures: mutants survived, or some timed
out. That is why the CI job (below) is not a gate.

### The weekly sweep in CI

`ci.yml` runs the sweep every Monday, and by hand with
`gh workflow run ci.yml --ref <branch>`, which starts the other CI jobs too. It
is split into shards (`cargo mutants --shard`), because one job needs hours. The
job `cargo-mutants summary` adds them up:

- When every shard finished, its last line is the result, in the shape
  `cargo mutants` prints. The survivors are listed above it.
- When one did not, it prints `NOT A RESULT` with the shards and the reason, and
  is red. There is no count to quote then. The run itself stays green, so look
  at this job.

Each shard uploads its `mutants.out` as `mutants-report-<n>`, kept for seven days.
To add up downloaded reports yourself:

```sh
gh run download <run> -p 'mutants-report-*' -D reports
scripts/mutants-summary.py reports 10      # the number of shards
```

### Scope, and why it is narrow

cargo-mutants rebuilds and reruns the suite **once per mutant**. Measure the
full workspace's source size with
`git ls-files 'crates/*/src/*.rs' | xargs wc -l`; running across all of it is
not affordable as a routine check. The scoped set is four modules — preview its
mutants with `cargo mutants --list`, and check
[the sweep below](#known-surviving-mutants) for the last dated count and CI
wall clock, stated once in the one place that is dated, because the copy of
the figure that used to sit here outlived the sweep it came from.

The four modules — `types.rs`, `filter.rs` with `filter/`, `remind.rs`, `urgency.rs` — were
chosen because they are small, pure, heavily depended on, and they fail quietly.
`.cargo/mutants.toml` explains the inclusion of each and what was deliberately
left out. **Widening the scope has a real, superlinear cost**: measure the wall
clock before you add a file, and prefer running a candidate file ad hoc with
`--file` first.

## Reading the output

| Status | Meaning |
| --- | --- |
| `caught` | A test failed. This is the good outcome — the suite noticed. |
| `MISSED` | Every test still passed. Something is unasserted. **Triage it.** |
| `TIMEOUT` | The mutant made the program hang (usually a loop that stopped terminating). |
| `unviable` | The mutant did not compile. Not a signal; ignore. |

## Triaging a survivor

Every `MISSED` line is one of three things. Decide which **before** writing a
test — roughly half of all survivors do not deserve one.

**1. A real gap.** Behaviour nothing asserts; a bug in this code could ship.
Write a test. State the user-visible failure in its doc comment, per house style
— name the bug, not the mechanism.

**2. An equivalent mutant.** The edit does not change observable behaviour, so
no test could catch it and none should try. Example from this repo:
`remind.rs`'s `spec_to_string` computes `let sign = if *secs < 0 {'-'} else {'+'}` and the
mutant makes it `<=`. Those differ only at `secs == 0`, and the `n == 0` branch
returns a hardcoded `"+0s"` without ever reading `sign`. Leave it. If a class of
equivalent mutants gets noisy, silence it with `exclude_re` in the config **and
a comment saying why** — never by weakening a test.

**3. Uninteresting.** A doc-only or genuinely unreachable path, or a mutant
whose "failure" is loud rather than silent. The `pos += 1` → `pos -= 1` mutants
in `filter/parser.rs` are this: they make the parser loop forever,
and a real version of that bug would hang the CLI visibly rather than returning
a wrong answer quietly.

The trap to avoid: **do not write a test that simply restates the
implementation.** A test asserting `score(...) == breakdown(...).sum()` kills the
mutant and guards nothing. Pin the expected value as a literal instead, so the
test disagrees with the code when the code changes.

## Known surviving mutants

The figures below are a **dated reading of one sweep**, not a standing property
of this repo. Re-derive them from the newest run whenever you touch this
section, and name the run they came from. The previous version of this
paragraph read "160 mutants, 143 caught, 0 missed" off an undated local sweep
and stayed there while the scope grew by dozens of mutants and a survivor
appeared in two consecutive CI sweeps — which is the failure this page's last
line warns about, committed on the page itself.

Last sweep: run 51167041466 on `801cea6` (2026-12-22), started by hand on the
branch that split the sweep into shards. The line below is quoted verbatim from
its `cargo-mutants summary` job; the same line is in the comment on the `mutants`
job in `.github/workflows/ci.yml`, and a test compares the two. The duration is
that of the slowest shard. The ten shards took 19 to 28 minutes each, setup
included, and 3 h 51 m of runner time together.

```text
289 mutants tested in 27m on 10 shards: 1 missed, 272 caught, 16 unviable, 0 timeouts
```

The one missed mutant was a real gap. A test closed it after that sweep (tasqx
#301), so the next one should not report it. The two
equivalent mutants are suppressed via `exclude_re` in `.cargo/mutants.toml` —
legitimate only because they are provably unkillable, not merely hard to test.
Anything that is merely hard to test belongs in this table, not in the config.

The sweep before this one was of 2026-08-03. Its survivor, in `spacing_hint`, was
closed by tests and its code later removed (D210).

There are no timeouts because CI gives each process a memory limit: the parser
mutants that loop forever grow a list while they do, so they abort and count as
caught. A local run has no such limit. There they time out, or use up the
machine's memory first; run `ulimit -v 6291456` in the shell before a sweep on
Linux. What still stands between this sweep and a gate is in the comment on the
`mutants` job in `.github/workflows/ci.yml`.

Locations are given as file plus **function**, and the line numbers this table
used to carry have been dropped rather than refreshed. Every one of them had
rotted: `parse_and` was recorded at `filter.rs:227` when it lived at 824, and the
`pos += 1` row named three sites that had moved and multiplied to five. A line
number in prose is wrong the moment anything above it moves, and it silently
misdirects the next reader instead of failing; a function name can be — and is,
in `tasqx-core`'s `lib.rs` — checked against the source by a test.

| Location | Mutation | Verdict |
| --- | --- | --- |
| `filter/overdue.rs` `overdue_at` | `<` → `<=` on a deadline with a time | **MISSED in the sweep above, closed since (tasqx #301).** A deadline with a time is missed once that instant passes, so a task due at exactly now is not overdue yet. Under `<=` it is, on every surface that reads this rule. No test asked at the exact instant; `a_date_only_deadline_is_due_by_the_end_of_its_day` now does. |
| `filter/parser.rs` `parse_and` | `and` keyword guard → `false` | Equivalent. Without the guard an explicit `and` falls through to `parse_term`, matches no predicate prefix, and becomes `Pred::Always` — the identity of the enclosing `And`. `eval`'s `.all()` is unchanged, and `constrains_status`'s `.any()` reads `Pred::Always` as false either way. |
| `remind.rs` `spec_to_string` | `<` → `<=` | Equivalent. The two operators differ only at `secs == 0`, and that is exactly the input where `sign` is never read: the next lines compute `n = secs.abs()` and return the literal `"+0s"` before `sign` reaches any `format!`. |
| `filter/parser.rs` `parse_or`, `parse_and`, `parse_term` | `pos += 1` → `-=` / `*=` | Uninteresting: caught in CI, where the memory limit aborts it, and a TIMEOUT without that limit. The parser's cursor stops advancing and it loops forever. Non-termination is loud and immediately diagnosable, unlike every other finding here — a test for it would be a hang with a stopwatch. Worth knowing that loop termination rests entirely on monotonic `pos` advance. |

### Gaps earlier sweeps closed

The first sweep found two real gaps, both now fixed and both mutation-verified:

- **`filter/parser.rs` `parse_and`, the significant one.** Deleting the loop's
  break-on-`)` left the whole workspace green. Nothing *evaluated* a parenthesised
  filter — the only paren case in the suite sat inside a `constrains_status`
  assertion, which returns true either way. Without the arm `(a or b) and c`
  reassociates to `a or (b and c)`, so `tasqx list "(+api or +infra) and
  status:done"` would return every `+api` task regardless of status: no error,
  no crash, just a credible table containing exactly the rows the user filtered
  out. Closed by `parentheses_group_rather_than_reassociating`.
- **`filter/matching.rs` `instant_cmp`.** The exact-instant boundary of `due.before:` /
  `due.after:` was unasserted, so both comparisons could silently become
  non-strict. Closed by `due_bounds_are_strict_at_the_exact_instant`.

Neither was found by review, by 299 passing tests, or by adversarial reading.
Both were found by mutation testing. That is the argument for this file
existing.

The sweeps of 2026-08-03 found one more, also closed. Its code and tests are gone
since D210:

- **`filter.rs` `spacing_hint`, the `||` in the suppression guard.** Neither half
  of the condition was tested alone. Under `&&` the guard could never fire, and
  the tool would have advised users to quote a mistyped predicate into a project
  name. Closed by one test per half (tasqx #48).

Keep this table current when the sweep changes — a stale known-survivors list is
worse than none, because it trains people to skim the report.
