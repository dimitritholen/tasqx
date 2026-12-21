//! Capability degradation.

use super::*;

use crate::theme::console::vt_for;

fn env(no_color: bool, term: &str, colorterm: &str) -> EnvCaps {
    EnvCaps {
        no_color,
        term: term.into(),
        colorterm: colorterm.into(),
        force: false,
        windows_console: false,
        wt_session: false,
    }
}

/// A Windows console as PowerShell, `cmd.exe` and the Anaconda prompt
/// leave it inside Windows Terminal: no `TERM`, no `COLORTERM`, only
/// `WT_SESSION` (task #153).
fn windows_terminal(no_color: bool, term: &str, colorterm: &str) -> EnvCaps {
    EnvCaps {
        windows_console: true,
        wt_session: true,
        ..env(no_color, term, colorterm)
    }
}

/// Task #153: Windows Terminal sets neither `TERM` nor `COLORTERM` for
/// PowerShell, `cmd.exe` or the Anaconda prompt, so the dashboard was
/// drawn in 16 colours: slate's canvas went black, and its mint, coral and
/// amber all became one white or grey. A Windows console that takes VT
/// draws 24-bit colour, in Windows Terminal and in conhost alike.
#[test]
fn a_windows_console_without_term_or_colorterm_is_truecolor() {
    let c = detect_from(&windows_terminal(false, "", ""), true, true);
    assert_eq!(c.depth, ColorDepth::Truecolor);
    assert!(c.ansi && c.unicode);
    // conhost, outside Windows Terminal: the same console engine.
    let conhost = EnvCaps {
        wt_session: false,
        ..windows_terminal(false, "", "")
    };
    assert_eq!(
        detect_from(&conhost, true, true).depth,
        ColorDepth::Truecolor
    );
    // Not a console that draws RGB (a pipe, forced or not, or a console
    // older than Windows 10 1703): nothing to infer from.
    assert_eq!(
        detect_from(&env(false, "", ""), true, true).depth,
        ColorDepth::Ansi16
    );
}

/// Windows Terminal behind a shell that sets `TERM=xterm-256color` (Git
/// Bash, WSL) draws 24-bit colour too. A multiplexer's `TERM` is not
/// Windows Terminal speaking, so it keeps what it says.
#[test]
fn windows_terminal_under_an_xterm_256color_term_is_truecolor() {
    let wsl = EnvCaps {
        windows_console: false,
        ..windows_terminal(false, "xterm-256color", "")
    };
    assert_eq!(detect_from(&wsl, true, true).depth, ColorDepth::Truecolor);
    let tmux = EnvCaps {
        windows_console: false,
        ..windows_terminal(false, "tmux-256color", "")
    };
    assert_eq!(detect_from(&tmux, true, true).depth, ColorDepth::Ansi256);
}

/// What the reader or the terminal says still wins over the inference:
/// `NO_COLOR`, `TERM=dumb`, a `TERM` or `COLORTERM` naming less, a pipe,
/// and a console that refuses VT.
#[test]
fn a_stated_capability_beats_the_windows_console_inference() {
    let at = |e: EnvCaps| detect_from(&e, true, true);
    assert_eq!(at(windows_terminal(true, "", "")).depth, ColorDepth::None);
    assert_eq!(at(windows_terminal(false, "dumb", "")), Caps::PLAIN);
    assert_eq!(
        at(windows_terminal(false, "xterm", "")).depth,
        ColorDepth::Ansi16
    );
    assert_eq!(
        at(windows_terminal(false, "", "256color")).depth,
        ColorDepth::Ansi16
    );
    assert_eq!(
        detect_from(&windows_terminal(false, "", ""), false, true),
        Caps::PLAIN
    );
    let legacy = detect_from(&windows_terminal(false, "", ""), true, false);
    assert_eq!(legacy.depth, ColorDepth::Ansi16);
    assert!(!legacy.unicode);
}

/// The console and Windows Terminal hints speak only for a stream that
/// is a terminal on Windows: a forced pipe keeps the profile `TERM` and
/// `COLORTERM` give it, so a capture is the same bytes in any terminal.
#[test]
fn the_windows_hints_speak_only_for_a_terminal_stream() {
    assert_eq!(console_hints(false, true, true), (false, false));
    assert_eq!(console_hints(true, false, true), (true, false));
    assert_eq!(console_hints(true, true, true), (true, true));
    // No console that draws RGB: another platform, or an old Windows.
    assert_eq!(console_hints(true, false, false), (false, false));
}

/// The console draws 24-bit colour since Windows 10 1703 (build 15063).
/// Windows 10 1607 and Server 2016 (14393) take VT but round RGB to their
/// 16 colours themselves, so they keep the 16-colour profile, whose
/// contrast tasqx picks.
#[test]
fn a_console_older_than_1703_is_not_taken_for_an_rgb_one() {
    assert!(!build_draws_rgb(6, 9600));
    assert!(!build_draws_rgb(10, 14393));
    assert!(build_draws_rgb(10, 15063));
    assert!(build_draws_rgb(10, 26300));
}

#[test]
fn truecolor_detected() {
    let c = detect_from(&env(false, "xterm-256color", "truecolor"), true, true);
    assert_eq!(c.depth, ColorDepth::Truecolor);
    assert!(c.ansi && c.unicode);
}

#[test]
fn ansi256_detected() {
    let c = detect_from(&env(false, "xterm-256color", ""), true, true);
    assert_eq!(c.depth, ColorDepth::Ansi256);
}

#[test]
fn basic16_detected() {
    let c = detect_from(&env(false, "xterm", ""), true, true);
    assert_eq!(c.depth, ColorDepth::Ansi16);
}

#[test]
fn no_color_is_emphasis_only() {
    let c = detect_from(&env(true, "xterm-256color", "truecolor"), true, true);
    assert_eq!(c.depth, ColorDepth::None);
    assert!(c.ansi, "NO_COLOR keeps bold/underline");
}

#[test]
fn no_color_on_legacy_no_vt_is_plain() {
    // NO_COLOR on a pre-VT Windows console must not emit SGR/Unicode it can't
    // render — it degrades to fully plain rather than color or `←[1m` litter.
    let c = detect_from(&env(true, "", ""), true, false);
    assert_eq!(c, Caps::PLAIN);
    assert!(!c.ansi && !c.unicode);
}

#[test]
fn piped_is_plain() {
    let c = detect_from(&env(false, "xterm-256color", "truecolor"), false, true);
    assert_eq!(c, Caps::PLAIN);
    assert!(!c.ansi && !c.unicode);
}

#[test]
fn dumb_is_plain() {
    let c = detect_from(&env(false, "dumb", ""), true, true);
    assert_eq!(c, Caps::PLAIN);
}

#[test]
fn windows_legacy_no_vt_is_ansi16_ascii() {
    let c = detect_from(&env(false, "", ""), true, false);
    assert_eq!(c.depth, ColorDepth::Ansi16);
    assert!(c.ansi);
    assert!(!c.unicode, "legacy console => ASCII box chars");
}

/// The composed condition the Windows job actually ran. Under `NO_COLOR` it
/// resolved to `Caps::PLAIN`, so the write echoes lost the rail, the bold
/// and the fit D126 gives them and were laid out for a pipe; with colour it
/// resolved to 16-colour ASCII, so `theme show` drew `###` where it
/// promises `█`.
///
/// **What this does NOT pin, inherited:** it hands `detect_from` a literal
/// `is_tty = true` rather than driving `detect_for`'s own
/// `stream_is_terminal || force`, so the step that turns a forced pipe INTO
/// `is_tty` is guarded by nothing here. That step is untouched by the fix
/// this test belongs to. It stays untested because `detect_for` reads the
/// live environment, which cargo's parallel threads share — the reason
/// every test in this module drives the pure decision instead.
#[test]
fn a_forced_pipe_keeps_the_profile_it_forced() {
    let forced_pipe = vt_for(false, || false);
    let c = detect_from(&env(true, "xterm-256color", ""), true, forced_pipe);
    assert_ne!(c, Caps::PLAIN, "forcing through a pipe means forcing");
    assert!(c.ansi && c.unicode, "NO_COLOR keeps bold and the glyphs");
    let c = detect_from(
        &env(false, "xterm-256color", "truecolor"),
        true,
        forced_pipe,
    );
    assert_eq!(c.depth, ColorDepth::Truecolor);
    assert!(c.unicode, "a forced pipe draws █, not ###");
}

#[test]
fn braille_is_drawn_everywhere_but_where_it_is_known_to_be_missing() {
    assert!(!braille_for("linux", false, false), "the Linux console");
    assert!(!braille_for("", true, false), "a bare Windows console");
    assert!(braille_for("", true, true), "Windows Terminal");
    assert!(braille_for("xterm-256color", true, false));
    assert!(braille_for("xterm-256color", false, false));
}
