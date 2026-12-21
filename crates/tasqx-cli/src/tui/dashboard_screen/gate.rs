//! Whether a bare `tasqx` opens the dashboard, and what a refusal says.

use crate::theme::Caps;
use crate::{config, tui};

pub(crate) const DASHBOARD_NEEDS_A_TERMINAL: &str =
    "`tasqx dashboard` needs an interactive terminal on stdin and stdout \
     (one of them is piped, redirected, or TERM=dumb). `tasqx --json dashboard` \
     gives the same panels as data, and `tasqx list` prints the working set.";

/// Why this terminal cannot show the dashboard, or `None` when it can.
///
/// The policy, with the two facts it depends on injected — the split
/// `is_interactive_with` exists for, and for the same reason: under cargo the
/// process has a piped stdout, so a predicate that asked the process directly
/// would be untestable at exactly the point it can go wrong.
///
/// `size` is `None` when it could not be measured, which is a refusal rather
/// than a default: entering the alternate screen on a guess is how you paint a
/// half-drawn frame onto a window nobody can read.
pub(crate) fn dashboard_refusal(
    caps: &Caps,
    stdout_tty: bool,
    stdin_tty: bool,
    size: Option<(u16, u16)>,
) -> Option<String> {
    use tui::dashboard::model::{MIN_HEIGHT, MIN_WIDTH};
    if !tui::is_interactive_with(caps, stdout_tty, stdin_tty) {
        return Some(DASHBOARD_NEEDS_A_TERMINAL.to_string());
    }
    match size {
        Some((w, h)) if w >= MIN_WIDTH && h >= MIN_HEIGHT => None,
        Some((w, h)) => Some(format!(
            "this terminal is {w}x{h}; `tasqx dashboard` needs at least \
             {MIN_WIDTH}x{MIN_HEIGHT}. Resize the window, or run `tasqx list`."
        )),
        None => Some(
            "`tasqx dashboard` could not measure this terminal, so it will not enter \
             the alternate screen. Run `tasqx list` instead."
                .to_string(),
        ),
    }
}

/// The terminal's size, asked only once there is a terminal to ask about.
///
/// `crossterm::terminal::size()` consults `/dev/tty` and can fall back to
/// spawning `tput`, so in a pipe it answers about a window the bytes are not
/// going to. Asking it there would be worse than not asking.
pub(crate) fn terminal_size(caps: &Caps, stdout_tty: bool, stdin_tty: bool) -> Option<(u16, u16)> {
    if tui::is_interactive_with(caps, stdout_tty, stdin_tty) {
        ratatui::crossterm::terminal::size().ok()
    } else {
        None
    }
}

/// Whether a bare `tasqx` opens the dashboard rather than printing the table.
///
/// Four signals: a human is at the keyboard, no machine is reading the output,
/// the user has not switched it off, and the window is big enough to draw on.
/// Pure, and separate from everything that touches a terminal or a store, so
/// the condition is testable without either.
///
/// `fits` is the one that was missing when the screen first shipped, and its
/// absence was a real bug rather than a rough edge: bare `tasqx` in a 40x10
/// window entered the alternate screen, painted NOTHING — `layout` returns
/// `None` below 56x14 and `render` returns early — blocked until `q`, and
/// created a 208 KB store on the way in. That is D55's refused-screen-leaves-a-
/// store failure, rebuilt one screen over. Below the minimum a bare invocation
/// falls through to `run_list`: whoever typed nothing did not ask for a
/// dashboard, so silence is the right answer and the table is still useful.
///
/// `is_interactive` and nothing else answers the first: it asks about **stdout
/// and stdin both**, because the alternate screen is written to one and the key
/// loop blocks on the other. `Caps::detect() != PLAIN` is NOT the same question
/// — `CLICOLOR_FORCE=1` says "colour even when piped", and conflating the two is
/// what made `config edit | cat` hang forever (D26).
pub(crate) fn dashboard_active(
    caps: &Caps,
    json: bool,
    enabled: bool,
    fits: bool,
    stdout_tty: bool,
    stdin_tty: bool,
) -> bool {
    enabled && !json && fits && tui::is_interactive_with(caps, stdout_tty, stdin_tty)
}

/// Read `dashboard.enabled` — the escape hatch a breaking change owes its users.
///
/// Env before file so a CI image can switch it off in one line, and the default
/// is on. A malformed value reads as "on" for the same reason D57's hint does:
/// the failure of a setting that governs one screen must be the screen, not
/// silence.
///
/// The doc above said "env before file" while the code read the environment and
/// stopped. `dashboard.enabled` is a registered `Home::Toml` setting: `config
/// edit` draws it, `config list` prints it, `config set` writes it to
/// `config.toml` and reports success — and none of that did anything. A setting
/// that acknowledges a write and then ignores it is worse than one that does not
/// exist. It now goes through `config::resolve` like its three siblings, which
/// is where the precedence lives.
pub(crate) fn dashboard_enabled() -> bool {
    let s = config::find("dashboard.enabled").expect("dashboard.enabled is registered");
    dashboard_enabled_with(config::toml_value(None, s).as_deref())
}

/// [`dashboard_enabled`] over an explicit file value.
///
/// Split for the reason `config::toml_value` takes a directory: the file half must be
/// testable without mutating process-global env, which cargo's parallel test
/// threads make racy.
pub(crate) fn dashboard_enabled_with(file: Option<&str>) -> bool {
    dashboard_enabled_in(file, |name| std::env::var(name).ok())
}

/// [`dashboard_enabled_with`] over an explicit environment lookup.
pub(crate) fn dashboard_enabled_in(
    file: Option<&str>,
    env: impl Fn(&str) -> Option<String>,
) -> bool {
    let s = config::find("dashboard.enabled").expect("dashboard.enabled is registered");
    let (v, _) = config::resolve_with(s, None, file, env);
    // The env layer arrives verbatim — `resolve` does not coerce it — so the
    // three spellings a shell user reaches for are matched here rather than
    // leaving `TASQX_DASHBOARD=0` reading as "on". The file layer is already
    // normalised to `true`/`false` by `coerce`.
    !matches!(v.trim().to_ascii_lowercase().as_str(), "false" | "0" | "no")
}
