---
name: project-gotchas
description: Build and gates (cargo doc --all-features, tauri build dirtying Cargo.toml, NO_COLOR failing a TUI test, sync tests that kill a daemon), desktop e2e and benchmarks (dist rebuilt by global-setup), documentation links and anchors - pitfalls and conventions of this project. Read the domain file before editing docs.
---

# Project gotchas

Pitfalls that catch anyone working in this project. Read only the file for the domain you are working in. Entries are added through the `gotchas` skill (github.com/dimitritholen/gotcha).

| Domain | File |
|---|---|
| Documentation links and anchors | `docs.md` |
| Desktop e2e and benchmarks (global-setup rebuilds `dist`, `getByLabelText` and buttons, `getByText` and textareas) | `desktop-e2e.md` |
| Build and gates (`cargo doc` needs `--all-features`, `tauri build` dirties `Cargo.toml`, `NO_COLOR` fails a TUI test, a killed sync leaves `remote/lock`, a changed help text and the `manual` and `docs-stdout` captures) | `build-and-gates.md` |

New domain: create `<domain>.md`, add a row to the table, and put the domain at the front of the `description`.
