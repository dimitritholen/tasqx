#!/usr/bin/env bash
# Install Ubuntu packages on a CI runner without waiting for hours on a slow
# mirror: scripts/apt-install.sh <package>...
#
# apt gives up on a mirror that says nothing, not on one that hands out a few
# kilobytes a second. So the lists and the download each get a limit on the
# clock and one more try. The new try is a new connection, which is often a
# fast one, and apt goes on from the part it already has. Only the download is
# ever stopped: the packages are unpacked from disk afterwards, without a limit.
#
# APT_LIMIT is the limit of one download in seconds.
set -euo pipefail

[ $# -gt 0 ] || { echo "usage: scripts/apt-install.sh <package>..." >&2; exit 2; }
limit="${APT_LIMIT:-300}"
lists_limit=120

# In a file, so it also holds for the apt that Playwright starts later.
sudo tee /etc/apt/apt.conf.d/99-tasqx-ci >/dev/null <<'CONF'
Acquire::Retries "3";
Acquire::http::Timeout "30";
Acquire::https::Timeout "30";
DPkg::Lock::Timeout "60";
CONF

# within <seconds> <what it does> <command>...
within() {
  local seconds="$1" what="$2" code=0
  shift 2
  sudo timeout -k 10 "$seconds" "$@" || code=$?
  case "$code" in
    0) return 0 ;;
    124 | 137) problem="$what was stopped after $seconds seconds" ;;
    *) problem="$what failed with exit code $code" ;;
  esac
  echo "$problem; what apt was still fetching:"
  sudo find /var/lib/apt/lists/partial /var/cache/apt/archives/partial \
    -type f -printf '  %f, %s bytes so far\n' 2>/dev/null || true
  return 1
}

fetch() {
  within "$lists_limit" "reading the package lists" apt-get update &&
    within "$limit" "downloading $*" apt-get install -y --download-only "$@"
}

if ! fetch "$@"; then
  echo "::warning::apt: $problem; trying once more"
  if ! fetch "$@"; then
    echo "::error::apt: $problem, twice; the package mirror is slow or down, so run this job again later"
    exit 1
  fi
fi
sudo apt-get install -y "$@"
