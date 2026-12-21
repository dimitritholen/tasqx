#!/usr/bin/env bash
#
# The desktop installers of a GitHub release (D334): which there are, what they
# are called, and how they get there.
#
#   scripts/desktop-installers.sh commit
#       Print the one commit RELEASE_TAG names.
#   scripts/desktop-installers.sh stage <bundles-dir> <out-dir>
#       Give the bundles the Desktop workflow built their release names, with a
#       .sha256 beside each. <bundles-dir> holds one directory per runner, as
#       actions/download-artifact leaves them, each with the commit.txt its
#       build wrote. Without RELEASE_TAG (a pull request, a push to main) the
#       workspace version stands in, so every run that builds rehearses this.
#   scripts/desktop-installers.sh attach <staged-dir>
#       Put those files on the release of RELEASE_TAG and say so in its notes.
#
# RELEASE_COMMIT is the commit the installers must come from: `commit` answers
# it once, before anything is built, and `stage` and `attach` hold to it.
#
# What `attach` guarantees: it writes that the installers are ready only right
# after reading that all twelve files are on the release as built, that the tag
# still names their commit and that nobody changed the notes. An upload that
# stops halfway leaves files under notes that do not confirm them, and running
# it again completes the set. A release that is complete is not touched. GitHub
# has no conditional write, so an edit in the seconds after that read can win.
# It creates no release and no tag.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
repo="${GITHUB_REPOSITORY:-}"
tag="${RELEASE_TAG:-}"

# runner | directory | what tauri names it, VERSION filled in | release suffix.
# The architecture is part of what is looked for, so a runner image that moves
# to another one fails `stage` and does not ship under the old name.
inventory='windows-latest|nsis|*_VERSION_x64-setup.exe|windows-x64-setup.exe
windows-latest|msi|*_VERSION_x64_*.msi|windows-x64.msi
macos-latest|dmg|*_VERSION_aarch64.dmg|macos-arm64.dmg
ubuntu-latest|appimage|*_VERSION_amd64.AppImage|linux-x64.AppImage
ubuntu-latest|deb|*_VERSION_amd64.deb|linux-x64.deb
ubuntu-latest|rpm|*-VERSION-*.x86_64.rpm|linux-x64.rpm'

fail() {
    echo "::error::desktop-installers: $*" >&2
    exit 1
}

# A tag name is untrusted text: nothing but a version gets past here.
check_tag() {
    [[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || fail "'$tag' is not a version tag"
}

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum <"$1" | cut -c1-64
    else
        shasum -a 256 <"$1" | cut -c1-64
    fi
}

# The twelve names of a release, an installer and its checksum at a time.
names() {
    local suffix
    while IFS='|' read -r _ _ _ suffix; do
        echo "tasqx-desktop-$tag-$suffix"
        echo "tasqx-desktop-$tag-$suffix.sha256"
    done <<<"$inventory"
}

# --- commit -----------------------------------------------------------------

tag_commit() {
    local sha
    sha="$(gh api "repos/$repo/commits/refs/tags/$tag" --jq .sha)" || fail "cannot read the commit of $tag"
    [[ "$sha" =~ ^[0-9a-f]{40}$ ]] || fail "$tag names no commit: '$sha'"
    echo "$sha"
}

# --- stage ------------------------------------------------------------------

check_built_from() {
    local runner built
    while IFS='|' read -r runner _; do
        built="$(tr -d '\r\n' <"$1/tasqx-desktop-$runner/commit.txt")" || fail "no commit.txt from $runner"
        [ "$built" = "$RELEASE_COMMIT" ] || fail "$runner built $built, not $RELEASE_COMMIT"
    done <<<"$inventory"
}

stage() {
    local bundles="$1" out="$2" runner kind pattern suffix dir found name
    if [ -z "$tag" ]; then
        tag="v$(grep -m1 '^version = "' "$here/../Cargo.toml" | cut -d'"' -f2)"
    fi
    check_tag
    check_built_from "$bundles"
    rm -rf "$out"
    mkdir -p "$out"
    while IFS='|' read -r runner kind pattern suffix; do
        dir="$bundles/tasqx-desktop-$runner/$kind"
        pattern="${pattern/VERSION/${tag#v}}"
        found="$(find "$dir" -maxdepth 1 -type f -name "$pattern" 2>/dev/null || true)"
        [ -n "$found" ] || fail "no $pattern in $dir"
        [ "$(wc -l <<<"$found")" -eq 1 ] || fail "more than one $pattern in $dir"
        name="tasqx-desktop-$tag-$suffix"
        cp "$found" "$out/$name"
        printf '%s  %s\n' "$(sha256_of "$out/$name")" "$name" >"$out/$name.sha256"
        echo "$name"
    done <<<"$inventory"
}

# --- attach -----------------------------------------------------------------

# release.yml publishes after the CLI's own, slower builds. `gh release create`
# keeps a draft while it uploads, and that is not a release yet.
wait_for_release() {
    local tries=$((${WAIT_MINUTES:-0} * 2)) draft
    while true; do
        draft="$(gh release view "$tag" --repo "$repo" --json isDraft --jq .isDraft 2>"$work/err")" || draft="$(tail -n 1 "$work/err")"
        if [ "$draft" = false ]; then return 0; fi
        if [ "$draft" = true ]; then draft="it is still a draft"; fi
        if [ "$tries" -le 0 ]; then
            fail "no published release for $tag ($draft). Once it is out, re-run this job, or run: gh workflow run desktop.yml -f tag=$tag"
        fi
        tries=$((tries - 1))
        echo "waiting for the $tag release"
        sleep "${POLL_SECONDS:-30}"
    done
}

check_commit() {
    local now
    now="$(tag_commit)"
    [ "$now" = "$RELEASE_COMMIT" ] || fail "$tag moved: the installers were built from $RELEASE_COMMIT, and it now names $now"
}

# Fill $work/todo with the files the release lacks or holds other bytes of, by
# the SHA-256 GitHub itself reports for what it stores.
compare() {
    local name
    gh release view "$tag" --repo "$repo" --json assets \
        --jq '.assets[] | .name + " " + .digest' >"$work/remote"
    names >"$work/names"
    : >"$work/todo"
    while read -r name; do
        [ -s "$dir/$name" ] || fail "$name is missing from $dir"
        grep -qxF "$name sha256:$(sha256_of "$dir/$name")" "$work/remote" || echo "$name" >>"$work/todo"
    done <"$work/names"
}

check_ready() {
    compare
    [ ! -s "$work/todo" ] || fail "not on the release as built: $(tr '\n' ' ' <"$work/todo")"
    check_commit
}

# shellcheck disable=SC2016 # awk's own $0
# Exits 3 when the markers are not one matched pair.
rewrite='
    function put(  line) { while ((getline line < section) > 0) print line; done = 1 }
    { bare = $0; sub(/\r$/, "", bare) }
    marked && bare == begin { if (done || skip) exit (bad = 3); put(); skip = 1; next }
    marked && bare == end { if (!skip) exit (bad = 3); skip = 0; next }
    marked && skip { next }
    !marked && !done && bare == "## Tasqx Desktop" { put(); print ""; skip = 1; next }
    !marked && skip && (bare ~ /^#+ / || bare ~ /^\*\*Full Changelog\*\*/) { skip = 0 }
    # A heading can also be a paragraph with a line of = or - under it.
    !marked && skip && held != "" && bare ~ /^ ? ? ?(=+|-+)[ \t]*$/ { printf "%s", held; skip = 0 }
    !marked && skip { held = bare ~ /^[ \t]*$/ ? "" : held $0 "\n"; next }
    { print }
    END {
        if (bad || (marked && (skip || !done))) exit 3
        if (!done) { print ""; put() }
    }'

read_body() { gh release view "$tag" --repo "$repo" --json body --jq .body; }

# write_notes pending|ready: replace the generated section and nothing else.
# It stands between two markers. Notes without them (v0.17.0) have the section
# replaced from its heading to the next one; notes with neither get it last.
# The text is rendered first, so that nothing stands between the last look at
# the release and the write.
write_notes() {
    local body marked=0 begin='<!-- tasqx-desktop:begin -->' end='<!-- tasqx-desktop:end -->'
    body="$(read_body)" || fail "cannot read the notes of $tag"
    bash "$here/desktop-release-notes.sh" "$1" "$tag" >"$work/section"
    if [[ "$body" == *"$begin"* || "$body" == *"$end"* ]]; then marked=1; fi
    awk -v section="$work/section" -v begin="$begin" -v end="$end" -v marked="$marked" \
        "$rewrite" <<<"$body" >"$work/new" || fail "the markers in the notes of $tag are not one pair; repair them by hand"
    if [ "$1" = ready ]; then check_ready; fi
    [ "$(read_body)" = "$body" ] || fail "someone edited the notes of $tag just now; re-run this job"
    if [ "$(cat "$work/new")" = "$body" ]; then
        echo "the notes already say: $1"
        return 0
    fi
    gh release edit "$tag" --repo "$repo" --notes-file "$work/new" >/dev/null
    echo "the notes now say: $1"
}

attach() {
    local name files=()
    dir="$1"
    work="$(mktemp -d)"
    trap 'rm -rf "$work"' EXIT
    check_tag
    wait_for_release
    check_commit
    compare
    if [ -s "$work/todo" ]; then
        write_notes pending
        while read -r name; do files+=("$dir/$name"); done <"$work/todo"
        gh release upload "$tag" "${files[@]}" --repo "$repo" --clobber
    fi
    write_notes ready
}

case "${1:-} $#" in
"commit 1")
    check_tag
    tag_commit
    ;;
"stage 3") stage "$2" "$3" ;;
"attach 2") attach "$2" ;;
*) fail "usage: $0 commit | stage <bundles-dir> <out-dir> | attach <staged-dir>" ;;
esac
