#!/usr/bin/env bash
# Holds the size baselines to the ones at BASE (DESIGN.md D333): a row that is
# new, or whose number is higher, is debt this branch adds. The row of a
# function that moved is not new. CI runs it on every
# pull request against the base commit; run it yourself with
#
#   scripts/size-baseline-delta.sh [BASE]     (default: origin/main)
#
# It fails and prints those rows, unless SIZE_APPROVED=true. CI sets that from
# the pull request's `size-approved` label, which stands for the owner's yes.
# An agent never sets the label.
set -euo pipefail
cd "$(dirname "$0")/.."

base=${1:-origin/main}
git rev-parse --quiet --verify --end-of-options "$base^{commit}" >/dev/null || {
  echo "size baseline: no commit $base here; fetch it first" >&2
  exit 2
}

# The rule, in one place: which rows of the second file the first does not
# allow. A row is path, kind, size and name. A new row takes the place of one
# that is gone, of the same kind and function name and at least its size: the
# function moved. Largest first, so a row big enough for one is for the rest.
added_debt() {
  sort -t $'\t' -k3,3nr "$2" | awk -F '\t' '
    # The kind and the last part of the name, without " #2".
    function item(name) {
      sub(/^.*(::| > )/, "", name); sub(/ #[0-9]+$/, "", name)
      return $2 FS name
    }
    /^#/ || NF < 3 { next }
    { key = $1 FS $2 FS $4 }
    FNR == NR { allowed[key] = $3 + 0; was[key] = item($4); next }
    !(key in allowed) { size[++n] = $3 + 0; row[n] = $0; is[n] = item($4); next }
    $3 + 0 > allowed[key] { print "  raised " $0 " (was " allowed[key] ")" }
    { delete was[key] }
    END {
      for (i = 1; i <= n; i++) {
        from = ""
        for (key in was) if (was[key] == is[i] && allowed[key] >= size[i]) from = key
        if (from == "" || is[i] ~ /^file/) print "  new    " row[i]
        else delete was[from]
      }
    }
  ' "$1" -
}

old=$(mktemp)
trap 'rm -f "$old"' EXIT
debt=
for file in size-baseline.txt apps/tasqx-desktop/size-baseline.txt; do
  if ! git cat-file -e "$base:$file" 2>/dev/null; then
    echo "size baseline: $base has no $file yet, nothing to compare"
    continue
  fi
  # A comment line first: awk tells the two files apart by the first one's rows.
  { echo '# base'; git show "$base:$file"; } >"$old"
  rows=$(added_debt "$old" "$file")
  [ -z "$rows" ] || debt+="$file"$'\n'"$rows"$'\n'
done

[ -n "$debt" ] || { echo "size baseline: nothing added or raised since $base"; exit 0; }
printf 'size baseline: added or raised since %s:\n%s' "$base" "$debt"
if [ "${SIZE_APPROVED:-}" = true ]; then
  echo "allowed by the size-approved label"
  exit 0
fi
echo "Split on responsibility instead. Only the owner can approve this."
exit 1
