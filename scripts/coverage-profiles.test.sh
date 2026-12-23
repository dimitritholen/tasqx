#!/usr/bin/env bash
# The cases scripts/coverage-profiles.sh must tell apart, with a stand-in for
# llvm-profdata that reads a profile when its text is "good" and, as the real one
# does, passes over an empty file without a word.
set -euo pipefail
script=$(cd "$(dirname "$0")" && pwd)/coverage-profiles.sh
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT

cat >"$root/llvm-profdata" <<'STUB'
#!/usr/bin/env bash
[ "$2" = --help ] && exit 0
[ ! -s "$3" ] || [ "$(cat "$3")" = good ] && exit 0
echo "error: $3: invalid instrumentation profile data" >&2
exit 1
STUB
chmod +x "$root/llvm-profdata"
export LLVM_PROFDATA=$root/llvm-profdata

failed=0
# profiles <good> <broken>: a fresh directory with that many of each
profiles() {
  rm -rf "$root/target" && mkdir "$root/target"
  local n
  for ((n = 0; n < $1; n++)); do echo good >"$root/target/good $n.profraw"; done
  for ((n = 0; n < $2; n++)); do echo torn >"$root/target/torn $n.profraw"; done
}
# expect <exit code> <text in the output> <profiles left> <what it shows>
expect() {
  local code=0 out left
  out=$(bash "$script" "$root/target" 2>&1) || code=$?
  left=$(find "$root/target" -name '*.profraw' | wc -l | tr -d ' ')
  if [ "$code" = "$1" ] && [[ "$out" == *"$2"* ]] && [ "$left" = "$3" ]; then
    echo "PASS  $4"
  else
    printf 'FAIL  %s: exit %s, %s left\n%s\n' "$4" "$code" "$left" "$out"
    failed=1
  fi
}

profiles 3 0
expect 0 '0 of 3 unreadable' 3 'readable profiles all stay'
profiles 3 1
expect 0 'left out: torn 0.profraw: error:' 3 'a broken one is left out, by name and with the reason'
profiles 3 0
: >"$root/target/good 1.profraw"
expect 0 'left out: good 1.profraw: empty' 2 'an empty one is left out by name too'
profiles 2 2
expect 0 '2 of 4 unreadable' 2 'half is not most'
profiles 1 2
expect 1 'more than half' 1 'most of them broken fails'
profiles 0 0
expect 1 'none in' 0 'no profile at all fails'
profiles 2 0
LLVM_PROFDATA=$root/absent expect 1 'cannot run' 2 'a missing llvm-profdata is not a broken profile'
exit "$failed"
