#!/usr/bin/env bash
#
# Sourced by brew-formula.sh and scoop-manifest.sh, not run: reads the checksum
# the release workflow published for one archive.

# checksum_for <dir> <archive>: print the SHA-256 in <dir>/<archive>.sha256.
#
# The file has to be exactly what release.yml writes, `<sum>  <archive>` on one
# line. Anything else fails and names the file, because an empty or wrong sum
# renders into a package that looks finished. The zip's file is written on
# Windows and ends in CRLF.
#
# Assign the result to a variable BEFORE a heredoc. Inside one, a failing
# `$(...)` ends only its own subshell: `set -e` does not see it, and the render
# goes on with an empty sum and exits 0.
checksum_for() {
    local dir="$1" archive="$2" line
    local file="${archive}.sha256"
    if [ ! -f "${dir}/${file}" ]; then
        echo "the release has no ${file}" >&2
        return 1
    fi
    line="$(tr -d '\r' <"${dir}/${file}")"
    # The digits are spelled out: in some locales `a-f` matches capitals too.
    if ! [[ "$line" =~ ^([0123456789abcdef]{64})\ \ (.*)$ ]] ||
        [ "${BASH_REMATCH[2]}" != "$archive" ]; then
        echo "${file} is not one '<sha256>  ${archive}' line; it holds: '${line}'" >&2
        return 1
    fi
    printf '%s\n' "${BASH_REMATCH[1]}"
}
