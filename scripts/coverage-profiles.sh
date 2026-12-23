#!/usr/bin/env bash
# Set aside the coverage profiles that llvm-profdata cannot read.
#
#   scripts/coverage-profiles.sh <dir>
#
# A process that is killed while it writes its .profraw leaves a broken one, and
# the merge fails on any broken file (`--failure-mode=any`, the default). `all`
# goes to the other end: it fails only when not one file is readable. So this
# renames each unreadable profile to `<name>.unreadable`, where the merge does
# not look, and names it with the reason. It fails when more than half of them
# are unreadable, or when there are none: a report on what is left would read
# like a result and is not one.
#
# LLVM_PROFDATA overrides the llvm-profdata of the active Rust toolchain, as it
# does for cargo-llvm-cov.
set -euo pipefail

dir=${1:?usage: coverage-profiles.sh <dir>}
profdata=${LLVM_PROFDATA:-$(rustc --print target-libdir)/../bin/llvm-profdata}
# A tool that does not start would make every profile look broken.
"$profdata" merge --help >/dev/null || { echo "cannot run $profdata" >&2; exit 1; }

scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

# Leaves the reason in $scratch when the profile cannot be merged by itself.
# llvm-profdata passes over an empty file without a word, so that is asked here.
check() {
  local name
  name=$(basename "$1")
  if [ ! -s "$1" ]; then
    echo 'empty file' >"$scratch/$name.why"
  elif "$profdata" merge -sparse "$1" -o "$scratch/$name.out" 2>"$scratch/$name.why"; then
    rm -f "$scratch/$name.why"
  fi
  rm -f "$scratch/$name.out"
}
export -f check
export profdata scratch

find "$dir" -maxdepth 1 -name '*.profraw' -print0 >"$scratch/list"
total=$(tr -cd '\0' <"$scratch/list" | wc -c | tr -d ' ')
if [ "$total" = 0 ]; then
  echo "coverage profiles: none in $dir" >&2
  exit 1
fi
xargs -0 -n 1 -P "$(nproc)" bash -c 'check "$1"' _ <"$scratch/list"

unreadable=0
for why in "$scratch"/*.why; do
  [ -e "$why" ] || continue
  name=$(basename "$why" .why)
  mv "$dir/$name" "$dir/$name.unreadable"
  echo "left out: $name: $(tr '\r\n' '  ' <"$why")"
  unreadable=$((unreadable + 1))
done

echo "coverage profiles: $unreadable of $total unreadable and left out"
if [ $((unreadable * 2)) -gt "$total" ]; then
  echo "more than half of the profiles are unreadable: no report" >&2
  exit 1
fi
