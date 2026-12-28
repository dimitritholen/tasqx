# Build and gates

## `cargo doc` fails on a private link unless it has `--all-features`
- Symptom: `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` fails with "public documentation for `daemon` links to private item `ReminderScheduler`" on a tree that CI passes.
- Cause: with the default features the linked item is private, so the intra-doc link warns, and `-D warnings` makes that fatal. The gate in `CONTRIBUTING.md` passes `--all-features`.
- Fix: `cargo doc` runs in CI; to run it or the full suite yourself, before a release or for a red run, take the commands exactly as `CONTRIBUTING.md` writes them, including `--all-features` on `cargo doc` and `RUSTFLAGS="-D warnings" ... --all-targets` on `cargo test`.
- Source: tasqx task #133, 2026-12-20, `crates/tasqx-core/src/daemon.rs`.

## `npx tauri build` leaves `src-tauri/Cargo.toml` modified on Windows
- Symptom: after a release build for the native smoke, `git status` shows `apps/tasqx-desktop/src-tauri/Cargo.toml` modified, while `git diff` shows only a line-ending warning.
- Cause: the Tauri CLI rewrites the manifest with other line endings than the checkout's.
- Fix: `git checkout -- apps/tasqx-desktop/src-tauri/Cargo.toml` after the build, before committing.
- Source: Tauri CLI 2 on Windows, tasqx task #133, 2026-12-20.

## A TUI colour test fails when the shell exports `NO_COLOR`
- Symptom: `cargo test --workspace` fails on `tui::tests::a_16_colour_frame_reaches_the_terminal_as_basic_sgr` only, on a tree that CI passes.
- Cause: the terminal backend honours `NO_COLOR` and writes the frame without colour. A script that exports it for readable Playwright or Vitest output passes it on to cargo.
- Fix: set `NO_COLOR=1` on the one command that needs it, never with `export` in a script that also runs the Rust gates.
- Source: tasqx task #107, 2026-12-21, `crates/tasqx-cli/src/tui.rs`.

## A test of a day or a zone passes in cargo and says nothing about other zones
- Symptom: `due:today` is right in every test, and wrong for a user just after midnight.
- Cause: `.cargo/config.toml` sets `TZ=UTC0` for everything cargo launches (D377), so a test never sees the machine's zone. `jiff` honours `TZ` on Windows too, and caches the zone for five minutes in one process.
- Fix: run the binary in a child process with its own `TZ` and `TASQX_NOW`, as `crates/tasqx-cli/tests/local_day.rs` does. Use POSIX zones (`CET-1CEST,M3.5.0,M10.5.0/3`), which need no zone database.
- Source: tasqx task #151, 2026-12-24.

## Tests that print a clock fail in a shell that exports `TZ`
- Symptom: some thirty unit tests of `tasqx-cli` that show a time (`render`, `tui`, `serve`) fail, each a few hours off.
- Cause: an exported `TZ` wins over the one in `.cargo/config.toml`. `force = true` needs the table form, and cargo refuses to merge a table with the string in the `config.toml` of a folder above: "expected table, but found string". Each worktree under `.orca/worktrees` lies inside the main checkout, so changing the form in one place breaks cargo in every nested worktree that still has the other.
- Fix: `unset TZ` before the gates, and leave the string form alone.
- Source: tasqx tasks #525 and #538, 2026-12-25.

## A sync test that kills a daemon leaves `remote/lock` behind, now and then
- Symptom: a test in `crates/tasqx-cli/tests/sync/` that kills a daemon, deletes the lock of `tasqx-remote-dir` and syncs again fails with a busy place, only on a loaded machine.
- Cause: on Windows the connector of the killed sync lives a moment longer than its tasqx. It can take the lock again after the test deleted it and then die, and a left lock blocks pushes for 150 s.
- Fix: ask `Tree::under(&child)` before the kill and call its `wait_until_gone` before the lock is removed.
- Source: tasqx task #509, 2026-12-24, `crates/tasqx-cli/tests/sync/tree.rs`.

## A changed help text makes two more captures stale, and the second only after a rebuild
- Symptom: CI says the `manual` captures no longer match, although the `help-*` ones were regenerated; and when those are fixed, `docs-stdout` fails.
- Cause: `manual` shows the summary of every command. The guide holds that capture with `include_str!`, so `docs-stdout` changes only in a binary that was built after `manual` was written.
- Fix: run `scripts/docs-capture.sh`, build, run it with `--dir=crates/tasqx-cli/docs-fixtures/baseline`. Never run the two at once: they share `target/demo`, and history rows from the one end up in the other.
- Source: tasqx task #745, PR 570, 2026-12-28.
