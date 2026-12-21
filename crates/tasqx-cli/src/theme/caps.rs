//! What the stream can draw: colour depth, escapes, Unicode and braille.

use std::io::IsTerminal;

use crate::theme::console::{
    console_draws_rgb, enable_vt, vt_for, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorDepth {
    Truecolor,
    Ansi256,
    Ansi16,
    None,
}

/// The resolved terminal capability that the render pipeline adapts to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caps {
    /// Depth of *color* the terminal accepts.
    pub depth: ColorDepth,
    /// May we emit any ANSI/SGR escape at all (bold/underline included)?
    /// False when piped or on a dumb terminal — output is then byte-plain.
    pub ansi: bool,
    /// May we use Unicode box-drawing / block glyphs? Falls to ASCII otherwise.
    pub unicode: bool,
}

impl Caps {
    /// Fully plain: no ANSI, ASCII only. The script-safe / piped baseline.
    pub const PLAIN: Caps = Caps {
        depth: ColorDepth::None,
        ansi: false,
        unicode: false,
    };

    /// Detect from the live process environment, enabling Windows VT if needed.
    pub fn detect() -> Caps {
        Caps::detect_for(std::io::stdout().is_terminal(), STD_OUTPUT_HANDLE)
    }

    /// [`Caps::detect`] for stderr, where a note goes whatever stdout is
    /// (`tasqx export > slice.json`), by the same rules (D126).
    pub fn detect_stderr() -> Caps {
        Caps::detect_for(std::io::stderr().is_terminal(), STD_ERROR_HANDLE)
    }

    /// `handle` names the same stream `stream_is_terminal` describes. Windows
    /// enables VT per HANDLE, so a probe of stdout says nothing about stderr,
    /// and `tasqx export > slice.json` — D126's own example, a redirected
    /// stdout beside a console stderr — is exactly where the two disagree.
    fn detect_for(stream_is_terminal: bool, handle: u32) -> Caps {
        let mut env = EnvCaps::from_env();
        (env.windows_console, env.wt_session) = console_hints(
            stream_is_terminal,
            std::env::var_os("WT_SESSION").is_some_and(|v| !v.is_empty()),
            console_draws_rgb(),
        );
        let is_tty = stream_is_terminal || env.force;
        detect_from(
            &env,
            is_tty,
            vt_for(stream_is_terminal, || enable_vt(handle)),
        )
    }
}

/// Whether the terminal can be expected to have braille glyphs (D318). No
/// terminal answers that question, so two that are known not to are named:
/// the Linux console, whose font holds 512 glyphs, and a Windows console
/// window that is not Windows Terminal or another terminal that says who it
/// is, because Consolas has none and the window draws a box in their place.
pub fn draws_braille() -> bool {
    let set = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty());
    braille_for(
        &std::env::var("TERM").unwrap_or_default(),
        cfg!(windows),
        set("WT_SESSION") || set("TERM_PROGRAM"),
    )
}

/// [`draws_braille`] over explicit facts.
fn braille_for(term: &str, windows: bool, named: bool) -> bool {
    match term {
        "linux" => false,
        "" => !windows || named,
        _ => true,
    }
}

/// `(windows_console, wt_session)` for [`EnvCaps`]: what the stream is,
/// beyond what `TERM` and `COLORTERM` say (task #153). Both speak only for a
/// stream that is a terminal, so a pipe, forced or not, keeps the profile
/// those two variables give it and a capture is the same bytes in any
/// terminal it was taken in. `wt_session` is whether `WT_SESSION` is set,
/// `rgb_console` is [`console_draws_rgb`].
fn console_hints(stream_is_terminal: bool, wt_session: bool, rgb_console: bool) -> (bool, bool) {
    (
        stream_is_terminal && rgb_console,
        stream_is_terminal && wt_session,
    )
}

/// Whether this Windows version's console draws 24-bit colour: since Windows
/// 10 1703. The two versions before it (1511 and 1607, and Server 2016) take
/// VT but round every RGB to their 16 colours, without the contrast tasqx's
/// own 16-colour profile keeps.
pub(super) fn build_draws_rgb(major: u32, build: u32) -> bool {
    (major, build) >= (10, 15063)
}

/// The environment inputs that drive detection — split out so the decision is a
/// pure function we can unit-test at every capability level.
#[derive(Clone, Debug, Default)]
pub struct EnvCaps {
    pub no_color: bool,
    pub term: String,
    pub colorterm: String,
    /// `TASQX_FORCE_COLOR`, or a `CLICOLOR_FORCE` other than `0`: treat the
    /// stream as a terminal even when it is a pipe.
    pub force: bool,
    /// The stream is a Windows console. Its VT engine (conhost since
    /// Windows 10 1703, and Windows Terminal) draws 24-bit colour, and
    /// PowerShell, `cmd.exe` and the Anaconda prompt set no `TERM` or
    /// `COLORTERM` to say so (task #153).
    pub windows_console: bool,
    /// `WT_SESSION` is set and the stream is a terminal: Windows Terminal,
    /// which draws 24-bit colour behind a shell that sets `TERM` too (Git
    /// Bash, WSL).
    pub wt_session: bool,
}

impl EnvCaps {
    fn from_env() -> Self {
        EnvCaps {
            // Honor the de-facto CLICOLOR_FORCE (and a tasqx-specific alias) so color
            // can be forced through a pipe — standard for tools that feed `less -R`
            // or CI logs. NO_COLOR still wins (checked in `detect_from`).
            force: std::env::var_os("TASQX_FORCE_COLOR").is_some()
                || std::env::var("CLICOLOR_FORCE")
                    .map(|v| v != "0")
                    .unwrap_or(false),
            // Set by `Caps::detect_for`, which knows the stream.
            windows_console: false,
            wt_session: false,
            no_color: std::env::var_os("NO_COLOR").is_some(),
            term: std::env::var("TERM").unwrap_or_default(),
            colorterm: std::env::var("COLORTERM").unwrap_or_default(),
        }
    }
}

/// Pure capability decision (DESIGN.md §8 degradation table).
///
/// Precedence: dumb → plain; not-a-TTY → plain; NO_COLOR → emphasis only;
/// else pick the richest color depth the terminal advertises.
pub fn detect_from(env: &EnvCaps, is_tty: bool, vt_ok: bool) -> Caps {
    // TERM=dumb: pure ASCII, no cursor control, no escapes.
    if env.term == "dumb" {
        return Caps::PLAIN;
    }
    // Piped / redirected: plain columns, no ANSI — script-safe by default.
    if !is_tty {
        return Caps::PLAIN;
    }
    // NO_COLOR: zero SGR color; bold/underline + layout carry meaning. But on a
    // legacy Windows console with no VT support, SGR/Unicode can't render at all,
    // so degrade to fully plain (ASCII, no escapes) rather than emitting `←[1m`
    // and mojibake. NO_COLOR must never *add* color, so we can't fall through to
    // the 16-color legacy branch below — we drop to plain here instead.
    if env.no_color {
        return if vt_ok {
            Caps {
                depth: ColorDepth::None,
                ansi: true,
                unicode: true,
            }
        } else {
            Caps::PLAIN
        };
    }

    // Windows legacy console with no VT support: fall back to 16-color + ASCII.
    if !vt_ok {
        return Caps {
            depth: ColorDepth::Ansi16,
            ansi: true,
            unicode: false,
        };
    }

    let ct = env.colorterm.to_ascii_lowercase();
    // A Windows console with VT on and nothing said about it draws 24-bit
    // colour, and so does Windows Terminal behind a shell that names an
    // xterm (task #153). A `TERM` or `COLORTERM` that says anything else is
    // the terminal, or the reader, speaking, and wins.
    let windows_truecolor = ct.is_empty()
        && ((env.windows_console && env.term.is_empty())
            || (env.wt_session && (env.term.is_empty() || env.term == "xterm-256color")));
    let depth = if ct.contains("truecolor") || ct.contains("24bit") || windows_truecolor {
        ColorDepth::Truecolor
    } else if env.term.contains("256color") {
        ColorDepth::Ansi256
    } else {
        ColorDepth::Ansi16
    };
    Caps {
        depth,
        ansi: true,
        unicode: true,
    }
}

#[cfg(test)]
mod tests;
