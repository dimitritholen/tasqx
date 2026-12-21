#!/usr/bin/env bash
#
# Print the "Tasqx Desktop" section of a release's notes (D334).
#
#   scripts/desktop-release-notes.sh pending v1.2.3   what release.yml publishes
#   scripts/desktop-release-notes.sh ready v1.2.3     once the installers are on
#
# release.yml creates the release without waiting for the desktop build, so its
# notes say where the installers are until desktop-attach.sh swaps in the
# `ready` text. A desktop build that fails leaves the `pending` text standing,
# which is how the release page itself says that the installers are missing.
set -euo pipefail

mode="${1:-}"
tag="${2:-}"
repo="https://github.com/dimitritholen/tasqx"
if [ -z "$tag" ] || { [ "$mode" != pending ] && [ "$mode" != ready ]; }; then
    echo "usage: $0 pending|ready <tag>" >&2
    exit 2
fi

if [ "$mode" = pending ]; then
    cat <<END
## Tasqx Desktop

The desktop app's installers are not on this release yet. They are built apart
from the command-line files and added here when their checks pass. If they are
still missing after an hour, that build failed: see the
[Desktop runs](${repo}/actions/workflows/desktop.yml).
END
    exit 0
fi

f="tasqx-desktop-${tag}"
cat <<END
## Tasqx Desktop

Installers for the desktop app are among the files below. Take one:

| System | File |
|---|---|
| Windows (x64) | \`${f}-windows-x64-setup.exe\` installs for you alone, without administrator rights. \`${f}-windows-x64.msi\` installs for every user and asks for them. |
| macOS (Apple silicon) | \`${f}-macos-arm64.dmg\` |
| Linux (x64) | \`${f}-linux-x64.deb\` for Debian and Ubuntu, \`${f}-linux-x64.rpm\` for Fedora and openSUSE, \`${f}-linux-x64.AppImage\` for the rest |

- **The app needs the tasqx CLI.** [Install it](${repo}#1-install) first and
  keep \`tasqx daemon\` running; without it the app shows Offline.
- **The installers are not signed**, so your system warns about them. On
  Windows, SmartScreen says "Windows protected your PC": choose "More info",
  then "Run anyway". On macOS, Gatekeeper refuses the first start: close that
  message, then choose "Open Anyway" under System Settings, Privacy & Security.
- Each file has a \`.sha256\` beside it. There is no build for Intel Macs or for
  ARM Windows and ARM Linux yet.
END
