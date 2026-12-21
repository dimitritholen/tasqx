//! Captured terminal output as HTML: SGR in, the markup of a `<pre>` out.
//!
//! The documentation site shows real screens (`crates/tasqx-cli/docs-fixtures`,
//! captured by `scripts/docs-capture.sh`) as TEXT, not as pictures — DESIGN.md
//! D149(b). A picture of a terminal cannot be searched, selected, copied, read
//! by a screen reader or re-flowed on a phone, it weighs twenty times the
//! bytes, and it needed a second toolchain (`freeze` + headless Chrome) that
//! cost this project two defects before it was retired:
//!
//! * `freeze` ignored SGR 39 ("default foreground"), so a cell that resets to
//!   the terminal's own colour kept whatever colour came before it — the
//!   dashboard's titles rendered in the ramp colour of the figure beside them,
//!   which no real terminal draws.
//! * `freeze` drew SGR 1 at normal weight (its SVG says `font-weight: normal`),
//!   so nothing was bold in its pictures — and bold is the whole emphasis of a
//!   write echo, and the ONLY emphasis left under `NO_COLOR`.
//!
//! Both are cases this renderer has a unit test for, because both are cases the
//! previous path got wrong silently: the screen still looked like a screen. It
//! is also why a screen wanted as a picture is rasterised from THIS renderer:
//! `docs::screen_page` wraps one block in the site's terminal styling and
//! `scripts/snap.sh` photographs the page.
//!
//! What is supported is what tasqx's own screens and a `tmux capture-pane -e`
//! of them emit: reset, bold, dim, italic, underline, reverse and their offs, the 16
//! basic colours in both fg and bg, 256-colour and truecolor in both, and the
//! 39/49 defaults. Everything else a stream can carry — cursor addressing,
//! erase, scroll regions, OSC title sets, DCS — is DROPPED rather than
//! rendered: a captured pane is a picture of a finished screen, and the
//! sequences that moved the cursor to draw it have no meaning in a `<pre>`.
//!
//! The screens are captured in `slate`, and its colours become classes, which
//! the stylesheet gives the values of `slate` or `slate-light`: a screen is
//! light on a light page. Any other colour is inline, `color:#rrggbb`. Text in
//! the default colour carries no colour at all and takes the page's own.

use crate::html::esc;

#[cfg(test)]
mod tests;

/// The 16 basic ANSI colours, in nord — a built-in (`theme::builtin`), the
/// default until D301, so a `30`–`37` cell lands in the same family as the truecolor cells beside
/// it rather than in a browser's idea of "red".
///
/// Indices 0..=7 are the normal set, 8..=15 the bright one. Nord defines only
/// one red, green, yellow, blue and magenta, so those repeat across the two
/// halves; that is the palette, not an oversight.
const PALETTE_16: [&str; 16] = [
    "#3b4252", // black
    "#bf616a", // red
    "#a3be8c", // green
    "#ebcb8b", // yellow
    "#81a1c1", // blue
    "#b48ead", // magenta
    "#88c0d0", // cyan
    "#e5e9f0", // white
    "#4c566a", // bright black
    "#bf616a", // bright red
    "#a3be8c", // bright green
    "#ebcb8b", // bright yellow
    "#81a1c1", // bright blue
    "#b48ead", // bright magenta
    "#8fbcbb", // bright cyan
    "#eceff4", // bright white
];

/// The six levels of the xterm 256-colour cube (indices 16..=231).
const CUBE: [u8; 6] = [0, 95, 135, 175, 215, 255];

/// One run's appearance. `None` for a colour means "the terminal's default",
/// which renders as no declaration at all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Style {
    fg: Option<(u8, u8, u8)>,
    bg: Option<(u8, u8, u8)>,
    bold: bool,
    dim: bool,
    italic: bool,
    underline: bool,
    reverse: bool,
}

impl Style {
    /// The attributes that draw this run. The default theme's colours are
    /// classes, so a screen follows the page's light and dark
    /// ([`super::tokens`]); any other colour is written out, because a picture
    /// of another theme is that theme's in both.
    fn attributes(&self) -> String {
        let (fg, bg) = (class_of(FG_CLASSES, self.fg), class_of(BG_CLASSES, self.bg));
        let mut class: Vec<&str> = Vec::new();
        let mut css = String::new();
        if self.reverse {
            css.push_str(&reversed(self));
        } else {
            match fg {
                Some(name) => class.push(name),
                None => css.extend(self.fg.map(|c| format!("color:{};", hex(c)))),
            }
            match bg {
                Some(name) => class.push(name),
                None => css.extend(self.bg.map(|c| format!("background:{};", hex(c)))),
            }
        }
        for (on, name) in [
            (self.bold, "b"),
            (self.dim, "dim"),
            (self.italic, "i"),
            (self.underline, "u"),
        ] {
            if on {
                class.push(name);
            }
        }
        class.retain(|c| !c.is_empty());
        let mut out = String::new();
        if !class.is_empty() {
            out.push_str(&format!(" class=\"{}\"", class.join(" ")));
        }
        if !css.is_empty() {
            out.push_str(&format!(" style=\"{}\"", css.trim_end_matches(';')));
        }
        out
    }
}

/// The ink colours of `slate`, each with the class that draws the same role in
/// the page's theme. The empty name is the page's own ink.
const FG_CLASSES: &[((u8, u8, u8), &str)] = &[
    ((0xeb, 0xef, 0xf0), ""),
    ((0x80, 0xe3, 0xce), "ta"),
    ((0xa7, 0xba, 0xc5), "tm"),
    ((0xff, 0xb4, 0x9a), "td"),
    ((0xf4, 0xcf, 0x82), "ty"),
    ((0x8c, 0xc8, 0xf0), "tp"),
    ((0xc4, 0xb2, 0xf5), "tg"),
    ((0x5d, 0x73, 0x80), "tf"),
    ((0xd8, 0xe2, 0xe7), "tk"),
    ((0xc1, 0xe8, 0xe3), "tc"),
    ((0x0c, 0x24, 0x24), "tx"),
    ((0x07, 0x76, 0x65), "h1"),
    ((0x2f, 0x99, 0x86), "h2"),
    ((0x5c, 0xbf, 0xab), "h3"),
    ((0x89, 0xec, 0xd6), "h4"),
];

/// The grounds of `slate`. The empty name is the block's own ground.
const BG_CLASSES: &[((u8, u8, u8), &str)] = &[
    ((0x10, 0x1b, 0x22), ""),
    ((0x1d, 0x2c, 0x37), "gk"),
    ((0x1a, 0x35, 0x3d), "gc"),
    ((0x9c, 0xe7, 0xd4), "gx"),
];

type Rgb = (u8, u8, u8);

/// The class of `colour`; the empty name when there is no colour at all.
fn class_of(table: &[(Rgb, &'static str)], colour: Option<Rgb>) -> Option<&'static str> {
    let Some(colour) = colour else {
        return Some("");
    };
    table.iter().find(|(c, _)| *c == colour).map(|(_, n)| *n)
}

fn hex((r, g, b): Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// A run with ink and ground swapped. A default is not "no declaration" here:
/// the block's ground becomes the ink, and its ink the ground.
fn reversed(style: &Style) -> String {
    let draw = |table, colour: Option<Rgb>, default: &str| match (class_of(table, colour), colour) {
        (Some(""), _) => format!("var(--{default})"),
        (Some(name), _) => format!("var(--{name})"),
        (None, Some(c)) => hex(c),
        (None, None) => String::new(),
    };
    format!(
        "color:{};background:{};",
        draw(BG_CLASSES, style.bg, "term"),
        draw(FG_CLASSES, style.fg, "tfg")
    )
}

/// An xterm 256-colour index as RGB: the 16 basic colours, the 6×6×6 cube,
/// then the 24-step grey ramp.
fn xterm256(n: u8) -> (u8, u8, u8) {
    match n {
        0..=15 => {
            let hex = PALETTE_16[n as usize].as_bytes();
            let byte = |i: usize| {
                let hi = (hex[i] as char).to_digit(16).unwrap_or(0) as u8;
                let lo = (hex[i + 1] as char).to_digit(16).unwrap_or(0) as u8;
                hi * 16 + lo
            };
            (byte(1), byte(3), byte(5))
        }
        16..=231 => {
            let i = n - 16;
            (
                CUBE[(i / 36) as usize],
                CUBE[(i / 6 % 6) as usize],
                CUBE[(i % 6) as usize],
            )
        }
        232..=255 => {
            let v = 8 + (n - 232) * 10;
            (v, v, v)
        }
    }
}

/// Apply one SGR sequence's parameters to `style`.
///
/// Unknown parameters are skipped rather than aborting the sequence: a stream
/// carrying `4:3` (curly underline) or `53` (overline) should still get its
/// colours, and an attribute this does not model is better absent than
/// mistaken for a colour index.
fn apply_sgr(params: &[u32], style: &mut Style) {
    let mut i = 0;
    while i < params.len() {
        match params[i] {
            0 => *style = Style::default(),
            1 => style.bold = true,
            2 => style.dim = true,
            3 => style.italic = true,
            4 => style.underline = true,
            7 => style.reverse = true,
            // 22 is "normal intensity", which turns off BOTH bold and dim —
            // there is no separate off-code for either, and a renderer that
            // cleared only bold left every `\x1b[2m…\x1b[22m` run faint to the
            // end of the screen.
            22 => {
                style.bold = false;
                style.dim = false;
            }
            23 => style.italic = false,
            24 => style.underline = false,
            27 => style.reverse = false,
            30..=37 => style.fg = Some(xterm256((params[i] - 30) as u8)),
            38 => {
                i += take_color(&params[i + 1..], &mut style.fg);
            }
            39 => style.fg = None,
            40..=47 => style.bg = Some(xterm256((params[i] - 40) as u8)),
            48 => {
                i += take_color(&params[i + 1..], &mut style.bg);
            }
            49 => style.bg = None,
            90..=97 => style.fg = Some(xterm256((params[i] - 90 + 8) as u8)),
            100..=107 => style.bg = Some(xterm256((params[i] - 100 + 8) as u8)),
            _ => {}
        }
        i += 1;
    }
}

/// Read the argument of a `38`/`48`: `5;n` (256) or `2;r;g;b` (truecolor).
/// Returns how many parameters were consumed, so a truncated sequence
/// (`\x1b[38;2;1m`) consumes what is there and cannot loop or panic.
fn take_color(rest: &[u32], slot: &mut Option<(u8, u8, u8)>) -> usize {
    match rest.first() {
        Some(5) => {
            if let Some(&n) = rest.get(1) {
                *slot = Some(xterm256(n.min(255) as u8));
                return 2;
            }
            1
        }
        Some(2) => {
            if let (Some(&r), Some(&g), Some(&b)) = (rest.get(1), rest.get(2), rest.get(3)) {
                *slot = Some((r.min(255) as u8, g.min(255) as u8, b.min(255) as u8));
                return 4;
            }
            rest.len()
        }
        _ => 0,
    }
}

/// Render a captured terminal stream as the markup inside a `<pre>`.
///
/// The text is escaped with `crate::html::esc` — the same escaper the HTML
/// report uses, one notion of "safe" for both surfaces — which also drops any
/// control byte this parser passed through, so nothing a fixture carries can
/// reach a reader's terminal when the page is `curl`ed.
pub fn render(ansi: &str) -> String {
    let mut out = String::with_capacity(ansi.len() * 2);

    let mut style = Style::default();
    // The run being accumulated, and the style it was opened with. Adjacent
    // runs that resolve to the same declarations merge into one span: tasqx's
    // renderer re-states a colour per cell in places, and a span per cell
    // quadrupled the page for no visible difference.
    let mut run = String::new();
    let mut run_style = Style::default();

    let mut chars = ansi.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            run.push(c);
            continue;
        }
        match chars.next() {
            // CSI: parameters, then a final byte in 0x40..=0x7e. Only `m` says
            // anything a `<pre>` can show; the rest moved a cursor that is not
            // there any more.
            Some('[') => {
                let mut params = String::new();
                let mut final_byte = None;
                for c in chars.by_ref() {
                    if ('\x40'..='\x7e').contains(&c) {
                        final_byte = Some(c);
                        break;
                    }
                    params.push(c);
                }
                if final_byte == Some('m') {
                    // An EMPTY field is zero: ECMA-48 gives an omitted
                    // parameter its default, and SGR's default is 0, so
                    // `\x1b[m` and `\x1b[;m` are resets.
                    //
                    // A field that is present and unreadable is SKIPPED, and
                    // the difference is the whole point. Reading it as a zero
                    // too meant the colon sub-parameter form — `4:3` (curly
                    // underline), `58:2:…` (underline colour), which a terminal
                    // that does not implement it simply ignores — RESET every
                    // attribute instead, so one unsupported underline style
                    // stripped the colour and the weight off the rest of the
                    // line. An attribute this renderer cannot model is absent
                    // from the run; it is never a reset of it.
                    let nums: Vec<u32> = if params.is_empty() {
                        vec![0]
                    } else {
                        params
                            .split(';')
                            .filter_map(|p| {
                                if p.is_empty() {
                                    Some(0)
                                } else {
                                    p.parse::<u32>().ok()
                                }
                            })
                            .collect()
                    };
                    let mut next = style;
                    apply_sgr(&nums, &mut next);
                    if next != style {
                        flush(&mut out, &mut run, run_style);
                        run_style = next;
                        style = next;
                    }
                }
            }
            // OSC and the other string sequences: everything up to BEL or ST.
            // A window title (`\x1b]0;…\x07`) is the one tmux and the TUI both
            // emit, and its payload is text that would otherwise print.
            Some(']') | Some('P') | Some('_') | Some('^') | Some('X') => {
                while let Some(c) = chars.next() {
                    if c == '\x07' {
                        break;
                    }
                    if c == '\x1b' && chars.peek() == Some(&'\\') {
                        chars.next();
                        break;
                    }
                }
            }
            // Two-byte escapes (`\x1b(B`, `\x1b)0`, `\x1b#8`) take one more
            // byte; every other one is complete already. Dropping one byte too
            // few would print a charset selector as text.
            Some('(') | Some(')') | Some('*') | Some('+') | Some('#') => {
                chars.next();
            }
            // A lone ESC at the end of the stream, or a single-byte escape.
            _ => {}
        }
    }
    flush(&mut out, &mut run, run_style);
    out
}

/// Close the accumulated run: escape it, wrap it in a span when the style says
/// anything, and empty the buffer. An empty run emits nothing, so a stream
/// that re-states its colour between two characters does not grow the page.
fn flush(out: &mut String, run: &mut String, style: Style) {
    if run.is_empty() {
        return;
    }
    let text = esc(run);
    run.clear();
    if text.is_empty() {
        return;
    }
    match style.attributes() {
        none if none.is_empty() => out.push_str(&text),
        attributes => out.push_str(&format!("<span{attributes}>{text}</span>")),
    }
}
