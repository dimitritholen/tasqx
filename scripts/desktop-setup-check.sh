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
scratch=""
cleanup() {
    stop_app
    [ -z "$scratch" ] || rm -rf "$scratch"
}
trap cleanup EXIT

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

# What runs from the install folder, and WebView2's helpers: those run from
# Microsoft's folder, but on this app's data. A process on its way out can have
# lost its path already, so the app counts by name then.
running() {
    FOLDER="$(cygpath -w "$installed")" DATA="$(cygpath -w "$data")" timeout -k 5 60 powershell -NoProfile -Command "
        \$ErrorActionPreference = 'Stop'
        Get-CimInstance Win32_Process | Where-Object {
            \"\$(\$_.ExecutablePath)\".StartsWith(\"\$env:FOLDER\\\", 'OrdinalIgnoreCase') -or
            (-not \$_.ExecutablePath -and \$_.Name -eq 'tasqx-desktop.exe') -or
            (\$_.Name -eq 'msedgewebview2.exe' -and
                \"\$(\$_.CommandLine)\".IndexOf(\"\$env:DATA\\\", [StringComparison]::OrdinalIgnoreCase) -ge 0)
        } | ForEach-Object { \"\$(\$_.ProcessId) \$(\$_.Name) \$(\$_.ExecutablePath)\" }" | tr -d '\r'
}

# taskkill returns before the processes are gone.
wait_until_closed() {
    local left=""
    for _ in $(seq 30); do
        left="$(running)" || fail "could not list the processes of $installed"
        [ -n "$left" ] || return 0
        sleep 1
    done
    fail "the app was stopped, but after 30 tries this still runs:"$'\n'"$left"
}

# Everything that is left, one line each.
leftovers() {
    [ ! -e "$installed" ] || find "$installed" | sed 's/^/  file      /'
    ! registered || echo "  registry  $key"
    { running || echo "(could not list them)"; } | sed 's/^/  process   /'
}
gone || fail "Tasqx Desktop is already installed for this user; not touching it"
had_data=false
[ ! -e "$data" ] || had_data=true

# `//S`: Git Bash would turn a lone /S into a drive path.
timeout -k 5 120 "$setup" //S || fail "the installer failed or took over 120 s ($?)"
[ -f "$exe" ] || fail "installed, but there is no $exe"
registered || fail "installed, but Windows lists no uninstaller"
echo "ok    installed: $exe"

starts "$exe"
wait_until_closed

# uninstall.exe starts a copy of itself, and the copy tries once to delete the
# original. On a busy machine the original is still exiting by then: it stays
# behind, and nothing says so. So make that copy here and start it the way
# uninstall.exe does (`_?=` and the folder, last and unquoted, which Git Bash
# cannot pass). It also gives the exit code of the uninstall itself.
scratch="$(mktemp -d)"
cp "$installed/uninstall.exe" "$scratch/uninstall.exe"
COPY="$(cygpath -w "$scratch/uninstall.exe")" FOLDER="$(cygpath -w "$installed")" \
    timeout -k 5 60 powershell -NoProfile -Command "
        \$ErrorActionPreference = 'Stop'
        exit (Start-Process \$env:COPY -ArgumentList \"/S _?=\$env:FOLDER\" -Wait -PassThru).ExitCode" ||
    fail "the uninstaller failed or took over 60 s ($?); left:"$'\n'"$(leftovers)"
for _ in $(seq 10); do
    if gone; then break; fi
    sleep 1
done
gone || fail "uninstalled, but this is left:"$'\n'"$(leftovers)"
if ! $had_data; then
    for _ in $(seq 10); do
        if rm -rf "$data" 2>/dev/null; then break; fi
        sleep 1
    done
    [ ! -e "$data" ] || fail "uninstalled, but the app's data is still in $data"$'\n'"$(leftovers)"
fi
echo "ok    uninstalled clean"
