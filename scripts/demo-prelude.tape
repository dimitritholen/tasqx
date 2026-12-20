# The hidden start of every feature-row GIF tape (deps, memory, brief,
# outcomes; the agent-session tapes use scripts/hero-stage.sh instead):
# `Source scripts/demo-prelude.tape` after the tape's Set lines, then any setup
# of its own, then `clear` and Show.
#
# It records only the invented demo store: it rebuilds target/demo/tasks.db
# under the same pinned clock as scripts/docs-capture.sh, points every variable
# tasqx reads at it, and wraps `tasqx` so each call passes --no-daemon — a
# reachable daemon would answer from the real store instead. `set +H` keeps
# bash from reading `!H` as history expansion; the terminal is left hidden.
#
# `ready` is set only when the store rebuilt. A tape ends its hidden setup with
# `... && [ "$ready" ] && clear`, so a failed step leaves its error on screen
# for the recording to show instead of being wiped by the clear.
#
# Every tape that sources this needs vhs 0.11.0 with ttyd and ffmpeg, Python 3
# for scripts/demo-store.py, and a `tasqx` on PATH built from this tree
# (`cargo install --path crates/tasqx-cli --force`). vhs 0.12.0 prints
# "Creating docs/img/<name>.gif...", exits 0 and writes nothing
# (charmbracelet/vhs#787); take 0.11.0 from its GitHub release until that ships.

Hide
Type "export TASQX_DB=$PWD/target/demo/tasks.db TASQX_CONFIG_DIR=$PWD/target/demo/config TASQX_NOW=2026-09-16T09:00:00Z TZ=UTC COLORTERM=truecolor"
Enter
Type "unset NO_COLOR CLICOLOR CLICOLOR_FORCE TASQX_THEME TASQX_SOCK TASQX_DASHBOARD"
Enter
Type "ready=; python3 scripts/demo-store.py >/dev/null && ready=1"
Enter
Type `tasqx() { command tasqx --no-daemon "$@"; }`
Enter
Type "set +H; PS1='$ '"
Enter
