//! Who may open the alt screen.

use super::*;
use crate::tui::tests::caps;

/// The refusal that stops `tasqx config edit` writing `\x1b[?1049h` into a
/// pipe or a redirect. A TUI that starts anyway produces a file full of
/// escape codes and a command that appears to hang, which is the single most
/// common way an interactive subcommand breaks a script.
#[test]
fn a_plain_capability_level_refuses_the_alt_screen() {
    let real = |c: &Caps| is_interactive_with(c, true, true);
    assert!(
        !real(&Caps::PLAIN),
        "piped/dumb must never open the alt screen"
    );
    let truecolor = caps(ColorDepth::Truecolor, true);
    let ansi16 = caps(ColorDepth::Ansi16, true);
    // NO_COLOR is still a terminal: emphasis-only, but interactive.
    let nocolor = caps(ColorDepth::None, true);
    assert!(real(&truecolor));
    assert!(real(&ansi16));
    assert!(real(&nocolor));
}

/// Interactivity is a question about the STREAMS, and asking `Caps` instead
/// was a real bug, not a theoretical one: `CLICOLOR_FORCE=1 tasqx config
/// edit | cat` HUNG FOREVER and had to be killed. `Caps::detect` reports a
/// TTY when colour is forced — that flag exists to say "colour even when
/// piped", which is the opposite of "a human is at the keyboard" — so the
/// event loop started against a stdin that never delivered a key.
///
/// Both streams matter: stdout carries the alternate screen, stdin feeds the
/// loop. Either one redirected means nobody is driving this.
#[test]
fn a_redirected_stream_refuses_even_when_colour_is_forced() {
    let forced = caps(ColorDepth::Truecolor, true);
    assert!(
        !is_interactive_with(&forced, false, true),
        "piped stdout must refuse"
    );
    assert!(
        !is_interactive_with(&forced, true, false),
        "redirected stdin must refuse"
    );
    assert!(!is_interactive_with(&forced, false, false));
    assert!(
        is_interactive_with(&forced, true, true),
        "a real terminal still works"
    );
}
