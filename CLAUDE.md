# Working on tasqx

Read [`CONTRIBUTING.md`](CONTRIBUTING.md) first. It holds the layout, the
gates, the things that fail the build for non-obvious reasons, the commit style
and the test-first rule, and all of it applies to you. `DESIGN.md` is the spec
and carries the decision log (§12); when anything disagrees with it, it wins.

This file is only what is specific to working here as an agent.

## Before you say something is done

The commands are in `CONTRIBUTING.md`, "Gates".

- While building: `cargo test -p <crate> <module>`.
- Once, before a PR is ready: formatting, Clippy with `-D warnings`, the size
  limits, and the tests of the changed crates with `--no-fail-fast`. For
  `apps/tasqx-desktop`: typecheck, lint and the tests of the changed screens.
- The full suite runs in CI on the PR. Do not run it yourself, except before a
  release.

`.claude/gate.sh` runs the quick checks as a Stop hook on what is not committed
yet, but do not treat the hook as the check. If you could not run a check, say
so; do not report green.

## Dev builds never touch the real store

The installed `tasqx` is doing real task tracking. A dev build
(`target/debug/tasqx`, `cargo run`) must carry both `TASQX_DB=<scratch>/tasks.db`
and `--no-daemon` inline in the same command, because every shell call is fresh.
`.claude/guard.sh` refuses the call otherwise.

The installed binary is a build of this tree. After changing anything under
`crates/`, `cargo install --path crates/tasqx-cli --force` makes it reflect your
edits.

## Rust

These add to `CONTRIBUTING.md`, which has the size limits and says how
`unreachable_pub` treats an internal `pub`.

- Organise modules by domain. Keep items private by default, use `pub(crate)`
  when needed, and reserve `pub` for the intended API.
- Keep `main.rs` and `lib.rs` thin: wiring, module declarations and public
  exports.
- Use enums and newtypes to make invalid states impossible to represent.
- Return `Result` for expected failures and propagate with `?`. Add context
  where it helps diagnosis. Use `unwrap` only in tests, and `expect` only for an
  invariant its message explains.
- Borrow when the function only reads. Do not add `.clone()` just to satisfy the
  borrow checker; reconsider ownership first.
- Use concrete types until a second real use needs a trait or generic. Write a
  macro only when functions and generics cannot do the job.
- Use iterator chains while they read as simple steps. Use a loop or named
  function when closures grow.
- Keep `unsafe` minimal, behind a safe interface, with a `// SAFETY:` comment
  that explains why it is sound.
- Keep short unit tests inline. Move longer ones to a sibling `tests.rs` module,
  and test public behaviour in `tests/`.
- Fix a size violation by splitting on responsibility. Do not add `allow` or
  `expect` for a size lint, raise a limit, or add or raise a baseline entry,
  without the owner's approval. The PR label `size-approved` stands for that
  approval; an agent never sets it. A listed function may move to another file
  without it, as long as it does not grow. The checks:
  `cargo test -p tasqx-core --test size_limits`, `npm run lint:size` in
  `apps/tasqx-desktop`, and `scripts/size-baseline-delta.sh` against
  `origin/main`.

## Task tracking

Work is tracked in tasqx itself.
No `TODO.md`, no checklists, plans or session notes committed to the repo; they
are what the tasqx backlog and its annotations are for.

## One task, one branch, one builder, one review

Each task gets its own feature branch, `task/<id>-<slug>`, cut from `main`.
A builder agent does the implementation on that branch. When it finishes,
review the branch diff on correctness, and send the findings back to the
builder until the diff is clean and the checks before a PR pass. Then merge it to
`main` without asking first: this rule is standing permission for that merge.
`main` requires a PR and the twelve CI checks, but nobody waits on them: push the branch,
`gh pr create`, then `gh pr merge --auto --rebase`, and move straight on to the
next task.
GitHub merges it when the checks pass. At the next task boundary, check the
previous PR: a failed check or a Qodo comment worth acting on goes back to a
builder on that branch; the rest is advisory and needs no reply.

## Docs are public

This repository is public. Everything under `docs/` is read by users or
maintainers: `docs/wiki` and `docs/guides` for users, `docs/maintainers` for
people running the project. Do not add research notes, review reports, specs or
implementation plans as files — record the ruling in `DESIGN.md` §12 and the
working detail in tasqx annotations.
