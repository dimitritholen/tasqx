#!/usr/bin/env bash
#
# Check the token that bumps the Homebrew tap and the Scoop bucket (D295).
#
# release.yml runs this before it publishes anything, because the bump job
# runs after: v0.16.0 went out with an expired PACKAGE_REPOS_TOKEN, its bump
# job died on "401 Bad credentials", and the tap and bucket stayed two
# releases behind. A token the bump cannot use now stops the run while there
# is still nothing to fall behind.
#
#   GH_TOKEN=<the PAT> scripts/package-token-check.sh
#
# What it proves: the token authenticates, and it can read both repositories.
# What it cannot prove without writing: that it may push and open pull
# requests there. A dispatch run of release.yml exercises the clones; only a
# real tag exercises the push.
#
# It also reads the expiry GitHub reports for the token and warns when fewer
# than PACKAGE_TOKEN_WARN_DAYS (default 30) days are left.
set -euo pipefail

OWNER="dimitritholen"
REPOS=(homebrew-tasqx scoop-tasqx)
WARN_DAYS="${PACKAGE_TOKEN_WARN_DAYS:-30}"
WHAT="the PACKAGE_REPOS_TOKEN secret, a fine-grained PAT with contents and pull-requests read/write on ${OWNER}/homebrew-tasqx and ${OWNER}/scoop-tasqx"

if [ -z "${GH_TOKEN:-}" ]; then
    echo "::error::${WHAT}, is not set"
    exit 1
fi

# Seconds since the epoch for a "YYYY-MM-DD HH:MM:SS UTC" stamp, on GNU date or
# BSD date; empty when neither parses it.
epoch_of() {
    local stamp="${1% UTC}"
    date -u -d "$stamp" +%s 2>/dev/null ||
        date -u -j -f "%Y-%m-%d %H:%M:%S" "$stamp" +%s 2>/dev/null ||
        true
}

err="$(mktemp)"
trap 'rm -f "$err"' EXIT

expiry=""
for repo in "${REPOS[@]}"; do
    if ! reply="$(gh api --include "repos/${OWNER}/${repo}" 2>"$err")"; then
        echo "::error::${WHAT}, cannot read ${OWNER}/${repo} ($(grep -v '^[[:space:]]*$' "$err" | tail -n 1)). It has most likely expired or been revoked: create a new one and store it with gh secret set PACKAGE_REPOS_TOKEN --repo ${OWNER}/tasqx"
        exit 1
    fi
    echo "${OWNER}/${repo}: readable"
    line="$(printf '%s\n' "$reply" | tr -d '\r' | grep -i '^github-authentication-token-expiration:' | head -n 1 || true)"
    if [ -n "$line" ]; then
        expiry="${line#*: }"
    fi
done

if [ -z "$expiry" ]; then
    echo "token reports no expiry"
    exit 0
fi

now="${PACKAGE_TOKEN_NOW:-$(date -u +%s)}"
then_s="$(epoch_of "$expiry")"
if [ -z "$then_s" ]; then
    echo "token expires ${expiry}"
    exit 0
fi
days=$(((then_s - now) / 86400))
if [ "$days" -lt "$WARN_DAYS" ]; then
    echo "::warning::${WHAT}, expires ${expiry}, in ${days} days. Rotate it before the next release: gh secret set PACKAGE_REPOS_TOKEN --repo ${OWNER}/tasqx"
else
    echo "token expires ${expiry}, in ${days} days"
fi
