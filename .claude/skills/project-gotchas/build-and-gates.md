# Build and gates

## `cargo doc` fails on a private link unless it has `--all-features`
- Symptom: `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` fails with "public documentation for `daemon` links to private item `ReminderScheduler`" on a tree that CI passes.
- Cause: with the default features the linked item is private, so the intra-doc link warns, and `-D warnings` makes that fatal. The gate in `CONTRIBUTING.md` passes `--all-features`.
- Fix: run the gates exactly as `CONTRIBUTING.md` writes them, including `--all-features` on `cargo doc` and `RUSTFLAGS="-D warnings" ... --all-targets` on `cargo test`.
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
