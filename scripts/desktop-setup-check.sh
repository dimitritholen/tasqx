#!/usr/bin/env bash
#
# Install, start and uninstall the Windows setup.exe (D334), the file the
# release notes name first. desktop-release-check.sh does the same for the
# .msi; this one checks what differs, the installer.
#
#   scripts/desktop-setup-check.sh [path to the setup.exe]
#   scripts/desktop-setup-check.sh --start-only <path to tasqx-desktop.exe>
#
# The app counts as started when it dials the daemon's pipe: its page does
# that, so the window, WebView2 and the page all have to work first. Every part
# has a time limit. It installs for the current user, so it refuses to run
# where the app already is, and never replaces a maintainer's own install.
set -euo pipefail
cd "$(dirname "$0")/.."

fail() {
    echo "FAIL  $*" >&2
    exit 1
}

app=""
stop_app() {
    [ -n "$app" ] || return 0
    taskkill //PID "$(cat "/proc/$app/winpid" 2>/dev/null)" //T //F >/dev/null 2>&1 || true
    app=""
}
trap stop_app EXIT

# Start the app against a pipe that only listens, and wait for it to dial.
starts() {
    local pipe="tqx-setup-$$"
    TASQX_SOCK="$pipe" "$1" &
    app=$!
    timeout -k 5 60 powershell -NoProfile -Command "
        \$pipe = New-Object IO.Pipes.NamedPipeServerStream('$pipe', 'InOut', 1, 'Byte', 'Asynchronous')
        if (-not \$pipe.WaitForConnectionAsync().Wait(45000)) { exit 1 }" ||
        fail "the app did not dial its daemon in 45 s"
    kill -0 "$app" 2>/dev/null || fail "the app exited during start-up"
    echo "ok    started, and its page dialled the daemon's address"
    stop_app
}

if [ "${1:-}" = --start-only ]; then
    starts "$2"
    exit 0
fi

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
exe="$installed/tasqx-desktop.exe"
key='HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Tasqx Desktop'
registered() { reg query "$key" >/dev/null 2>&1; }
gone() { [ ! -e "$installed" ] && ! registered; }
gone || fail "Tasqx Desktop is already installed for this user; not touching it"
had_data=false
[ ! -e "$data" ] || had_data=true

# `//S`: Git Bash would turn a lone /S into a drive path.
timeout -k 5 120 "$setup" //S || fail "the installer failed or took over 120 s ($?)"
[ -f "$exe" ] || fail "installed, but there is no $exe"
registered || fail "installed, but Windows lists no uninstaller"
echo "ok    installed: $exe"

starts "$exe"

# The uninstaller hands over to a copy of itself and may return at once.
timeout -k 5 60 "$installed/uninstall.exe" //S || fail "the uninstaller failed or took over 60 s ($?)"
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
    [ ! -e "$data" ] || fail "uninstalled, but the app's data is still in $data"
fi
echo "ok    uninstalled clean"
