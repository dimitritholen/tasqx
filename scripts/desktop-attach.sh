#!/usr/bin/env bash
#
# Attach the desktop installers to the GitHub release of a tag (D334).
#
#   RELEASE_TAG=v1.2.3 GITHUB_REPOSITORY=<owner>/<repo> \
#     scripts/desktop-attach.sh <installers-dir>
#
# <installers-dir> is what desktop-installers.sh wrote. Running it twice gives
# the same release: a file of the same name is replaced, and so is the "Tasqx
# Desktop" section of the notes. It creates no release and no tag, and touches
# no file whose name does not start with tasqx-desktop-.
#
# WAIT_MINUTES (default 0) is how long to wait for the release to appear:
# release.yml publishes it after the CLI's own builds, which on a tag push are
# slower than these. That workflow never waits for this one.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
dir="${1:?usage: $0 <installers-dir>}"
tag="${RELEASE_TAG:?RELEASE_TAG is not set}"
repo="${GITHUB_REPOSITORY:?GITHUB_REPOSITORY is not set}"
heading="## Tasqx Desktop"

fail() {
    echo "::error::desktop-attach: $*"
    exit 1
}

[[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || fail "'$tag' is not a version tag"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

wait_for_release() {
    local tries=$((${WAIT_MINUTES:-0} * 2))
    until gh release view "$tag" --repo "$repo" --json tagName >/dev/null 2>"$work/err"; do
        if [ "$tries" -le 0 ]; then
            fail "no release for $tag to attach to ($(tail -n 1 "$work/err")). Once it exists, re-run this job, or run: gh workflow run desktop.yml -f tag=$tag"
        fi
        tries=$((tries - 1))
        echo "waiting for the $tag release"
        sleep "${POLL_SECONDS:-30}"
    done
}

# The installers must come from the commit the tag names NOW: a tag moved
# during the build would otherwise publish the old commit under the new one.
check_commit() {
    local built tagged
    built="$(cat "$dir/commit.txt")"
    tagged="$(gh api "repos/$repo/commits/refs/tags/$tag" --jq .sha)" || fail "cannot read the commit of $tag"
    [ "$built" = "$tagged" ] || fail "the installers were built from $built, but $tag is $tagged"
}

check_files() {
    local file
    files=("$dir/tasqx-desktop-$tag-"*)
    [ "${#files[@]}" -eq 12 ] || fail "expected 6 installers and 6 checksums in $dir, found ${#files[@]} files"
    for file in "${files[@]}"; do
        [ -s "$file" ] || fail "$file is empty"
    done
}

# GitHub reports the SHA-256 of every file it holds; compare it with the
# checksum published beside it, so a cut-off upload is a red run.
check_uploaded() {
    local file name want
    gh release view "$tag" --repo "$repo" --json assets \
        --jq '.assets[] | .name + " " + .digest' >"$work/assets"
    for file in "$dir/tasqx-desktop-$tag-"*.sha256; do
        name="$(basename "$file" .sha256)"
        want="$(cut -c1-64 "$file")"
        grep -qxF "$name sha256:$want" "$work/assets" || fail "$name on the release does not match its checksum"
        echo "attached: $name"
    done
}

# Drop the section wherever it stands, then put the current one last.
write_notes() {
    gh release view "$tag" --repo "$repo" --json body --jq .body | tr -d '\r' >"$work/old"
    awk -v h="$heading" '
        $0 == h { skip = 1; next }
        skip && (/^## / || /^\*\*Full Changelog\*\*/) { skip = 0 }
        skip { next }
        /^[[:space:]]*$/ { blank = blank "\n"; next }
        { printf "%s%s\n", blank, $0; blank = "" }
    ' "$work/old" >"$work/new"
    if [ -s "$work/new" ]; then echo >>"$work/new"; fi
    bash "$here/desktop-release-notes.sh" ready "$tag" >>"$work/new"
    if cmp -s "$work/old" "$work/new"; then
        echo "the notes already carry the section"
        return 0
    fi
    gh release edit "$tag" --repo "$repo" --notes-file "$work/new" >/dev/null
    echo "the notes carry the section"
}

check_files
wait_for_release
check_commit
gh release upload "$tag" "${files[@]}" --repo "$repo" --clobber
check_uploaded
write_notes
