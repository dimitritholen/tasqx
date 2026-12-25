#!/usr/bin/env bash
# The cases scripts/size-baseline-delta.sh must tell apart, in a scratch repo.
set -euo pipefail
# The caller's label is not a case: CI exports it for the comparison itself.
unset SIZE_APPROVED
script=$(cd "$(dirname "$0")" && pwd)/size-baseline-delta.sh
repo=$(mktemp -d)
trap 'rm -rf "$repo"' EXIT
mkdir -p "$repo/scripts" "$repo/apps/tasqx-desktop"
cp "$script" "$repo/scripts/"
cd "$repo"
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
unset $(git rev-parse --local-env-vars) # a caller's GIT_DIR names its repository
git init -q .
commit() { git add -A && git -c user.name=t -c user.email=t@example.invalid commit -qm "$1" --allow-empty; }

rust=size-baseline.txt
desktop=apps/tasqx-desktop/size-baseline.txt
row() { printf '%s\t%s\t%s\t%s\n' "$@"; }
reset() { git checkout -q -- .; }
failed=0
# expect <exit code> <text in the output> <what it shows> [base]
expect() {
  local code=0 out
  out=$(bash scripts/size-baseline-delta.sh "${4:-HEAD}" 2>&1) || code=$?
  if [ "$code" = "$1" ] && [[ "$out" == *"$2"* ]]; then
    echo "PASS  $3"
  else
    printf 'FAIL  %s: exit %s\n%s\n' "$3" "$code" "$out"
    failed=1
  fi
}

commit 'no baseline'
row a.rs lines 50 f >"$rust"
row a.ts lines 50 g >"$desktop"
expect 0 'has no size-baseline.txt yet' 'the first baseline passes'

{ echo '# prose'; row 'with space.rs' lines 90 'impl A for B::f #2'; row a.rs lines 50 f; } >"$rust"
commit 'baseline'
expect 0 'nothing added' 'no change passes'
row a.rs lines 49 f >"$rust"
expect 0 'nothing added' 'a lowered number and a removed row pass'
reset; row a.rs args 7 f >>"$rust"
expect 1 "new    a.rs" 'a new row fails'
SIZE_APPROVED=true expect 0 'allowed by the size-approved label' 'the label lets it through, and the row is still printed'
SIZE_APPROVED=false expect 1 'new    a.rs' 'no label does not'
reset; sed -i 's/90/100/' "$rust"
expect 1 '(was 90)' 'a number raised from two digits to three fails'
reset; { row b.rs lines 50 m::f; row 'with space.rs' lines 90 'impl A for B::f #2'; } >"$rust"
expect 0 'nothing added' 'a moved function passes, also beside another of its name'
{ row b.rs lines 50 m::f; row c.rs lines 90 'impl C::f'; } >"$rust"
expect 0 'nothing added' 'two functions of one name may both move'
{ row b.rs lines 51 f; row 'with space.rs' lines 90 'impl A for B::f #2'; } >"$rust"
expect 1 'new    b.rs' 'a moved function that grew fails'
{ row b.rs lines 50 f; row c.rs lines 50 f; row 'with space.rs' lines 90 'impl A for B::f #2'; } >"$rust"
expect 1 'new    ' 'one row that left makes room for one, not two'
{ row b.rs lines 50 g; row 'with space.rs' lines 90 'impl A for B::f #2'; } >"$rust"
expect 1 'new    b.rs' 'a renamed function fails'
reset; row a.ts lines 50 'List > g' >"$desktop"
expect 0 'nothing added' 'a desktop function may move into another'
row a.ts file 500 '' >"$desktop"; commit 'a file row'; row b.ts file 450 '' >"$desktop"
expect 1 'new    b.ts' 'a file row does not move'
reset; row b.ts file 401 '' >>"$desktop"
expect 1 "$desktop" 'the desktop baseline is held too'
reset; : >"$rust"; commit 'no debt left'
row a.rs lines 50 f >"$rust"
expect 1 'new    a.rs' 'a row on top of an empty baseline fails'
reset
expect 2 'no commit' 'an unknown base is an error, not a pass' 0000000000000000000000000000000000000001
expect 2 'no commit' 'a base that looks like an option is data' --help
exit "$failed"
