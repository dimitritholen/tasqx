#!/usr/bin/env bash
# Stop-gate for agent sessions: the quick checks for what is not committed yet.
# The full suite, cargo doc and the desktop app's checks run in CI on the pull
# request; what an agent runs itself is in CONTRIBUTING.md, "Gates".
#
# A Stop hook blocks the turn ONLY on exit code 2, so every failure path below
# must funnel into that. The harness overrides after 8 consecutive blocks.
# When the hook reaches its timeout in settings.json, the harness kills it and
# the turn ends with no verdict at all: the hook cannot report that itself.
#
# Only uncommitted changes count. The committed part of a branch was checked
# when it was dirty, or is by the run before the PR; counting it here would
# make every later turn on the branch pay for it again.
set -u

out=$(mktemp) || { echo "gate failed: mktemp" >&2; exit 2; }
trap 'rm -f "$out"' EXIT
fail() {
  echo "gate failed: $1 — fix before ending the turn. Last output:" >&2
  tail -n 60 "$out" >&2
  exit 2
}
check() { "$@" >"$out" 2>&1 || fail "$*"; }

cd "$(dirname "$0")/.." || fail 'cd to the repository root'

# --no-renames: a file that moved between crates counts for both.
git status --porcelain -z --untracked-files=all --no-renames >"$out" 2>&1 || fail 'git status'
rust='' texts='' crates=''
while IFS= read -r -d '' entry; do
  path=${entry:3}
  case $path in
    crates/*/*)
      rust=1
      crate=${path#crates/}
      crate=${crate%%/*}
      # A crate that was removed has no tests left to ask cargo for.
      if [[ " $crates " != *" $crate "* ]] && [ -f "crates/$crate/Cargo.toml" ]; then
        crates="$crates $crate"
      fi
      ;;
    *.md | docs/* | scripts/* | .github/workflows/* | .cargo/mutants.toml) texts=1 ;;
    *.rs | *.toml | Cargo.lock | size-baseline.txt) rust=1 ;;
  esac
done <"$out"
[ -n "$rust$texts" ] || exit 0

# A hook inherits the harness's PATH and reads no shell startup file, so a
# rustup install that only a profile puts on PATH is invisible here. Load
# rustup's env before concluding cargo is missing; say so if it still is,
# instead of failing on the first check with "command not found".
if ! command -v cargo >/dev/null 2>&1 && [ -n "${HOME:-}" ] && [ -f "$HOME/.cargo/env" ]; then
  . "$HOME/.cargo/env"
fi
if ! command -v cargo >/dev/null 2>&1; then
  echo "gate failed: cargo is not on PATH and ~/.cargo/env did not provide it" >&2
  exit 2
fi

if [ -n "$rust" ]; then
  check cargo fmt --all -- --check
  check cargo test -p tasqx-core --test size_limits
  # The whole workspace: this is what sees that a change in tasqx-core breaks a
  # crate that uses it. It also refuses a rustc warning in a test, such as a
  # function that lost its #[test], so the test runs below need no RUSTFLAGS
  # and share their build with the `cargo test` of whoever is building.
  check cargo clippy --workspace --all-targets -- -D warnings
fi

# The tests that read the docs, the workflows and the scripts. The unit tests go
# by module, as a filter on the name of a test that is renamed matches nothing.
if [ -n "$texts" ]; then
  check cargo test -p tasqx-core --lib --no-fail-fast -- doc_gate_tests embed::tests \
    filter::tests::mutation_scope
  check cargo test -p tasqx-cli --lib --no-fail-fast -- docs:: render::table \
    sync::two_passphrases tui::pick
  check cargo test -p tasqx-cli --no-fail-fast --test readme --test wiki --test design_log \
    --test skill_workflow --test coverage_job --test desktop_installers --test desktop_workflow \
    --test docs_publish --test mutation_sweep --test package_render --test release_workflow \
    --test repeat_examples --test webview2_policy --test workflow_limits
fi

# Only the crates that changed, not the ones that use them: with tasqx-cli
# behind every change in tasqx-core this would be nearly the full suite.
if [ -n "$crates" ]; then
  # The sync tests of tasqx-cli run the connector built beside it, and cargo
  # does not build another crate's binary for a test.
  if [[ " $crates " == *" tasqx-cli "* ]]; then
    check cargo build -p tasqx-remote-dir
  fi
  packages=()
  for crate in $crates; do packages+=(-p "$crate"); done
  check cargo test "${packages[@]}" --all-targets --no-fail-fast
fi
exit 0
