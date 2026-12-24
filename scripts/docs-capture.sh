#!/usr/bin/env bash
#
# Capture every screen the documentation site shows, as the ANSI the binary
# really printed, into crates/tasqx-cli/docs-fixtures/.
#
#   TASQX_DB=$PWD/target/scratch.db TASQX=./target/debug/tasqx \
#       scripts/docs-capture.sh --no-daemon             # regenerate
#   TASQX_DB=$PWD/target/scratch.db TASQX=./target/debug/tasqx \
#       scripts/docs-capture.sh --check --no-daemon     # what CI runs
#
# Env:
#   TASQX     binary to drive. MANDATORY — see "Why TASQX is required" below.
#   TASQX_DB  unused: every row below names the store it renders from. It is on
#             the command lines above because CLAUDE.md's dev-build rule asks
#             for a scratch store inline beside any target/debug/tasqx.
#   SETTLE    seconds to wait for a full-screen row's first paint (default 2)
#
# Flags:
#   --check       capture into a temp dir and diff against the committed
#                 fixtures; exit 1 naming every row that differs.
#   --no-daemon   accepted and ignored. Every invocation below already passes
#                 it; the flag exists so the CLAUDE.md dev-build rule can be
#                 satisfied by the command line that calls this script.
#   --dir=PATH    read PATH/manifest.tsv and write/check PATH/*.ansi instead of
#                 crates/tasqx-cli/docs-fixtures, PATH relative to the repo
#                 root. What is embedded into the docs site with
#                 `include_str!` is exactly one directory —
#                 crates/tasqx-cli/docs-fixtures itself, held to naming every
#                 fixture it captures in `fixtures.rs` — so a corpus that must
#                 NOT ship in the guide (e.g. the behaviour baseline,
#                 docs/maintainers/behaviour-baseline.md) lives under its own
#                 --dir instead of growing rows nothing renders.
#
# What it is
#
# One row of docs-fixtures/manifest.tsv is one screen. The clock is pinned to a
# single Wednesday, the store is rebuilt under that pin, and every row is
# rendered at that instant — so a capture is the same bytes on any calendar day
# and a diff means the SCREEN changed (DESIGN.md D149). `tasqx docs` embeds the
# result with `include_str!` and renders it through `ansi_html`, which is why
# these files are committed rather than built: a build of the guide must not
# need tmux, a demo store, or a second copy of the binary.
#
# Why TASQX is required
#
# The other capture scripts default to the `tasqx` on PATH, which on a
# maintainer's machine is their real, installed build. Here that default would
# be actively wrong twice over: the fixtures are meant to show THIS tree's
# screens, and the mutating rows below run `add`, `done`, `start` and
# `annotate`. So the binary is named explicitly or nothing runs.
set -euo pipefail

# Every fixture is a picture of this Wednesday: 2026-09-16, 09:00 UTC. The
# store's history, the dates the screens spell and the stamps the write echoes
# produce all come from it (crates/tasqx-cli/src/clock.rs). Changing it
# regenerates every fixture, which is a whole-tree diff — do it deliberately.
PIN=2026-09-16T09:00:00Z

check=0
dir_override=
for arg in "$@"; do
    case "$arg" in
    --check) check=1 ;;
    --no-daemon) ;;
    --dir=*) dir_override=${arg#--dir=} ;;
    -h | --help)
        sed -n '3,50p' "$0" | sed 's/^# \{0,1\}//'
        exit 0
        ;;
    *)
        echo "docs-capture.sh: unknown argument $arg" >&2
        exit 2
        ;;
    esac
done

root=$(cd "$(dirname "$0")/.." && pwd)
fixtures=$root/crates/tasqx-cli/docs-fixtures
if [ -n "$dir_override" ]; then
    fixtures=$root/$dir_override
fi
manifest=$fixtures/manifest.tsv
demo_db=$root/target/demo/tasks.db
demo_config=$root/target/demo/config

if [ -z "${TASQX:-}" ]; then
    echo "docs-capture.sh: set TASQX to the binary to capture, e.g." >&2
    echo "  cargo build -p tasqx-cli" >&2
    echo "  TASQX_DB=\$PWD/target/scratch.db TASQX=target/debug/tasqx \\" >&2
    echo "      scripts/docs-capture.sh --no-daemon" >&2
    exit 2
fi
command -v "$TASQX" >/dev/null 2>&1 || [ -x "$TASQX" ] || {
    echo "docs-capture.sh: TASQX=$TASQX is not an executable" >&2
    exit 2
}
# Absolute from here on. `TASQX=target/debug/tasqx` (what CI passes, and what
# anyone types from the repo root) is relative to THIS shell's directory, and a
# tmux pane does not necessarily start in it.
case "$TASQX" in
*/*) TASQX=$(cd "$(dirname "$TASQX")" && pwd)/$(basename "$TASQX") ;;
esac
# `-e` (a variable straight into the session environment, no shell in between)
# arrived in tmux 3.2, and it is the only quoting path here: a `printf %q`
# fallback for older tmux was carried by the retired snap-tui.sh, and this
# script runs on CI and on maintainer machines, both of which have 3.2 or
# newer. One quoting path is one place to get it wrong. Git Bash on Windows has
# no tmux of its own; psmux answers the same commands there, and `plain_cells`
# below is what makes its capture the same bytes as tmux's.
command -v tmux >/dev/null || {
    echo "docs-capture.sh: tmux is not on PATH (the full-screen rows need a pty)" >&2
    exit 1
}
tmux_ver=$(tmux -V | sed 's/[^0-9.]*//g')
tmux_major=${tmux_ver%%.*}
tmux_minor=${tmux_ver#*.}
tmux_minor=${tmux_minor%%.*}
if [ "${tmux_major:-0}" -lt 3 ] ||
    { [ "${tmux_major:-0}" -eq 3 ] && [ "${tmux_minor:-0}" -lt 2 ]; }; then
    echo "docs-capture.sh: tmux $tmux_ver is too old; 3.2+ is needed for \`-e\`" >&2
    exit 1
fi

# On Windows `python3` is often the Microsoft Store's stub, which is on PATH and
# runs nothing, so the name is tried rather than looked up.
python=
for candidate in python3 python; do
    if "$candidate" -c 'import sys; sys.exit(sys.version_info[0] != 3)' >/dev/null 2>&1; then
        python=$candidate
        break
    fi
done
if [ -z "$python" ]; then
    echo "docs-capture.sh: no working Python 3 on PATH (the demo store needs it)" >&2
    exit 1
fi

# The guide's markdown is compiled into the binary, and a CRLF inside a code
# span renders as two spaces: a page no LF checkout prints. .gitattributes asks
# for LF, but git applies that only when it next writes the file, so a checkout
# older than the rule still has the old endings.
crlf=$(git -C "$root" ls-files --eol -- docs crates/tasqx-cli/docs-fixtures |
    awk '$2 ~ /crlf|mixed/ { sub(/^[^\t]*\t/, ""); print }')
if [ -n "$crlf" ]; then
    echo "docs-capture.sh: these files have CRLF line endings, so the capture would" >&2
    echo "differ from CI's. Convert them to LF, rebuild, and run this again:" >&2
    printf '%s\n' "$crlf" | sed 's/^/  /' >&2
    exit 1
fi

work=$(mktemp -d)
# A tmux server of our own, on its own socket. A pane inherits the SERVER's
# environment, not this shell's, so a maintainer's already-running tmux would
# have handed every full-screen row whatever that server was started with —
# `COLORTERM`, `NO_COLOR`, `TASQX_THEME` — and the capture would then differ
# between a machine with a tmux open and a runner without one. It also keeps
# this script from appearing in anybody's session list. The server is started
# with `-f /dev/null` for the same reason one layer down: `~/.tmux.conf` is read
# even on a private socket, and a maintainer's `default-terminal`, status line or
# pane border would be part of what the capture records.
tmux_sock=tasqx-docs-$$
cleanup() {
    tmux -L "$tmux_sock" kill-server 2>/dev/null || true
    rm -rf "$work"
}
trap cleanup EXIT

# The environment every row is rendered in, and nothing else. `-u` matters as
# much as the assignments: `NO_COLOR` would strip every colour, `CLICOLOR_FORCE`
# is read beside TASQX_FORCE_COLOR, and `TASQX_THEME` would render the screens
# in whatever theme the capturing machine prefers.
#
# COLORTERM is the one that bites silently, and it is why this function exists.
# The depth detection reads it first and falls back to `TERM=…256color`, so a
# maintainer's terminal (COLORTERM=truecolor) captures `38;2;r;g;b` where a CI
# runner captures `38;5;n` — the same screen, every byte different, and the drift
# job red for everyone except whoever captured last. Truecolor is what these
# screens are designed in, so it is stated here rather than inherited.
clean_env() {
    env -u NO_COLOR -u CLICOLOR -u CLICOLOR_FORCE -u TASQX_THEME -u TASQX_SOCK \
        TZ=UTC COLORTERM=truecolor "$@"
}

if [ "$check" -eq 1 ]; then
    out=$work/new
    mkdir -p "$out"
else
    out=$fixtures
    mkdir -p "$out"
fi

# The store is rebuilt from scratch on every run, under the pin: a fixture has
# to be reproducible from the repository alone, and a store left over from an
# earlier run has whatever the mutating rows of that run did to it.
echo "docs-capture: rebuilding the demo store at $PIN" >&2
TZ=UTC TASQX="$TASQX" TASQX_NOW="$PIN" "$python" "$root/scripts/demo-store.py" >/dev/null

# A copy of the store for one mutating row. `add`, `done`, `start` and
# `annotate` write, and a row that wrote into the shared store would change
# every row captured after it — the screens would then depend on the order of
# the manifest, which is the one thing a fixture must not do. The config dir
# is copied beside it for the same reason: `config set`, `config unset` and
# `theme set` write config.toml (#811).
copy_store() {
    local dest=$1
    cp "$demo_db" "$dest"
    # The write-ahead log and the shared-memory file are part of the store's
    # state: copying tasks.db alone hands the row a snapshot that predates
    # whatever demo-store.py last committed.
    for suffix in -wal -shm; do
        if [ -f "$demo_db$suffix" ]; then
            cp "$demo_db$suffix" "$dest$suffix"
        fi
    done
}

# One spelling for a captured pane, whichever terminal held it.
#
# `capture-pane -e` is cells turned back into escape sequences, and there is
# more than one way to write the same cells: tmux emits what changed, psmux
# restates the whole style. The Windows console also drops the foreground of a
# blank cell before psmux sees it, because nobody can see it either. So the pane
# is read into cells and written out once, the same way everywhere: a blank with
# no underline, reverse or strikethrough takes the foreground of the cell before
# it and keeps only its own background, each change of style restates the whole
# style, and each line ends reset, without trailing blanks. An escape this does
# not know is an error, not a byte passed through.
plain_cells() {
    perl -CSD -ne '
        BEGIN { @codes = (1 .. 5, 7, 8, 9); %style = () }
        chomp; s/\r$//;
        my @cells;
        while (length) {
            if (s/^\e\[([0-9;:]*)m//) {
                my @p = split /[;:]/, $1; @p = (0) unless @p;
                while (@p) {
                    my $c = shift @p; $c = 0 if $c eq "";
                    if ($c == 0) { %style = () }
                    elsif (grep { $_ == $c } @codes) { $style{$c} = 1 }
                    elsif ($c == 22) { delete @style{1, 2} }
                    elsif ($c == 25) { delete $style{5} }
                    elsif ($c >= 23 && $c <= 29) { delete $style{$c - 20} }
                    elsif ($c == 39) { delete $style{fg} }
                    elsif ($c == 49) { delete $style{bg} }
                    elsif ($c == 38 || $c == 48) {
                        my $n = $p[0] == 2 ? 4 : 2;
                        $style{$c == 38 ? "fg" : "bg"} = join ";", $c, splice @p, 0, $n;
                    }
                    elsif (($c >= 30 && $c <= 37) || ($c >= 90 && $c <= 97)) { $style{fg} = $c }
                    elsif (($c >= 40 && $c <= 47) || ($c >= 100 && $c <= 107)) { $style{bg} = $c }
                    else { die "docs-capture: SGR $c on a captured pane is not one plain_cells knows\n" }
                }
            }
            elsif (s/^([^\e])//) { push @cells, [$1, {%style}] }
            else { die "docs-capture: a captured pane holds an escape that is not a style\n" }
        }
        pop @cells while @cells && $cells[-1][0] eq " ";
        my ($out, $now, $before) = ("", "", {});
        for (@cells) {
            my ($ch, $s) = @$_;
            if ($ch eq " " && !grep { $s->{$_} } 4, 7, 9) {
                my %blank = %$before; delete @blank{4, 7, 9, "bg"};
                $blank{bg} = $s->{bg} if defined $s->{bg};
                $s = \%blank;
            }
            my $sgr = join ";", (grep { $s->{$_} } @codes), grep { defined } @$s{qw(fg bg)};
            if ($sgr ne $now) {
                $out .= $sgr eq "" ? "\e[0m" : "\e[0;${sgr}m";
                $now = $sgr;
            }
            $out .= $ch;
            $before = $s;
        }
        print $out, ($now eq "" ? "" : "\e[0m"), "\n";
    ' "$1"
}

# A full-screen row: tmux holds a real pty, `capture-pane -e` gives back the
# cells WITH their SGR. The pane's shell inherits nothing from here, so every
# variable the screen reads is handed over with `-e`, never interpolated into
# shell source (one apostrophe in a value used to be executed there).
#
# The pane command holds the screen open with a trailing `sleep`, and that is
# exactly what makes a FAILURE invisible: `tasqx dashboard --bogus-flag` exits
# 2 in a tenth of a second, the sleep keeps the pane alive anyway, and what gets
# captured and committed is a picture of clap's error message. So the command's
# exit status is written to a file the moment it exits, and a row whose status
# file exists by capture time is a failed row — the same refusal a piped row
# gets — rather than a fixture. A screen that is still running has written
# nothing, which is the whole signal.
capture_tui() {
    local name=$1 cols=$2 rows=$3 keys=$4 db=$5 dest=$6
    shift 6
    local session="docs-$name"
    local status_file="$work/$name.status"
    rm -f "$status_file"
    local pane_cmd
    # The binary goes in through a variable, never as the first word: psmux cuts
    # a leading `/path/to/tasqx` down to `tasqx` and runs the one on PATH, so a
    # Windows capture was a picture of the INSTALLED build and nothing said so.
    pane_cmd="\"\$DOCS_CAPTURE_TASQX\" $(printf '%q ' --no-daemon "$@")"
    # `\$?` is the PANE's shell reading its own exit status, not this one's.
    pane_cmd="$pane_cmd; echo \$? >$(printf '%q' "$status_file"); sleep 300"
    clean_env tmux -f /dev/null -L "$tmux_sock" new-session -d -s "$session" -x "$cols" -y "$rows" \
        -e "DOCS_CAPTURE_TASQX=$TASQX" \
        -e "TASQX_DB=$db" \
        -e "TASQX_CONFIG_DIR=$config" \
        -e "TASQX_NOW=$PIN" \
        -e "TZ=UTC" \
        -e "TASQX_FORCE_COLOR=1" \
        -e "COLORTERM=truecolor" \
        -e "COLUMNS=$cols" \
        "$pane_cmd"
    sleep "${SETTLE:-2}"
    for key in $keys; do
        tmux -L "$tmux_sock" send-keys -t "$session" "$key"
        sleep 0.4
    done
    # Checked here, after the keys and immediately before the capture, so a
    # screen that dies ON a keystroke is caught too and a slow first paint is
    # not mistaken for a death.
    if [ -f "$status_file" ]; then
        local code
        code=$(tr -d '[:space:]' <"$status_file")
        echo "docs-capture: row '$name' exited ($code) instead of holding a" >&2
        echo "screen, so the pane below is an error, not a fixture:" >&2
        tmux -L "$tmux_sock" capture-pane -p -t "$session" 2>/dev/null |
            sed 's/^/  /' | sed '/^ *$/d' >&2 || true
        tmux -L "$tmux_sock" kill-session -t "$session" 2>/dev/null || true
        return 1
    fi
    tmux -L "$tmux_sock" capture-pane -p -e -t "$session" >"$work/pane"
    tmux -L "$tmux_sock" kill-session -t "$session" 2>/dev/null || true
    # Trailing blank rows belong to the PANE, not to the screen: a `pick` list
    # of twelve rows in a forty-row pane would otherwise carry twenty-eight
    # empty lines into the page.
    plain_cells "$work/pane" >"$work/cells" || return 1
    awk '{ buf[NR] = $0 }
         END { last = 0
               for (i = 1; i <= NR; i++) if (buf[i] ~ /[^[:space:]]/) last = i
               for (i = 1; i <= last; i++) print buf[i] }' "$work/cells" >"$dest"
}

# A piped row: stdout AND stderr, because a warning line is part of the screen
# (`add` prints one when it declines a sugar-shaped word, and the site should
# show what a reader would actually see). Piped, but not plain: with
# TASQX_FORCE_COLOR and COLUMNS set, the binary renders the TERMINAL layout
# (the `show`/`brief` card, its field grid), so a change to what a terminal
# prints changes these fixtures too (#714's check-block fix did).
#
# `render` is "color" for every row above, and "plain" for a `pipe-plain`/
# `pipe-plain-mut` row: the same call with TASQX_FORCE_COLOR and TERM left
# unset, which is what a script actually gets piping tasqx with no terminal
# behind it — a code path `[[ "$render" == color ]]` above never exercised, and
# visibly different (no SGR, `-` for `·`, `*` for `▶`; see docs-fixtures/baseline).
#
# Two near-identical bodies rather than a `color_env=()` array threaded
# through one: an empty array subscripted with `"${arr[@]}"` under `set -u` is
# an unbound-variable error on bash 3.2 (macOS's `/usr/bin/env bash`), and this
# script has to run on a maintainer's Mac as much as on CI.
capture_pipe() {
    local render=$1 cols=$2 db=$3 stdin=$4 dest=$5
    shift 5
    local status=0
    if [ "$render" = plain ]; then
        if [ "$stdin" = "-" ]; then
            clean_env TASQX_DB="$db" TASQX_CONFIG_DIR="$config" TASQX_NOW="$PIN" \
                COLUMNS="$cols" \
                "$TASQX" --no-daemon "$@" >"$dest" 2>&1 </dev/null || status=$?
        else
            # `%b` rather than `%s`: an `mcp serve` row's stdin is more than one
            # JSON-RPC message (an `initialize` request, then `tools/list`), and
            # a TSV field cannot hold a real newline. The manifest spells the
            # break as a literal `\n`, which only `%b` expands. No row before
            # this one carried a backslash, so every other stdin column is
            # unchanged by the switch.
            printf '%b' "$stdin" |
                clean_env TASQX_DB="$db" TASQX_CONFIG_DIR="$config" TASQX_NOW="$PIN" \
                    COLUMNS="$cols" \
                    "$TASQX" --no-daemon "$@" >"$dest" 2>&1 || status=$?
        fi
    else
        if [ "$stdin" = "-" ]; then
            clean_env TASQX_DB="$db" TASQX_CONFIG_DIR="$config" TASQX_NOW="$PIN" \
                TASQX_FORCE_COLOR=1 TERM=xterm-256color COLUMNS="$cols" \
                "$TASQX" --no-daemon "$@" >"$dest" 2>&1 </dev/null || status=$?
        else
            printf '%b' "$stdin" |
                clean_env TASQX_DB="$db" TASQX_CONFIG_DIR="$config" TASQX_NOW="$PIN" \
                    TASQX_FORCE_COLOR=1 TERM=xterm-256color COLUMNS="$cols" \
                    "$TASQX" --no-daemon "$@" >"$dest" 2>&1 || status=$?
        fi
    fi
    return $status
}

# A `pipe-isolated` row: like `capture_pipe color`, plus HOME, PATH and the
# working directory pointed away from this machine and this checkout.
#
# Two things a captured row can read answer from whichever machine is
# capturing rather than from the pinned store, both found on CI after passing
# on a Mac (#740 PR #145 review): `ripwire_on_path` (D178) — `tasqx setup`'s
# hint line AND (until task #924 dropped the line) every MCP `initialize`'s
# own `instructions` — scans `$PATH`,
# so it answers differently depending on whether the CAPTURING machine
# happens to have `ripwire` installed. And `session_rulings`' workdir-ancestor
# project inference (D157) reads `std::env::current_dir()`: GitHub Actions
# checks this repo out under `/home/runner/work/tasqx/tasqx`, whose ancestor
# `home` IS one of the demo store's own project names (`scripts/demo-store.py`
# ships one), so `initialize` answered with THAT project's rulings on ubuntu
# and fell through to the store's default project on a Mac, whose checkout
# path matches no project by coincidence. Neither is a rendering difference
# `--check` should tolerate finding, and neither is a reason to exclude the
# row: both answer identically once the row cannot see the real machine.
#
# `$work` (this run's own `mktemp -d`, already torn down by `cleanup`) is
# under `/tmp`, a SIBLING of `/home`, not a descendant of it, so running from
# there rather than from wherever this script was invoked clears the second
# bug the same way a fixed, nonexistent `PATH`/`HOME` clears the first.
capture_pipe_isolated() {
    local cols=$1 db=$2 stdin=$3 dest=$4
    shift 4
    local status=0
    if [ "$stdin" = "-" ]; then
        (
            cd "$work" &&
                clean_env TASQX_DB="$db" TASQX_CONFIG_DIR="$config" TASQX_NOW="$PIN" \
                    TASQX_FORCE_COLOR=1 TERM=xterm-256color COLUMNS="$cols" \
                    HOME=/nonexistent-tasqx-baseline-home \
                    PATH=/nonexistent-tasqx-baseline-path \
                    "$TASQX" --no-daemon "$@"
        ) >"$dest" 2>&1 </dev/null || status=$?
    else
        printf '%b' "$stdin" |
            (
                cd "$work" &&
                    clean_env TASQX_DB="$db" TASQX_CONFIG_DIR="$config" TASQX_NOW="$PIN" \
                        TASQX_FORCE_COLOR=1 TERM=xterm-256color COLUMNS="$cols" \
                        HOME=/nonexistent-tasqx-baseline-home \
                        PATH=/nonexistent-tasqx-baseline-path \
                        "$TASQX" --no-daemon "$@"
            ) >"$dest" 2>&1 || status=$?
    fi
    return $status
}

# The two things a row can print that no pin fixes, rewritten to a stable
# spelling after capture (#811):
#
# - the store and config paths the row ran with, which are this machine's
#   (`config path`, `config store`, and `config set`/`theme set`'s echo of the
#   file they wrote), become `$TASQX_DB` and `$TASQX_CONFIG_DIR`. Git Bash
#   hands a Windows program `C:/...` for its own `/c/...`, and the program
#   joins with a backslash, so both spellings go and the joint becomes `/`;
# - an id minted live at the pin. The engine's v7 ids take their first 48
#   bits from the clock, so under TASQX_NOW those are fixed and only the
#   random tail differs run to run: demo-store.py's live `start` event, which
#   `export` dumps, and the doc `memory add` echoes. Each distinct one becomes
#   `<pin prefix>-7000-8000-<n>`, numbered in order of first appearance in
#   its file, so a dump that quotes the same id twice still says so. An id
#   seeded by demo-store.py is stamped with its own, earlier time and never
#   matches.
pin_id=$("$python" -c 'import datetime, sys
t = datetime.datetime.strptime(sys.argv[1], "%Y-%m-%dT%H:%M:%SZ")
h = "%012x" % (int(t.replace(tzinfo=datetime.timezone.utc).timestamp()) * 1000)
sys.stdout.write(h[:8] + "-" + h[8:])' "$PIN")
native_path() {
    if command -v cygpath >/dev/null 2>&1; then
        cygpath -m "$1"
    else
        printf '%s\n' "$1"
    fi
}
scrub() {
    SCRUB_PIN=$pin_id \
        SCRUB_DB=$db SCRUB_DB_NATIVE=$(native_path "$db") \
        SCRUB_CONFIG=$config SCRUB_CONFIG_NATIVE=$(native_path "$config") perl -pi -e '
        s/(?:\Q$ENV{SCRUB_CONFIG}\E|\Q$ENV{SCRUB_CONFIG_NATIVE}\E)(\\?)/"\$TASQX_CONFIG_DIR" . ($1 ? "\/" : "")/ge;
        s/\Q$ENV{SCRUB_DB}\E|\Q$ENV{SCRUB_DB_NATIVE}\E/\$TASQX_DB/g;
        s/\b(\Q$ENV{SCRUB_PIN}\E-7[0-9a-f]{3}-[0-9a-f]{4}-[0-9a-f]{12})\b/$seen{$1} ||= sprintf("%s-7000-8000-%012x", $ENV{SCRUB_PIN}, ++$n)/ge;
    ' "$1"
}

# A `pipe-new` row: a store nobody has used, after the commands in `$1` have run
# in it, so the start page can show what a reader's own first commands print.
new_store() {
    local before=$1 steps step
    db=$work/$name.db
    config=$work/$name.config
    mkdir -p "$config"
    [ "$before" = "-" ] && return 0
    IFS=';' read -r -a steps <<<"$before"
    for step in "${steps[@]}"; do
        eval "set -- $step"
        capture_pipe color "$cols" "$db" - "$work/before" "$@" || return 1
    done
}

names=()
while IFS=$'\t' read -r name kind cols rows args keys stdin <&3 || [ -n "${name:-}" ]; do
    case "$name" in '' | '#'*) continue ;; esac
    names+=("$name")
    dest=$out/$name.ansi
    db=$demo_db
    config=$demo_config
    case "$kind" in
    *-mut)
        db=$work/$name.db
        copy_store "$db"
        config=$work/$name.config
        cp -R "$demo_config" "$config"
        ;;
    pipe-new)
        if ! new_store "$keys"; then
            echo "docs-capture: a command before row '$name' failed; its output was:" >&2
            cat "$work/before" >&2
            exit 1
        fi
        ;;
    esac
    # The manifest is repository content, read by a repository script, so its
    # argument column is split by the shell that will run it — which is the only
    # way `add "Draft the Q4 roadmap" project:website` reaches the binary as
    # three words with the quotes doing their job. A hand-rolled splitter would
    # be a second, worse quoting dialect to learn.
    eval "set -- $args"
    case "$kind" in
    pipe | pipe-mut | pipe-new)
        if ! capture_pipe color "$cols" "$db" "$stdin" "$dest" "$@"; then
            echo "docs-capture: row '$name' exited nonzero; its output was:" >&2
            cat "$dest" >&2
            exit 1
        fi
        ;;
    pipe-plain | pipe-plain-mut)
        if ! capture_pipe plain "$cols" "$db" "$stdin" "$dest" "$@"; then
            echo "docs-capture: row '$name' exited nonzero; its output was:" >&2
            cat "$dest" >&2
            exit 1
        fi
        ;;
    pipe-isolated)
        if ! capture_pipe_isolated "$cols" "$db" "$stdin" "$dest" "$@"; then
            echo "docs-capture: row '$name' exited nonzero; its output was:" >&2
            cat "$dest" >&2
            exit 1
        fi
        ;;
    tui)
        if [ "$keys" = "-" ]; then
            keys=""
        fi
        # Refused the same way a piped row that exits nonzero is: a screen that
        # did not stay on the screen has no fixture worth writing.
        if ! capture_tui "$name" "$cols" "$rows" "$keys" "$db" "$dest" "$@"; then
            exit 1
        fi
        ;;
    *)
        echo "docs-capture: row '$name' has unknown kind '$kind'" >&2
        exit 2
        ;;
    esac
    scrub "$dest"
    echo "docs-capture: $name" >&2
done 3<"$manifest"

if [ "${#names[@]}" -eq 0 ]; then
    echo "docs-capture: $manifest describes no rows" >&2
    exit 2
fi

# A fixture that quotes this machine cannot be reproduced on another one, so
# the drift job would go red on a runner for a capture that was perfectly
# correct here. `about` was dropped from the manifest for exactly this (it
# prints the store path and the build's commit); this catches the next one.
leaks=$(grep -l -F -e "$root" -e "$HOME" -e "$(native_path "$root")" -e "$(native_path "$HOME")" \
    "$out"/*.ansi 2>/dev/null || true)
if [ -n "$leaks" ]; then
    echo "docs-capture: these fixtures carry a path from this machine, so no" >&2
    echo "other machine can reproduce them. Drop the row or narrow the screen:" >&2
    printf '%s\n' "$leaks" | sed 's/^/  /' >&2
    exit 1
fi

# The same rule, one step subtler: an FTS `rank` was bm25, computed through the
# platform's `log()`, and its last digits differ between macOS and Linux. A
# fixture carrying one is reproducible on the machine that captured it and
# nowhere else — which is how `api-task-brief` was found, by the drift job, on a
# runner. Since D196 `rank` is a fused reciprocal rank, but the words list it
# fuses is still in bm25 order, so two near-equal hits can swap on another
# platform and move it; the rule stands. The SEARCH SCREENS are fine and stay: they print snippets, not the
# number. It is the JSON responses that quote it.
ranked=$(grep -l -F '"rank":' "$out"/*.ansi 2>/dev/null || true)
if [ -n "$ranked" ]; then
    echo "docs-capture: these fixtures quote an FTS bm25 rank, whose last digits" >&2
    echo "are the platform's libm. Drop the row, or capture a screen instead:" >&2
    printf '%s\n' "$ranked" | sed 's/^/  /' >&2
    exit 1
fi

if [ "$check" -eq 0 ]; then
    echo "docs-capture: wrote ${#names[@]} fixtures to $fixtures" >&2
    exit 0
fi

# --check: every captured row against its committed twin, both directions. An
# extra committed file is drift too — it is a screen the manifest stopped
# describing, which `fixtures.rs` would still embed.
differs=()
for name in "${names[@]}"; do
    if [ ! -f "$fixtures/$name.ansi" ]; then
        differs+=("$name (no committed fixture)")
    elif ! cmp -s "$out/$name.ansi" "$fixtures/$name.ansi"; then
        differs+=("$name")
    fi
done
for file in "$fixtures"/*.ansi; do
    [ -e "$file" ] || continue
    base=$(basename "$file" .ansi)
    listed=0
    for name in "${names[@]}"; do
        if [ "$name" = "$base" ]; then
            listed=1
            break
        fi
    done
    if [ "$listed" -eq 0 ]; then
        differs+=("$base (committed, but not in the manifest)")
    fi
done

if [ "${#differs[@]}" -eq 0 ]; then
    echo "docs-capture: ${#names[@]} fixtures match" >&2
    exit 0
fi

echo "docs-capture: the committed screens no longer match the binary:" >&2
printf '  %s\n' "${differs[@]}" >&2
echo >&2
echo "If the change was intended, regenerate them in the same commit:" >&2
echo "  cargo build -p tasqx-cli" >&2
echo "  TASQX_DB=\$PWD/target/scratch.db TASQX=target/debug/tasqx \\" >&2
echo "      scripts/docs-capture.sh --no-daemon" >&2
exit 1
