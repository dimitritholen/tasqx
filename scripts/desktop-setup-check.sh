#!/usr/bin/env bash
#
# Install, start and uninstall the Windows setup.exe (D334), the file the
# release notes name first. desktop-release-check.sh does the same for the
# .msi, with a daemon behind it; this one checks what differs: the installer.
#
#   scripts/desktop-setup-check.sh [path to the setup.exe]
#
# It installs for the current user, so it refuses to run where the app already
# is: a maintainer's own install is never replaced or removed.
set -euo pipefail
cd "$(dirname "$0")/.."

fail() {
    echo "FAIL  $*" >&2
    exit 1
}

setup="${1:-}"
if [ -z "$setup" ]; then
    set -- apps/tasqx-desktop/src-tauri/target/release/bundle/nsis/*-setup.exe
    [ $# -eq 1 ] || fail "expected one setup.exe, found: $*"
    setup="$1"
fi
[ -f "$setup" ] || fail "no setup.exe at $setup"

local_data="$(cygpath -u "$LOCALAPPDATA")"
installed="$local_data/Tasqx Desktop"
data="$local_data/dev.tasqx.desktop"
key='HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Tasqx Desktop'
registered() { reg query "$key" >/dev/null 2>&1; }
gone() { [ ! -e "$installed" ] && ! registered; }
gone || fail "Tasqx Desktop is already installed for this user; not touching it"
had_data=false
[ ! -e "$data" ] || had_data=true

# `//S`: Git Bash would turn a lone /S into a drive path.
"$setup" //S || fail "the installer exited $?"
exe="$installed/tasqx-desktop.exe"
[ -f "$exe" ] || fail "installed, but there is no $exe"
registered || fail "installed, but Windows lists no uninstaller"
echo "ok    installed: $exe"

# A pipe name nothing listens on: the app must start and stay up, Offline.
TASQX_SOCK="tqx-setup-$$" "$exe" &
app=$!
sleep 10
kill -0 "$app" 2>/dev/null || fail "the app exited during start-up"
echo "ok    started, and still running after 10 s"
taskkill //PID "$(cat "/proc/$app/winpid")" //T //F >/dev/null
wait "$app" 2>/dev/null || true

# The uninstaller hands over to a copy of itself and returns at once.
"$installed/uninstall.exe" //S
for _ in $(seq 30); do
    if gone; then break; fi
    sleep 1
done
gone || fail "uninstalled, but $installed or its registry entry is still there"
if ! $had_data; then
    for _ in $(seq 10); do
        if rm -rf "$data" 2>/dev/null; then break; fi
        sleep 1
    done
fi
echo "ok    uninstalled clean"
