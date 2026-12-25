# Contributing to tasqx

Thanks for looking. This file is the practical part: how the repository is laid
out, what has to pass before a change is done, and the handful of things that
fail the build for reasons that are not obvious from the diff.

`DESIGN.md` is the specification and carries the decision log (§12, D1 onwards).
When this file and `DESIGN.md` disagree, `DESIGN.md` wins — and the disagreement
is a bug worth reporting.

## Layout

| Path | What it is |
|---|---|
| `crates/tasqx-core` | The engine: storage, the JSON API (`dispatch::PARAMS` is the method table), the daemon and the MCP server. |
| `crates/tasqx-cli` | The `tasqx` binary: argument parsing, rendering, the TUI screens and the in-binary docs. |
| `crates/tasqx-remote-dir` | Remote connector binary that keeps store snapshots in a local or synced folder (network share, Dropbox, Syncthing). |
| `crates/tasqx-remote-r2` | Remote connector binary that keeps store snapshots in a Cloudflare R2 bucket. |
| `crates/tasqx-scratch` | Test support, never released: a temp folder per test binary. |
| `apps/tasqx-desktop` | The Tauri + React desktop app: its own npm project and separate Cargo workspace (`src-tauri/`), built by `.github/workflows/desktop.yml`. |
| `docs/wiki`, `docs/guides` | User documentation. Drift guards in `crates/tasqx-cli/tests/` check both. |
| `docs/site` | The `tasqx docs` site's own pages (overview, filters, the start of each reference), rendered with the wiki and the guides. |
| `docs/maintainers` | How the project itself is run: terminal house style, mutation testing, dependency policy, the Homebrew tap, building and signing the desktop app. |
| `docs/brand` | The logo: icon, symbol and lockup, as SVG. |
| `scripts/` | Release helpers, installer smoke tests and screen-capture tools. |
| `.claude/` | Claude Code hooks (`gate.sh`, `guard.sh`) with their tests, settings and repo-local skills. |

The files in `docs/brand` are the closed-loop mark (D290): a squared loop that
closes in an arrow. All are path-only SVG on the approved palette (slate
`#101B22`, text `#EBEFF0`, mint `#80E3CE`, and deep teal `#17806D` where mint
would be too faint on a light background).

- `tasqx-icon.svg`: the app icon, a slate rounded square with the mark at 74%
  of its side.
- `tasqx-symbol.svg`: the mark alone in mint and off-white, for dark
  backgrounds, on a transparent canvas cropped to the art plus half a stroke of
  clear space. `tasqx-symbol-light.svg` is the same mark in teal and slate for
  light backgrounds, and `tasqx-symbol-mono.svg` is one slate shape.
- `tasqx-lockup-on-dark.svg` and `tasqx-lockup-on-light.svg`: the mark with the
  lowercase wordmark. The top of `README.md` shows one or the other through a
  `<picture>` that follows the reader's colour scheme.

There is one JSON API, and every surface — the CLI, the MCP server, the HTML
report — is a client of the same dispatch. If a change needs a second path to the
data, it has taken a wrong turn.

## Building and running a dev build

```console
cargo build
TASQX_DB="$PWD/target/scratch.db" target/debug/tasqx --no-daemon init demo
```

Always point a dev build at a scratch store with `TASQX_DB` and pass
`--no-daemon`. Without both, a dev build opens your real store, or routes through
a daemon serving it.

`TASQX_NOW` pins the clock. Set it to an RFC 3339 instant and that is what the
process reads everywhere: the dates the CLI spells (`due tomorrow`, `2d ago`, an
agenda heading, a chart's axis), the urgency it scores, **and the stamps the
engine writes** — `created`, `completed`, `active_since`, every event. So a
store generated at instant P and rendered at instant P is the same bytes on any
calendar day, writes included (DESIGN.md D149).
`scripts/demo-store.py` reads the same variable and passes it on.

That last part makes it dangerous, so treat it as live ammunition: a pin left
exported in your shell backdates real work. `tasqx about` states the pin
whenever one is set, right under the `times` row, and a value that is not an
RFC 3339 instant is refused rather than quietly ignored — `tasqx` exits 2 (the
`bad_request` code), and `scripts/demo-store.py` exits 2 with it, so one
pipeline answers one mistake with one code.

It is a capture and testing hook, not a user feature. There are two clock
gateways and no third: `tasqx_core::clock::now` is the workspace's single
physical wall-clock read (alongside `tasqx_core::clock::uuid_v7` for UUIDv7
stamps), and `tasqx_cli::clock::now` delegates to it after validating the
variable once at start-up. The workspace `clippy.toml` forbids any other
`jiff::Timestamp::now`, `jiff::Zoned::now`, `uuid::Uuid::now_v7` or
`uuid::Uuid::new_v7` via `clippy::disallowed_methods`, and the variable is deliberately absent from
`tasqx docs`, the wiki and the guides.

To use your build as your everyday `tasqx`, install it over the released one:

```console
cargo install --path crates/tasqx-cli --force
```

## Gates

The quick checks run on your machine, the full suite in CI on the pull request.

While building, run the tests of what you are changing:

```console
cargo test -p <crate> <module>
```

Before a pull request is ready, run these once, with a `-p` for each crate you
changed:

```console
cargo fmt --all -- --check
cargo test -p tasqx-core --test size_limits
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p <crate> --all-targets --no-fail-fast
```

A change in `tasqx-core` asks for the tests of `tasqx-core`, not for those of the
crates that use it: Clippy compiles these, and CI runs their tests. Before the
tests of `tasqx-cli`, run `cargo build -p tasqx-remote-dir`: its sync tests start
that connector. When you changed docs, a workflow or a script, run the tests that
read them too; `.claude/gate.sh` has the list.

CI runs the full suite, the tests on Linux, Windows and macOS. It is yours to
run only before a [release](#releasing):

```console
RUSTFLAGS="-D warnings" cargo test --workspace --all-targets --no-fail-fast
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features
```

For Claude Code, `.claude/gate.sh` is a Stop hook that runs the quick checks on
what is not committed yet, and blocks the turn when one fails. It does not see
commits or the desktop app's TypeScript, and when it takes longer than its
timeout in `.claude/settings.json` it is killed and the turn ends unchecked. So it
does not replace the run before the pull request. `.claude/gate.test.sh` tests
which checks a change starts; run it when you change the hook.

- **Stock stable rustfmt** is the only formatter. There is deliberately no
  `rustfmt.toml`.
- **`-D warnings` is load-bearing**, on the full test run and on Clippy. A
  `#[test]` attribute once got separated from its function, and the test silently
  stopped running. The only signal was a `function is never used` warning.
- **`--no-fail-fast` is mandatory.** Without it, cargo stops after the first
  failing test binary, so one break hides every other failure.
- **The `size_limits` test holds the size limits** below.

The root Cargo workspace does not include `apps/tasqx-desktop` (its `src-tauri/`
is its own workspace). When you touch the desktop app, run this before the pull
request is ready, with the tests of the screens you changed:

```console
(cd apps/tasqx-desktop && npm run typecheck && npm run lint && npm test -- --run <screen>)
```

When you changed Rust in `src-tauri/`, run the last line of the next block too.

`.github/workflows/desktop.yml` runs all of it. To do the same, for a release or
to look into a red run, build `tasqx-cli` and the folder connector first, because
the desktop tests spawn the real daemon against a scratch store:

```console
cargo build -p tasqx-cli -p tasqx-remote-dir
(cd apps/tasqx-desktop && npm run typecheck && npm run lint && npm test -- --run && npm run build && npm run e2e)
(cd apps/tasqx-desktop/src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --no-fail-fast)
```

(`npm test` runs Vitest in watch mode by default; `-- --run` runs the suite once
as CI does. `npm run e2e` is the Playwright suite against a real daemon, which
needs `npx playwright install chromium` once; see
[`docs/maintainers/desktop-release.md`](docs/maintainers/desktop-release.md#end-to-end-tests).)

### Size limits

New code stays under these limits, and code that was over one when they came in
can only shrink (D333):

| | Rust, every crate and `src-tauri` | Desktop TypeScript |
|---|---|---|
| Code lines in a function | 40 | 40, or 60 in a `.tsx` file |
| Parameters | 5, `self` not counted | 4 |
| Levels of nesting in a function | 3 | 3 |
| Lines in a file | 300, or 600 for a test file | 300, or 400 for a test file |

A stylesheet of the desktop app gets 400 lines. An inline test module counts
toward its file. `size-baseline.txt` at the root lists the Rust that is over a
limit, with its size now, and `apps/tasqx-desktop/size-baseline.txt` the desktop's
TypeScript and CSS. Two checks hold them:

- The code and its baseline are equal. This fails when a row grows, when
  something new is over a limit, and when a row shrank and its number was not
  lowered. Split on responsibility, then lower the numbers with the command
  below, which also moves the row of a function that moved. It writes nothing
  while something grew.
- A pull request adds no row to a baseline, other than that of a function that
  moved, and raises no number, compared with its base commit.
  `scripts/size-baseline-delta.sh` runs the same comparison against
  `origin/main`. Only the label `size-approved` lets another pull request pass; it
  is set after the owner agreed, and an agent never sets it.

```console
TASQX_SIZE_LOWER=1 cargo test -p tasqx-core --test size_limits
(cd apps/tasqx-desktop && npm run lint:size -- --lower)
```

No attribute or comment switches a limit off. A listed function may move to
another file without the label as long as it does not grow: its row moves with
it, one for one. A renamed function is a new row, and so is a file over its limit
under another name.

When a rebase conflicts in a baseline:

1. Resolve the conflicts in the source first.
2. Take the upstream side of the baseline whole, which during a rebase is
   `--ours`: `main` plus the commits already replayed. Do not merge the two sides
   by hand.

   ```console
   git checkout --ours size-baseline.txt apps/tasqx-desktop/size-baseline.txt
   ```

   Name only the file that conflicts; Git refuses a path that does not.
3. Run the command that lowers that baseline. When it fails, your branch grew
   something: shrink that, and run it again.
4. `git add` the source and the baseline, then `git rebase --continue`.

These checks are advisory, not blocking:

- `cargo mutants` runs on a weekly schedule. See
  [`docs/maintainers/mutation-testing.md`](docs/maintainers/mutation-testing.md).
- Coverage is reported, with no threshold.
- Functions over a cognitive complexity of 15 are counted in the weekly
  pedantic Clippy report. To list them:
  `cargo clippy --workspace --all-targets -- -W clippy::cognitive_complexity`.
- `cargo deny` checks dependencies. See
  [`docs/maintainers/dependency-policy.md`](docs/maintainers/dependency-policy.md).

## Things that fail the build for non-obvious reasons

- **Docs drift is a compile error.** `tasqx docs` renders its pages from the
  `VERBS`/`METHODS` tables in `crates/tasqx-cli/src/docs/verbs.rs` and
  `docs/methods.rs`. Tests assert those
  tables equal four other lists:
  - clap's subcommand and alias tables
  - `core.capabilities`
  - `CLEARABLE`
  - the live MCP roster

  Add a verb, an alias or a `--clear` field without documenting it, and the build
  goes red.
- **Some tests `include_str!` files outside `src/`.** These are `ci.yml`,
  `docs/maintainers/mutation-testing.md`, `.cargo/mutants.toml`,
  `docs/maintainers/terminal-style.md`, `NOTICE` (compiled into the
  binary for `tasqx about --notices`), `scripts/embedding-model.py` (whose
  pinned revision a test checks against the model id) and the memory-search
  eval corpora in `crates/tasqx-core/tests/fixtures/` (`memory-eval.json`, its
  recorded lexical rankings `memory-eval-lexical.json`, the English and
  Dutch `multilingual-eval.json`, and `memory-search-equivalence.json`, the
  digests of search and brief answers that the index's read paths must keep)
  and the `tools/list` snapshot
  `mcp-tools-list.json`. Editing them can
  redden a test, and moving one is a compile error on purpose. `DESIGN.md` is
  read at run time instead, one section at a time: the task browser test reads
  §5's sample, so moving or renaming that section fails the test, not the build.
- **The README, wiki and guides are guarded.** Tests check relative links, the
  MCP tool roster, exit codes and command samples against the binary.
- **`DESIGN.md` and `CHANGELOG.md` merge with `union`** (D315), so two
  appended entries never conflict in a local merge or rebase. Because `union`
  never reports a clash, `crates/tasqx-cli/tests/design_log.rs` fails on a
  conflict marker left in any doc and on a §12 D-number that is used twice. It
  also fails on a number up to D280 that is out of order. GitHub's own merge
  buttons ignore `union`, so a PR they call conflicting still needs a local
  rebase.
- **The conformance suite freezes the JSON API's shape**
  (`crates/tasqx-core/tests/conformance.rs` and the modules in the folder of
  that name). New methods and new fields are fine; renaming or removing a
  response field is not. MCP tool names, descriptions and input schemas may
  change; MCP tool *results* may not.
- **An internal item written `pub` is a warning, so a CI failure.** tasqx-core
  sets `#![warn(unreachable_pub)]`: an item no other crate calls is
  `pub(crate)`, which is what lets the dead-code lint see it (D265). The lint
  only flags a `pub` item that cannot be reached from outside, so it does not
  catch an export inside a `pub` module that nothing else calls. Check those by
  hand. A test fails when a `pub` `Engine` method names a type from a
  `pub(crate)` module, or when `log` exports something no other crate names
  (D283). When one of core's own integration tests needs an internal item,
  re-export it from `test_support` (behind the `test-support` feature) rather
  than widening its module.
- **Code that shrinks can fail the size check too.** A baseline entry holds the
  exact size, so a smaller function needs its number lowered in the same commit.
  See [Size limits](#size-limits).
- **The MCP `tools/list` output is snapshotted.** A change to any tool's
  name, description, schema or annotations reddens
  `tools_list_matches_its_snapshot_byte_for_byte`; when the change is meant,
  re-bless with `TASQX_MCP_BLESS=1 cargo test -p tasqx-core --test mcp
  tools_list` and commit the fixture diff with it.
- **A workflow job without `timeout-minutes` fails the test run**, and so does a
  bare `apt-get` in a workflow: `scripts/apt-install.sh` is what stops a slow
  mirror and tries it again. `crates/tasqx-cli/tests/workflow_limits.rs` holds
  both.
- **The MSRV is measured, not declared.** The floor in `Cargo.toml` was found by
  compiling on real toolchains. Re-measure it after any lockfile bump rather than
  reasoning about the number.

## Terminal screens

[`docs/maintainers/terminal-style.md`](docs/maintainers/terminal-style.md) is the
house style for everything tasqx prints: how a row is weighted, what the left
rail carries, how a date is spelled. Read it before laying out or changing a
screen. Its Contract table is checked against the renderer by a test.

A screen change is a fixture change in the same commit: `scripts/docs-capture.sh`
re-captures every screen the documentation ships, and `scripts/snap.sh <name>`
rasterises one of them through `tasqx docs --screen` when a picture is what is
wanted — a picture for a page, or your own eyes on a layout (§14 there).

The same script also drives a second, wider corpus that never ships in the
guide: [`docs/maintainers/behaviour-baseline.md`](docs/maintainers/behaviour-baseline.md)
covers every verb, every output mode and every `--help`, for a de-bloat PR to
diff against.

## Tests first

A fix lands with a test that was **watched fail against the original code**. When
you add a guard, prove it bites by injecting the drift it claims to catch. A test
nobody has seen go red has an unknown failure mode.

A test that needs a folder takes it from `tasqx_scratch::dir("tag")`, and a new
file in a crate's `tests/` names the crate once (`use tasqx_scratch as _;`), so
nothing stays behind in the temp folder; a scan refuses a new `temp_dir()`
(D378). `TASQX_KEEP_SCRATCH=1` keeps the folder of a run in which a test failed.

## Decisions

When a change settles a design question, add it to `DESIGN.md` §12 as the next
D-number: the ruling, plus a line saying why. Then walk the phase tables in §11,
because those tables are read as a checklist. A line that contradicts a §12
ruling is a plan nobody can carry out.

Do not write dated figures (test counts, sizes, timings) into prose. They go stale
silently and then read as present tense. Say how to re-derive the figure instead.

## Commit messages

The subject names the defect or the behaviour, lowercase, in a conventional-commit
prefix. Add the D-number in parentheses when a decision applies. The body
reproduces the problem before it describes the fix.

```
fix(pick): the dash it never restored, the rows it never drew, and the store a refusal wrote
feat(undo): a safety net that appends its inverse, over four operations and no more (D54)
test(filter): kill the spacing_hint survivor, one test per disjunct
```

Not `fix: resolve pick rendering issue`. `git log` has plenty more examples.

## Releasing

Releases are cut from `main` by pushing a tag:

1. `scripts/bump-version.sh` prints the next version, computed from the
   conventional commits since the last tag. `--apply` writes it to `Cargo.toml`,
   both lockfiles, the desktop app and the connector guide. A test fails when one
   of them has another version. The captures in
   `crates/tasqx-cli/docs-fixtures/baseline/` show it too: run
   `scripts/docs-capture.sh` again, or CI fails on them.
2. Add a `## X.Y.Z` section to `CHANGELOG.md`. A test fails the build when the
   workspace version has no section.
3. Run the full suite from [Gates](#gates): a push to `main` runs the tests on
   Linux only. Then commit, push `main`, and wait for CI to go green.
4. Tag and push: `git tag -a vX.Y.Z -m "tasqx X.Y.Z" && git push origin vX.Y.Z`.

The tag runs `.github/workflows/release.yml`:
- It checks that the tag matches `Cargo.toml`, and that the token which bumps
  the Homebrew tap and the Scoop bucket still works (D295).
- It tests and builds five targets — the suite runs on every one it can run
  natively, which is all of them but the cross-compiled Intel Mac (D259).
- It publishes the GitHub release, with that version's `CHANGELOG.md` section
  above the generated notes.
- It does not wait for the desktop app. The same tag runs `desktop.yml`, which
  attaches the installers once its checks pass (D334). Until then the release
  notes say they are not confirmed yet. When that run is red, see
  [`docs/maintainers/desktop-release.md`](docs/maintainers/desktop-release.md#installers-on-a-release).
- It opens pull requests that bump the Homebrew tap and the Scoop bucket. Each
  merges itself once that repository's own CI has installed the new version. See
  [`docs/maintainers/homebrew-tap.md`](docs/maintainers/homebrew-tap.md).

## License

By contributing you agree that your contribution is licensed under the project's
[FSL-1.1-MIT](LICENSE.md) license.
