#!/usr/bin/env bash
# Compute the next [workspace.package] version from Conventional Commits
# since the last vX.Y.Z tag, and write it into Cargo.toml.
#
# Bump rule, highest wins: any commit with `!` before the `:` or a
# `BREAKING CHANGE:` footer -> major; any `feat(...)`/`feat:` -> minor;
# any `fix(...)`/`fix:` -> patch; otherwise (docs/test/chore/refactor/etc.
# only) -> no bump, exit 0 without touching anything.
#
# This is a local tool, run by hand as part of the release step (see
# CONTRIBUTING.md, "Releasing": local ff-merge into main, no PR, no
# CI bot committing to main). It never tags or pushes.
#
# Usage:
#   scripts/bump-version.sh            # print the computed version, change nothing
#   scripts/bump-version.sh --apply    # also write Cargo.toml and refresh Cargo.lock
set -euo pipefail
cd "$(dirname "$0")/.."

apply=false
if [[ "${1:-}" == "--apply" ]]; then
    apply=true
elif [[ "${1:-}" != "" ]]; then
    echo "usage: $0 [--apply]" >&2
    exit 2
fi

last_tag="$(git describe --tags --abbrev=0 --match 'v*' 2>/dev/null || true)"
range="HEAD"
if [[ -n "$last_tag" ]]; then
    range="${last_tag}..HEAD"
fi

# Subjects decide feat/fix; the full message body (subjects and bodies
# concatenated, one blob) only needs a substring check for the
# `BREAKING CHANGE:` footer, so it never needs splitting into records.
subjects="$(git log --format='%s' $range 2>/dev/null || true)"
bodies="$(git log --format='%B' $range 2>/dev/null || true)"

if [[ -z "$subjects" ]]; then
    echo "no commits since ${last_tag:-the start of history} — nothing to bump" >&2
    exit 0
fi

bump=none
if grep -qE '^BREAKING CHANGE:' <<<"$bodies" || grep -qE '^[a-zA-Z]+(\([^)]*\))?!:' <<<"$subjects"; then
    bump=major
elif grep -qE '^feat(\([^)]*\))?:' <<<"$subjects"; then
    bump=minor
elif grep -qE '^fix(\([^)]*\))?:' <<<"$subjects"; then
    bump=patch
fi

current="$(grep -m1 '^version = "' Cargo.toml | sed -E 's/version = "([^"]+)"/\1/')"
IFS='.' read -r major minor patch <<<"$current"

case "$bump" in
none)
    echo "no feat/fix commits since ${last_tag:-the start of history} (only docs/test/chore/etc.) — version stays ${current}" >&2
    exit 0
    ;;
major)
    new="$((major + 1)).0.0"
    ;;
minor)
    new="${major}.$((minor + 1)).0"
    ;;
patch)
    new="${major}.${minor}.$((patch + 1))"
    ;;
esac

if $apply; then
    # perl, not sed -i: BSD sed takes -i's argument as a backup suffix and
    # has no GNU `0,/re/` address, so on macOS the sed form wrote nothing
    # and left a `Cargo.toml-E` behind.
    perl -pi -e "if (!\$done && s/^version = \"[^\"]+\"/version = \"${new}\"/) { \$done = 1 }" Cargo.toml
    # tasqx-cli's path dependency on tasqx-core, and the connectors'
    # (tasqx-remote-dir, tasqx-remote-r2) dev-dependency on it, pin a literal version requirement rather than inheriting workspace.package.version (Cargo
    # has no `version.workspace = true` for a dependency's version req) —
    # left at the old value this is a silent staleness, not an error, until
    # someone tries to publish. Bump it alongside.
    perl -pi -e "s/(tasqx-core = \{ path = \"\.\.\/tasqx-core\", version = \")[^\"]+(\")/\${1}${new}\$2/" \
        crates/tasqx-cli/Cargo.toml crates/tasqx-remote-dir/Cargo.toml crates/tasqx-remote-r2/Cargo.toml
    # Keep Cargo.lock's own recorded crate versions in sync immediately,
    # rather than leaving that for whoever next runs a cargo command to
    # discover as an unexplained lockfile diff.
    cargo check --workspace --quiet --offline || cargo check --workspace --quiet
    # Tasqx Desktop carries the workspace's version (scripts/desktop-release-check.sh
    # fails a bundle whose version differs), but it is its own npm project and
    # its own Cargo workspace, so nothing above reaches it. The first
    # `"version"` / `version =` in each file is the app's own; the npm
    # lockfile records it twice (the root and its `packages[""]` entry), and
    # the Cargo lockfile once, on the line after its name.
    d=apps/tasqx-desktop
    for f in "$d/package.json" "$d/src-tauri/tauri.conf.json"; do
        perl -pi -e "if (!\$done && s/^  \"version\": \"[^\"]+\"/  \"version\": \"${new}\"/) { \$done = 1 }" "$f"
    done
    perl -pi -e "if (\$n < 2 && s/^(  (?:    )?)\"version\": \"[^\"]+\"/\${1}\"version\": \"${new}\"/) { \$n++ }" "$d/package-lock.json"
    perl -pi -e "if (!\$done && s/^version = \"[^\"]+\"/version = \"${new}\"/) { \$done = 1 }" "$d/src-tauri/Cargo.toml"
    perl -0pi -e "s/(name = \"tasqx-desktop\"\r?\nversion = \")[^\"]+/\${1}${new}/" "$d/src-tauri/Cargo.lock"
    # The connector guide shows a real reply of tasqx-remote-dir, version and
    # all. tests/readme/version_sites.rs fails when any site here is missed.
    perl -pi -e "if (!\$done && s/^  \"version\": \"[^\"]+\"/  \"version\": \"${new}\"/) { \$done = 1 }" docs/guides/writing-a-connector.md
    echo "bumped ${current} -> ${new} (${bump}), Cargo.toml, tasqx-cli's tasqx-core dependency, Cargo.lock, Tasqx Desktop's five version sites and the connector guide written"
else
    echo "${current} -> ${new} (${bump})"
fi
