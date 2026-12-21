#!/usr/bin/env bash
#
# Print the "Tasqx Desktop" section of a release's notes, between the markers
# desktop-installers.sh finds it by (D334).
#
#   scripts/desktop-release-notes.sh pending v1.2.3   until the set is confirmed
#   scripts/desktop-release-notes.sh ready v1.2.3     once all of it is verified
#
# release.yml publishes the `pending` text, because it does not wait for the
# desktop build. That text has to be true while the build runs, after it
# failed, beside half a set of files, and beside a whole one when the run
# stopped before it could confirm it.
set -euo pipefail

mode="${1:-}"
tag="${2:-}"
repo="https://github.com/dimitritholen/tasqx"
guide="$repo/blob/main/docs/wiki/Getting-Started.md#the-desktop-app"
if [ -z "$tag" ] || { [ "$mode" != pending ] && [ "$mode" != ready ]; }; then
    echo "usage: $0 pending|ready <tag>" >&2
    exit 2
fi

echo "<!-- tasqx-desktop:begin -->"
if [ "$mode" = pending ]; then
    cat <<END
## Tasqx Desktop

The desktop app's installers are not confirmed yet. They are built apart from
the command-line files, and a check of all of them comes last. Use a
\`tasqx-desktop-\` file from this release once this section lists it. The
[Desktop runs](${repo}/actions/workflows/desktop.yml) show how far that is.
END
else
    f="tasqx-desktop-${tag}"
    cat <<END
## Tasqx Desktop

Installers for the desktop app are among the files below. Take one:

| System | File |
|---|---|
| Windows (x64) | \`${f}-windows-x64-setup.exe\` installs for you alone. \`${f}-windows-x64.msi\` installs for every user and asks for administrator rights. |
| macOS (Apple silicon) | \`${f}-macos-arm64.dmg\` |
| Debian, Ubuntu (x64) | \`${f}-linux-x64.deb\` |
| Fedora, openSUSE (x64) | \`${f}-linux-x64.rpm\` |
| Ubuntu 26.04 or newer (x64), without installing | \`${f}-linux-x64.AppImage\`, which needs glibc 2.43 |

- **The app needs the tasqx CLI.** [Install it](${repo}#1-install) first and
  keep \`tasqx daemon\` running; without it the app shows Offline.
- **The installers are not signed**, so your system warns about them. On
  Windows, SmartScreen says "Windows protected your PC": choose "More info",
  then "Run anyway". On macOS, Gatekeeper refuses the first start: close that
  message, then choose "Open Anyway" under System Settings, Privacy & Security.
- The [guide](${guide}) has the install commands and the Linux versions the app
  was started on. If the AppImage stops with a FUSE error, start it with
  \`APPIMAGE_EXTRACT_AND_RUN=1\` in front.
- There is no build for Intel Macs, ARM Windows or ARM Linux.
- Each file has a \`.sha256\` beside it.
END
fi
echo "<!-- tasqx-desktop:end -->"
