#!/usr/bin/env bash
#
# Turn the bundles the Desktop workflow built into the files a release carries
# (D334): one clear name per installer, and a .sha256 beside each.
#
#   scripts/desktop-installers.sh <bundles-dir> <out-dir>
#
# <bundles-dir> holds one directory per runner, as actions/download-artifact
# leaves them: tasqx-desktop-ubuntu-latest and so on, each with the commit.txt
# its build wrote. RELEASE_TAG names the release; when it is empty (a pull
# request, a push to main) the workspace version stands in, so every run that
# builds also rehearses the naming.
#
# It fails when an installer is missing or ambiguous, when one carries another
# version than the tag, and when the three systems were not built from one
# commit. It reaches no network and publishes nothing.
set -euo pipefail

fail() {
    echo "::error::desktop-installers: $*"
    exit 1
}

[ $# -eq 2 ] || fail "usage: $0 <bundles-dir> <out-dir>"
bundles="$1"
out="$2"

tag="${RELEASE_TAG:-}"
if [ -z "$tag" ]; then
    tag="v$(grep -m1 '^version = "' "$(dirname "$0")/../Cargo.toml" | cut -d'"' -f2)"
fi
# A tag name is untrusted text: nothing but a version gets into a file name.
[[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || fail "'$tag' is not a version tag"
version="${tag#v}"

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -c1-64
    else
        shasum -a 256 "$1" | cut -c1-64
    fi
}

# place <runner> <kind-dir> <what tauri names it> <the release's suffix>
place() {
    local dir="$bundles/tasqx-desktop-$1/$2" found name sum
    found="$(find "$dir" -maxdepth 1 -type f -name "$3" 2>/dev/null || true)"
    [ -n "$found" ] || fail "no $3 in $dir"
    [ "$(printf '%s\n' "$found" | wc -l)" -eq 1 ] || fail "more than one $3 in $dir"
    name="tasqx-desktop-${tag}-$4"
    cp "$found" "$out/$name"
    sum="$(sha256_of "$out/$name")"
    printf '%s  %s\n' "$sum" "$name" >"$out/$name.sha256"
    echo "$name"
}

commit=""
for runner in windows-latest macos-latest ubuntu-latest; do
    file="$bundles/tasqx-desktop-$runner/commit.txt"
    [ -s "$file" ] || fail "no commit.txt from $runner"
    built="$(tr -d '\r\n' <"$file")"
    [ -z "$commit" ] || [ "$commit" = "$built" ] || fail "$runner built $built, another system built $commit"
    commit="$built"
done

rm -rf "$out"
mkdir -p "$out"
# The architecture is part of what is looked for, so a runner image that moves
# to another one fails here and does not ship under the old name.
place windows-latest nsis "*_${version}_x64-setup.exe" windows-x64-setup.exe
place windows-latest msi "*_${version}_x64_*.msi" windows-x64.msi
place macos-latest dmg "*_${version}_aarch64.dmg" macos-arm64.dmg
place ubuntu-latest appimage "*_${version}_amd64.AppImage" linux-x64.AppImage
place ubuntu-latest deb "*_${version}_amd64.deb" linux-x64.deb
place ubuntu-latest rpm "*-${version}-*.x86_64.rpm" linux-x64.rpm
# Read by desktop-attach.sh, and not attached itself.
printf '%s\n' "$commit" >"$out/commit.txt"
echo "built from $commit"
