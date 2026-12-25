#!/usr/bin/env bash
# Tests for the gate.sh Stop hook: which checks a change starts, and that each
# failure blocks. Runs the hook in a scratch repository with a `cargo` that only
# writes down what it was asked for.
set -euo pipefail

# A caller's GIT_DIR or GIT_INDEX_FILE would send the resets below to its repository.
unset $(git rev-parse --local-env-vars)
gate=$(cd "$(dirname "$0")" && pwd)/gate.sh
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export CALLS="$tmp/calls" FAIL_ON=''

mkdir -p "$tmp/bin" "$tmp/repo/.claude" "$tmp/repo/docs"
cat >"$tmp/bin/cargo" <<'EOF'
#!/usr/bin/env bash
echo "cargo $*" >>"$CALLS"
if [ -n "$FAIL_ON" ] && [[ "$*" == *"$FAIL_ON"* ]]; then
  echo "the output of what failed"
  exit 101
fi
EOF
chmod +x "$tmp/bin/cargo"
export PATH="$tmp/bin:$PATH"

cp "$gate" "$tmp/repo/.claude/"
cd "$tmp/repo"
for crate in core cli remote-dir remote-r2; do
  mkdir -p "crates/tasqx-$crate/src"
  echo "[package]" >"crates/tasqx-$crate/Cargo.toml"
  echo "// $crate has a file of its own" >"crates/tasqx-$crate/src/lib.rs"
done
echo '# page' >docs/page.md
echo '# lock' >Cargo.lock
git init -q .
commit() { git add -A && git -c user.name=t -c user.email=t@example.invalid commit -qm "$1"; }
commit start

failed=0
report() { # <ok?> <label> <detail>
  if [ "$1" = 1 ]; then
    echo "PASS  $2"
  else
    printf 'FAIL  %s\n%s\n' "$2" "$3"
    failed=1
  fi
}
# Runs the hook on the tree as it is, then puts the tree back.
run_gate() {
  : >"$CALLS"
  code=0
  output=$(.claude/gate.sh 2>&1 </dev/null) || code=$?
  git reset -q --hard
  git clean -qfd
}
# starts <label> <exact calls>
starts() {
  run_gate
  local ok=0
  [ "$code" = 0 ] && [ "$(cat "$CALLS")" = "$2" ] && ok=1
  report "$ok" "$1" "exit $code, $output
started:
$(cat "$CALLS")
wanted:
$2"
}
# blocks <label> <the check that fails>
blocks() {
  FAIL_ON=$2
  run_gate
  FAIL_ON=''
  local ok=0
  [ "$code" = 2 ] && [[ "$output" == *"gate failed: "*"$2"* ]] \
    && [[ "$output" == *"the output of what failed"* ]] && ok=1
  report "$ok" "$1" "exit $code, $output"
}

rust='cargo fmt --all -- --check
cargo test -p tasqx-core --test size_limits
cargo clippy --workspace --all-targets -- -D warnings'
texts='cargo test -p tasqx-core --lib --no-fail-fast -- doc_gate_tests embed::tests filter::tests::mutation_scope
cargo test -p tasqx-cli --lib --no-fail-fast -- docs:: render::table sync::two_passphrases tui::pick
cargo test -p tasqx-cli --no-fail-fast --test readme --test wiki --test design_log --test skill_workflow --test coverage_job --test desktop_installers --test desktop_workflow --test docs_publish --test mutation_sweep --test package_render --test release_workflow --test repeat_examples --test webview2_policy --test workflow_limits'
connector='cargo build -p tasqx-remote-dir'
tests() { echo "cargo test $1 --all-targets --no-fail-fast"; }

echo '--- the checks a change starts'
starts 'a clean tree: nothing' ''

echo '//' >>crates/tasqx-core/src/lib.rs
starts 'tasqx-core: its own tests, not those of the crates that use it' "$rust
$(tests '-p tasqx-core')"

echo '//' >>crates/tasqx-cli/src/lib.rs
starts 'tasqx-cli: the connector its sync tests run, then its tests' "$rust
$connector
$(tests '-p tasqx-cli')"

echo '//' >>crates/tasqx-remote-r2/src/lib.rs
starts 'a remote crate: its tests' "$rust
$(tests '-p tasqx-remote-r2')"

echo 'more' >>docs/page.md
starts 'only docs: the tests that read them' "$texts"

mkdir -p .github/workflows && echo 'on: push' >.github/workflows/ci.yml
starts 'a workflow: the tests that read it' "$texts"

echo 'more' >>Cargo.lock
starts 'the lockfile: no crate of its own' "$rust"

echo 'more' >>docs/page.md
echo '{}' >crates/tasqx-core/fixture.json
echo '//' >>crates/tasqx-core/src/lib.rs
starts 'a crate twice and docs: each check once' "$rust
$texts
$(tests '-p tasqx-core')"

mkdir -p crates/tasqx-cli/src/new && echo '//' >'crates/tasqx-cli/src/new/a file.rs'
starts 'an untracked folder, a space in the name' "$rust
$connector
$(tests '-p tasqx-cli')"

git mv crates/tasqx-core/src/lib.rs crates/tasqx-remote-dir/src/moved.rs
starts 'a file that moved to another crate: both' "$rust
$(tests '-p tasqx-core -p tasqx-remote-dir')"

git rm -rq crates/tasqx-remote-r2
starts 'a crate that was removed: no tests to run' "$rust"

mkdir -p apps/desktop && echo 'x' >apps/desktop/screen.tsx
starts 'a desktop screen: nothing here' ''

echo '//' >>crates/tasqx-core/src/lib.rs
commit 'on the branch'
echo '//' >>crates/tasqx-remote-dir/src/lib.rs
starts 'a commit on the branch does not count' "$rust
$(tests '-p tasqx-remote-dir')"

echo '--- each failure blocks, and is named'
for what in 'fmt --all' '--test size_limits' 'clippy --workspace' 'build -p tasqx-remote-dir' \
  'test -p tasqx-cli --all-targets'; do
  echo '//' >>crates/tasqx-cli/src/lib.rs
  blocks "$what" "$what"
done
for what in 'tasqx-core --lib' 'tasqx-cli --lib' '--test readme'; do
  echo 'more' >>docs/page.md
  blocks "$what" "$what"
done

mv .git "$tmp/away"
code=0
output=$(.claude/gate.sh 2>&1 </dev/null) || code=$?
mv "$tmp/away" .git
ok=0
[ "$code" = 2 ] && [[ "$output" == *'gate failed: git status'* ]] && ok=1
report "$ok" 'git cannot say what changed' "exit $code, $output"

echo '//' >>crates/tasqx-core/src/lib.rs
# Hides cargo alone: its folder can be the one that holds bash and git.
code=0
output=$(bash -c 'command() { [ "$*" != "-v cargo" ] && builtin command "$@"; }
  unset HOME; . "$0"' .claude/gate.sh 2>&1 </dev/null) || code=$?
ok=0
[ "$code" = 2 ] && [[ "$output" == *'gate failed: cargo is not on PATH'* ]] && ok=1
report "$ok" 'no cargo, and no HOME to look in' "exit $code, $output"

if [ "$failed" -ne 0 ]; then
  echo '--- RESULT: FAILURES'
  exit 1
fi
echo '--- RESULT: all cases passed'
