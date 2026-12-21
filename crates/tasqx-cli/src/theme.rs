//! Semantic, role-based theming + graceful terminal degradation (DESIGN.md §8).
//!
//! Styles attach to *roles* (`header`, `project`, `overdue`, `urgency.ramp`…),
//! never to per-command literal colors. Seven themes ship compiled into the
//! binary ([`BUILTINS`]: `slate`, the default, and `slate-light` paint their
//! own ground; `nord`, `gruvbox`, `dracula`, `solarized` and `mono` draw on the
//! terminal's); a user file `~/.config/tasqx/themes/NAME.toml` may `extends` a
//! built-in and partially override it. Every colour a screen draws is a role
//! here: the `surface.*` roles ([`SURFACE_ROLES`]) carry the backgrounds.
//!
//! The *same* render pipeline adapts to the terminal's capability: truecolor →
//! 24-bit, 256-color → nearest xterm-256, basic → ANSI 16, `NO_COLOR` → emphasis
//! only (no color), piped/dumb → zero ANSI (script-safe). Unicode box-drawing
//! degrades to ASCII on the same signal.

use std::collections::BTreeMap;
use std::io::IsTerminal;

use tasqx_core::markdown::TimeFormat;

// ============================================================================
// Color primitives
// ============================================================================

/// A 24-bit color anchor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Rgb { r, g, b }
    }

    /// Parse `#rrggbb` (leading `#` optional). Returns None on anything else.
    pub fn parse_hex(s: &str) -> Option<Rgb> {
        let h = s.trim().trim_start_matches('#');
        // Guard the byte-index slicing below against multibyte input: a 6-*byte*
        // non-ASCII value (e.g. "1€45") would otherwise pass the length check and
        // panic on a UTF-8 char boundary. Untrusted theme files reach here.
        if h.len() != 6 || !h.is_ascii() {
            return None;
        }
        let r = u8::from_str_radix(&h[0..2], 16).ok()?;
        let g = u8::from_str_radix(&h[2..4], 16).ok()?;
        let b = u8::from_str_radix(&h[4..6], 16).ok()?;
        Some(Rgb { r, g, b })
    }

    /// `#rrggbb` — used for the HTML palette so terminal and web match.
    pub fn hex(&self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    /// SGR foreground parameter for a given depth (`None` when depth carries no
    /// color). Quantizes truecolor down to the terminal's real palette.
    fn sgr_fg(&self, depth: ColorDepth) -> Option<String> {
        match depth {
            ColorDepth::Truecolor => Some(format!("38;2;{};{};{}", self.r, self.g, self.b)),
            ColorDepth::Ansi256 => Some(format!("38;5;{}", self.to_xterm256())),
            ColorDepth::Ansi16 => Some(self.to_ansi16_fg()),
            ColorDepth::None => None,
        }
    }

    /// SGR background parameter for a given depth: [`Rgb::sgr_fg`]'s
    /// quantisation with the background codes.
    fn sgr_bg(&self, depth: ColorDepth) -> Option<String> {
        match depth {
            ColorDepth::Truecolor => Some(format!("48;2;{};{};{}", self.r, self.g, self.b)),
            ColorDepth::Ansi256 => Some(format!("48;5;{}", self.to_xterm256())),
            ColorDepth::Ansi16 => {
                let i = self.to_ansi16();
                Some(if i < 8 {
                    format!("4{i}")
                } else {
                    format!("10{}", i - 8)
                })
            }
            ColorDepth::None => None,
        }
    }

    /// The colour this anchor becomes at `depth`, as one comparable value:
    /// what [`Style::collapses`] compares, so a pair is judged by the colours
    /// the terminal will really show and not by the hexes asked for.
    #[cfg(test)]
    fn at_depth(self, depth: ColorDepth) -> Option<(u8, u8, u8)> {
        match depth {
            ColorDepth::Truecolor => Some((self.r, self.g, self.b)),
            _ => self.index(depth).map(|i| (i, 0, 0)),
        }
    }

    /// The index this colour is sent as at `depth`: the nearest of the 16
    /// basic colours, or of xterm's 240 fixed ones. `None` at truecolor,
    /// which sends the colour itself, and where no colour is sent.
    pub fn index(self, depth: ColorDepth) -> Option<u8> {
        match depth {
            ColorDepth::Ansi256 => Some(self.to_xterm256()),
            ColorDepth::Ansi16 => Some(self.to_ansi16()),
            ColorDepth::Truecolor | ColorDepth::None => None,
        }
    }

    /// The colour xterm shows for index `i`: what a pair is judged on below
    /// truecolor. A terminal may tune its first 16; these are the values
    /// [`Rgb::to_ansi16`] already picks by.
    pub fn reference(i: u8) -> Rgb {
        match i {
            0..=15 => {
                let (r, g, b) = XTERM16[i as usize];
                Rgb::new(r, g, b)
            }
            16..=231 => {
                let i = (i - 16) as usize;
                let l = |n: usize| CUBE[n] as u8;
                Rgb::new(l(i / 36), l(i / 6 % 6), l(i % 6))
            }
            _ => {
                let v = 8 + 10 * (i - 232);
                Rgb::new(v, v, v)
            }
        }
    }

    /// The index sent for this colour as words on `ground` at `depth`.
    ///
    /// The nearest colour, unless it reads under 4.5:1 on the ground's own
    /// nearest colour; then the nearest that clears it, or the one that reads
    /// best when none does (D301). Quantising each colour alone folds two
    /// hexes 6:1 apart into colours 3:1 apart: slate-light's grey words fall
    /// to xterm's grey on white. With no ground (a theme that paints none)
    /// this is the nearest colour, as it always was.
    pub fn index_on(self, ground: Option<Rgb>, depth: ColorDepth) -> Option<u8> {
        let near = self.index(depth)?;
        let Some(g) = ground.and_then(|g| g.index(depth)) else {
            return Some(near);
        };
        let ratio = |i: u8| index_contrast(i, g);
        if ratio(near) >= TEXT_FLOOR {
            return Some(near);
        }
        let range = match depth {
            ColorDepth::Ansi16 => 0..=15u8,
            _ => 16..=255u8,
        };
        // Nearest, with a change of colourfulness weighed twice over, so a
        // grey that has to move stays a grey and is not traded for the
        // green that happens to sit as close.
        let chroma = |c: Rgb| i32::from(c.r.max(c.g).max(c.b)) - i32::from(c.r.min(c.g).min(c.b));
        let dist = |i: u8| {
            let c = Rgb::reference(i);
            let dc = chroma(c) - chroma(self);
            sqdist(self.r, self.g, self.b, c.r, c.g, c.b) + 2 * dc * dc
        };
        range
            .clone()
            .filter(|&i| ratio(i) >= TEXT_FLOOR)
            .min_by_key(|&i| dist(i))
            .or_else(|| range.max_by(|&a, &b| ratio(a).total_cmp(&ratio(b))))
    }

    /// Nearest xterm-256 index (16..=231 color cube, 232..=255 grayscale).
    ///
    /// Public because the TUI backend needs the same index the SGR printer
    /// picks. A second nearest-color search in the TUI module would let the
    /// alt-screen settings screen and the printed table disagree about what
    /// "nord accent" looks like on a 256-color terminal, which is precisely the
    /// question the live theme preview is there to answer.
    pub fn to_xterm256(self) -> u8 {
        const LEVELS: [i32; 6] = CUBE;
        let nearest = |v: u8| -> (usize, i32) {
            let mut best = 0usize;
            let mut bestd = i32::MAX;
            for (i, l) in LEVELS.iter().enumerate() {
                let d = (v as i32 - l).abs();
                if d < bestd {
                    bestd = d;
                    best = i;
                }
            }
            (best, LEVELS[best])
        };
        let (ri, rv) = nearest(self.r);
        let (gi, gv) = nearest(self.g);
        let (bi, bv) = nearest(self.b);
        let cube_idx = 16 + 36 * ri as i32 + 6 * gi as i32 + bi as i32;
        let cube_dist = sqdist(self.r, self.g, self.b, rv as u8, gv as u8, bv as u8);

        // Grayscale ramp 232..=255 (levels 8,18,…,238).
        let gray = (self.r as i32 + self.g as i32 + self.b as i32) / 3;
        let gi2 = ((gray - 8).clamp(0, 238) as f64 / 10.0).round() as i32;
        let gi2 = gi2.clamp(0, 23);
        let gval = 8 + gi2 * 10;
        let gray_idx = 232 + gi2;
        let gray_dist = sqdist(self.r, self.g, self.b, gval as u8, gval as u8, gval as u8);

        if gray_dist < cube_dist {
            gray_idx as u8
        } else {
            cube_idx as u8
        }
    }

    /// Nearest of the 16 standard ANSI colors, as an SGR fg code (`30..37` /
    /// `90..97`).
    fn to_ansi16_fg(self) -> String {
        let i = self.to_ansi16();
        if i < 8 {
            format!("3{}", i) // 30..37
        } else {
            format!("9{}", i - 8) // 90..97
        }
    }

    /// Index 0..=15 of the nearest standard ANSI color.
    ///
    /// Split out of `to_ansi16_fg` for the same reason `to_xterm256` is public:
    /// the TUI needs the color, not an SGR string, and two independent nearest-
    /// color searches would let the two renderers disagree on a 16-color
    /// terminal.
    pub fn to_ansi16(self) -> u8 {
        let mut best = 0usize;
        let mut bestd = i32::MAX;
        for (i, (r, g, b)) in XTERM16.iter().enumerate() {
            let d = sqdist(self.r, self.g, self.b, *r, *g, *b);
            if d < bestd {
                bestd = d;
                best = i;
            }
        }
        best as u8
    }
}

/// The canonical xterm 16-colour palette.
const XTERM16: [(u8, u8, u8); 16] = [
    (0, 0, 0),
    (205, 0, 0),
    (0, 205, 0),
    (205, 205, 0),
    (0, 0, 238),
    (205, 0, 205),
    (0, 205, 205),
    (229, 229, 229),
    (127, 127, 127),
    (255, 0, 0),
    (0, 255, 0),
    (255, 255, 0),
    (92, 92, 255),
    (255, 0, 255),
    (0, 255, 255),
    (255, 255, 255),
];

/// The six levels of each channel of xterm's 6x6x6 colour cube.
const CUBE: [i32; 6] = [0, 95, 135, 175, 215, 255];

/// WCAG 2's floor for text, the one every painted pair is held to (D301).
const TEXT_FLOOR: f64 = 4.5;

/// The contrast a mark that carries no words needs on its ground (D317).
const LINE_FLOOR: f64 = 3.0;

/// The relative luminance of each of the 256 reference colours, worked out
/// once: [`Rgb::index_on`] runs on every styled span of every frame.
fn luminances() -> &'static [f64; 256] {
    static LUM: std::sync::OnceLock<[f64; 256]> = std::sync::OnceLock::new();
    LUM.get_or_init(|| {
        let mut out = [0.0; 256];
        for (i, l) in out.iter_mut().enumerate() {
            *l = crate::html::relative_luminance(Rgb::reference(i as u8));
        }
        out
    })
}

/// The WCAG contrast between two indices' reference colours.
fn index_contrast(a: u8, b: u8) -> f64 {
    let lum = luminances();
    let (a, b) = (lum[a as usize], lum[b as usize]);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn sqdist(r1: u8, g1: u8, b1: u8, r2: u8, g2: u8, b2: u8) -> i32 {
    let dr = r1 as i32 - r2 as i32;
    let dg = g1 as i32 - g2 as i32;
    let db = b1 as i32 - b2 as i32;
    dr * dr + dg * dg + db * db
}

// ============================================================================
// Capability detection (graceful degradation)
// ============================================================================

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
fn build_draws_rgb(major: u32, build: u32) -> bool {
    (major, build) >= (10, 15063)
}

/// The live width of the output surface, in cells.
///
/// Three sources, in falling order of authority: an explicit `COLUMNS` (the
/// de-facto override, and the only handle a user has when tasqx runs inside
/// something that lies about its size), the terminal itself, and — when the
/// stream is a pipe or the terminal will not answer — [`Ctx::DEFAULT_COLS`].
///
/// It is read ONCE, at context construction, rather than per table: a resize
/// mid-command would otherwise draw a header at one width and its rows at
/// another, and every row of one `list` must agree with every other.
pub fn detect_cols() -> usize {
    cols_of(std::io::stdout().is_terminal())
}

/// [`detect_cols`] for stderr, where a note goes: `tasqx export > slice.json`
/// has no stdout width, but the note about it lands on a terminal that has
/// one (D126).
pub fn detect_stderr_cols() -> usize {
    cols_of(std::io::stderr().is_terminal())
}

/// The width of a stream that is, or is not, a terminal.
fn cols_of(is_terminal: bool) -> usize {
    if let Some(n) = std::env::var("COLUMNS")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|n| *n > 0)
    {
        return n;
    }
    // A redirected stream has no width — asking the *terminal* would answer
    // with the size of a window the bytes are not going to, so don't ask.
    if !is_terminal {
        return Ctx::DEFAULT_COLS;
    }
    ratatui::crossterm::terminal::size()
        .map(|(w, _)| w as usize)
        .unwrap_or(Ctx::DEFAULT_COLS)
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

/// Whether VT processing is available for the stream we are about to write to.
///
/// On Windows the console needs VT explicitly enabled for ANSI to work, and
/// [`enable_vt`] asks the CONSOLE behind THIS stream's handle for it. A pipe is
/// not a console: `GetConsoleMode` fails on every redirected handle, and the
/// fallback that failure triggers — 16 colours and ASCII, or `Caps::PLAIN`
/// outright under `NO_COLOR` — describes a real pre-VT `cmd.exe`, not whatever
/// is reading the other end of a pipe. So the probe may only VETO for a stream
/// that IS a console. A forced pipe keeps the modern profile, which is what
/// forcing means (D76) and what Linux and macOS already did, `enable_vt` being
/// hardcoded true there.
///
/// Both halves of that sentence have to hold for it to mean anything: the
/// caller must pass the handle of the very stream whose `is_terminal()` it
/// passed, or the probe vetoes for a console that was never asked about.
fn vt_for(stream_is_terminal: bool, probe: impl FnOnce() -> bool) -> bool {
    if !stream_is_terminal {
        return true;
    }
    probe()
}

// --- Windows VT enabling -----------------------------------------------------

/// `GetStdHandle` ids, named in portable code rather than inside the
/// `cfg(windows)` module: the mapping is the half that was wrong — stderr's
/// capability read off stdout's console — and out here it can be tested on
/// every platform instead of only the one that breaks.
const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5; // (DWORD)-11
const STD_ERROR_HANDLE: u32 = 0xFFFF_FFF4; // (DWORD)-12

#[cfg(windows)]
fn enable_vt(handle: u32) -> bool {
    winvt::enable(handle)
}

#[cfg(not(windows))]
fn enable_vt(_handle: u32) -> bool {
    true
}

/// Whether stdout takes cursor movement and erases, not only the colour codes
/// `Caps::ansi` promises: a legacy Windows console is given those and shows
/// everything else as text. For a screen that writes its own escapes (`watch`).
pub(crate) fn stdout_takes_vt() -> bool {
    vt_for(std::io::stdout().is_terminal(), || {
        enable_vt(STD_OUTPUT_HANDLE)
    })
}

/// Whether there is a Windows console here that draws 24-bit colour.
fn console_draws_rgb() -> bool {
    windows_version().is_some_and(|(major, build)| build_draws_rgb(major, build))
}

/// Windows' `(major, build)`, or `None` on another platform.
#[cfg(windows)]
fn windows_version() -> Option<(u32, u32)> {
    winvt::version()
}

#[cfg(not(windows))]
fn windows_version() -> Option<(u32, u32)> {
    None
}

#[cfg(windows)]
mod winvt {
    use core::ffi::c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetStdHandle(n: u32) -> *mut c_void;
        fn GetConsoleMode(h: *mut c_void, mode: *mut u32) -> i32;
        fn SetConsoleMode(h: *mut c_void, mode: u32) -> i32;
    }

    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(info: *mut OsVersionInfo) -> i32;
    }

    /// `OSVERSIONINFOW`.
    #[repr(C)]
    struct OsVersionInfo {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        service_pack: [u16; 128],
    }

    const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;
    const INVALID_HANDLE: isize = -1;

    /// Windows' `(major, build)`. `RtlGetVersion` rather than `GetVersionEx`,
    /// which answers 6.2 to a program without a compatibility manifest.
    pub fn version() -> Option<(u32, u32)> {
        let mut info = OsVersionInfo {
            size: core::mem::size_of::<OsVersionInfo>() as u32,
            major: 0,
            minor: 0,
            build: 0,
            platform: 0,
            service_pack: [0; 128],
        };
        // SAFETY: `info` is a live OSVERSIONINFOW with its size filled in.
        (unsafe { RtlGetVersion(&mut info) } == 0).then_some((info.major, info.build))
    }

    /// Try to turn on VT processing for the stream `handle` names. Returns true
    /// if VT is (now) on, false on a legacy console that refuses it.
    ///
    /// The handle is the caller's, not a constant here: VT is a per-handle mode,
    /// so answering for stdout when asked about stderr is a wrong answer, not a
    /// close one.
    pub fn enable(handle: u32) -> bool {
        unsafe {
            let h = GetStdHandle(handle);
            if h.is_null() || h as isize == INVALID_HANDLE {
                return false;
            }
            let mut mode: u32 = 0;
            if GetConsoleMode(h, &mut mode) == 0 {
                // Not a real console (e.g. redirected) — caller's is_tty guards this.
                return false;
            }
            if mode & ENABLE_VIRTUAL_TERMINAL_PROCESSING != 0 {
                return true;
            }
            SetConsoleMode(h, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
        }
    }
}

// ============================================================================
// Styles & the theme
// ============================================================================

/// A concrete, palette-resolved style for a role.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub fg: Option<Rgb>,
    /// The cell background. Only the `surface.*` roles of a theme that paints
    /// its own ground carry one (D301); every other role leaves it `None`, so
    /// its words sit on whatever the screen or the terminal put under them.
    pub bg: Option<Rgb>,
    /// What this role's words are read on when it paints no background of
    /// its own: the canvas of a theme that paints one, the strip for a key.
    /// Never drawn. It only picks the colour sent to a terminal with 256 or
    /// 16 colours, so the pair it lands in still reads (D301,
    /// [`Rgb::index_on`]).
    pub ground: Option<Rgb>,
    pub bold: bool,
    pub dim: bool,
    pub underline: bool,
}

impl Style {
    pub fn fg(rgb: Rgb) -> Self {
        Style {
            fg: Some(rgb),
            ..Default::default()
        }
    }
    pub fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    /// Whether this style's foreground and background become ONE colour at
    /// `depth`: a 16-colour terminal folds the slate canvas and a dark key
    /// strip into the same black, and mint text on a mint band into the same
    /// cyan. Such a pair is drawn in the terminal's own colours, bold, rather
    /// than as words the reader cannot see (terminal-style.md, "Dark slate and
    /// mint": check each pair together).
    pub fn collapses(&self, depth: ColorDepth) -> bool {
        match (self.fg, self.bg) {
            (Some(fg), Some(bg)) => match depth {
                ColorDepth::Truecolor => fg == bg,
                ColorDepth::None => false,
                _ => self.fg_index(depth) == bg.index(depth),
            },
            _ => false,
        }
    }

    /// The index sent for this role's words at 256 or 16 colours: judged on
    /// its own background, or on the ground it is read on.
    pub fn fg_index(&self, depth: ColorDepth) -> Option<u8> {
        self.fg?.index_on(self.bg.or(self.ground), depth)
    }

    /// The index of the background this role's words are read on at 256 or
    /// 16 colours, when the theme names one.
    pub fn ground_index(&self, depth: ColorDepth) -> Option<u8> {
        self.bg.or(self.ground)?.index(depth)
    }

    /// Whether this role is drawn bold at `depth`. xterm draws a bold colour
    /// 0-7 as its bright twin (boldColors), so on 16 colours a bold that
    /// would brighten the words under 4.5:1 on their ground is dropped: the
    /// words keep their colour, and a selected row keeps its marker (D301).
    /// Slate's band is the case: bold black on xterm's light grey is drawn
    /// dark grey, 3.18:1.
    pub fn bold_at(&self, depth: ColorDepth) -> bool {
        if !self.bold || depth != ColorDepth::Ansi16 {
            return self.bold;
        }
        match (self.fg_index(depth), self.ground_index(depth)) {
            (Some(i), Some(g)) if i < 8 => index_contrast(i + 8, g) >= TEXT_FLOOR,
            _ => true,
        }
    }

    /// The SGR parameter for this role's words at `depth`.
    fn sgr_fg(&self, depth: ColorDepth) -> Option<String> {
        match depth {
            ColorDepth::Truecolor => self.fg?.sgr_fg(depth),
            ColorDepth::None => None,
            ColorDepth::Ansi256 | ColorDepth::Ansi16 => {
                let i = self.fg_index(depth)?;
                Some(match i {
                    0..=7 => format!("3{i}"),
                    8..=15 => format!("9{}", i - 8),
                    _ => format!("38;5;{i}"),
                })
            }
        }
    }

    /// Wrap `text` in the SGR escapes this style + capability level imply.
    /// - `ansi=false` → returns `text` untouched (zero escapes).
    /// - `depth=None` → color dropped, bold/underline kept (NO_COLOR).
    ///
    /// Dim is dropped alongside color under `depth=None` (#234 item 7): §8's
    /// degradation table names exactly bold and underline as what survives
    /// `NO_COLOR`, and `ESC[2m` is the kind of colour-substitute attribute
    /// that variable exists to suppress — a `muted` role emitting it left
    /// "plain output" carrying an SGR sequence that piping the same command
    /// already stripped, so the two "give me plain text" paths disagreed.
    pub fn paint(&self, text: &str, caps: &Caps) -> String {
        if !caps.ansi {
            return text.to_string();
        }
        let collapsed = self.collapses(caps.depth);
        let mut codes: Vec<String> = Vec::new();
        if self.bold_at(caps.depth) || collapsed {
            codes.push("1".into());
        }
        if self.dim && caps.depth != ColorDepth::None {
            codes.push("2".into());
        }
        if self.underline {
            codes.push("4".into());
        }
        if collapsed {
            // The terminal's own colours, explicitly: a span read back into
            // a screen (`tui::painted_line`) lands on a painted ground, and
            // bold alone would keep it.
            codes.push("39".into());
            codes.push("49".into());
        } else {
            if let Some(code) = self.sgr_fg(caps.depth) {
                codes.push(code);
            }
            if let Some(code) = self.bg.and_then(|rgb| rgb.sgr_bg(caps.depth)) {
                codes.push(code);
            }
        }
        if codes.is_empty() {
            return text.to_string();
        }
        format!("\x1b[{}m{}\x1b[0m", codes.join(";"), text)
    }
}

/// An unresolved role spec (fg may reference a palette anchor by name).
///
/// The emphasis flags are `Option`: `None` means "not mentioned" so it inherits
/// from the base role on merge, while `Some(false)` explicitly clears it. This is
/// what makes a user override *attribute*-partial — recoloring a role via `fg`
/// alone keeps the base role's bold/dim/underline (DESIGN.md §8 partial override).
#[derive(Clone, Debug, Default)]
struct StyleSpec {
    fg: Option<String>,
    bg: Option<String>,
    bold: Option<bool>,
    dim: Option<bool>,
    underline: Option<bool>,
}

/// A named, resolved theme: palette anchors, role styles, and the urgency ramp.
#[derive(Clone, Debug)]
pub struct Theme {
    pub name: String,
    palette: BTreeMap<String, Rgb>,
    roles: BTreeMap<String, Style>,
    /// Roles that read another role until a theme file names them: the key
    /// strip of a theme that paints no ground is `accent` keys over `muted`
    /// words, whatever a file makes of those two.
    derived: BTreeMap<String, String>,
    ramp: Vec<Rgb>,
}

impl Theme {
    /// Look up a role's style; unknown roles render as plain text.
    pub fn role(&self, name: &str) -> Style {
        match (self.roles.get(name), self.derived.get(name)) {
            (Some(style), _) => *style,
            (None, Some(source)) => self.role(source),
            (None, None) => Style::default(),
        }
    }

    /// Set each role's [`Style::ground`] from the canvas, and a key's from
    /// the strip, after the roles are final: built, or merged with a file.
    fn grounded(mut self) -> Theme {
        let canvas = self.role("surface.canvas").bg;
        let strip = self.role("surface.keys").bg.or(canvas);
        for (name, style) in self.roles.iter_mut() {
            style.ground = match name.as_str() {
                "surface.key" => strip,
                n if HEAT_ROLES.contains(&n) => None,
                _ => canvas,
            };
        }
        self
    }

    /// `role` read on `band`'s background, for words laid on a band that
    /// keep their own colour, as the selected task's context line keeps its
    /// priority, urgency and tags (task #153). The style carries the band's
    /// background, so a 256- or 16-colour terminal is sent the index that
    /// reads on it ([`Rgb::index_on`]). Words that would read under 4.5:1 on
    /// the band at truecolor (a theme file's choice) take the band's own
    /// words instead. A band with no background (a theme that paints no
    /// ground) leaves the role as it is.
    pub fn role_on(&self, role: &str, band: &str) -> Style {
        self.on(self.role(role), band)
    }

    /// [`Theme::ramp_style`] read on `band`'s background, as
    /// [`Theme::role_on`] reads a role.
    pub fn ramp_on(&self, t: f64, band: &str) -> Style {
        self.on(self.ramp_style(t), band)
    }

    fn on(&self, mut s: Style, band: &str) -> Style {
        let b = self.role(band);
        let Some(bg) = b.bg else { return s };
        if s.fg
            .is_none_or(|fg| crate::html::contrast_ratio(fg, bg) < TEXT_FLOOR)
        {
            s.fg = b.fg;
        }
        s.bg = Some(bg);
        s.ground = Some(bg);
        s
    }

    /// The heatmap's four steps of work, when this theme and `depth` keep them
    /// apart: as the terminal shows them, each at least 1.2 times lighter than
    /// the last, or each that much darker, so the order survives without
    /// telling hues apart, and each at least 3:1 on the canvas this theme
    /// paints, a file's own included. `None` (no colour, 16 colours, `mono`,
    /// slate at 256, or a theme file whose steps are too close, out of order
    /// or lost in its canvas) means the caller must tell them apart by glyph.
    pub fn heat(&self, depth: ColorDepth) -> Option<[Style; 4]> {
        let steps = HEAT_ROLES.map(|r| self.role(r));
        let shown = |c: Rgb| match depth {
            ColorDepth::Truecolor => Some(c),
            ColorDepth::Ansi256 => Some(Rgb::reference(c.to_xterm256())),
            ColorDepth::Ansi16 | ColorDepth::None => None,
        };
        let canvas = self.role("surface.canvas").bg.and_then(shown);
        let mut light: Vec<f64> = Vec::new();
        for s in &steps {
            let shown = shown(s.fg?)?;
            if canvas.is_some_and(|on| crate::html::contrast_ratio(shown, on) < LINE_FLOOR) {
                return None;
            }
            // Contrast with black is luminance, whichever way the ramp runs.
            light.push(crate::html::contrast_ratio(shown, Rgb::new(0, 0, 0)));
        }
        let apart = |up: bool| {
            light
                .windows(2)
                .all(|w| if up { w[1] / w[0] } else { w[0] / w[1] } >= 1.2)
        };
        (apart(true) || apart(false)).then_some(steps)
    }

    /// Paint `text` with the named role at the given capability.
    pub fn paint(&self, role: &str, text: &str, caps: &Caps) -> String {
        self.role(role).paint(text, caps)
    }

    /// A named palette anchor (for the HTML palette export).
    pub fn palette_color(&self, name: &str) -> Option<Rgb> {
        self.palette.get(name).copied()
    }

    /// The urgency ramp's anchors, quiet first (D119).
    pub fn ramp(&self) -> &[Rgb] {
        &self.ramp
    }

    /// The ramp anchor for a position `t` on the urgency scale (0..=1, where 1
    /// is "as urgent as an overdue task"). None when the theme defines no ramp
    /// (e.g. `mono`).
    ///
    /// Read in BANDS, one per anchor, and never blended (D119). With `n`
    /// anchors, band `i` covers `t` in `[i/(n-1), (i+1)/(n-1))` and the last
    /// anchor is reached only at the top. The built-ins' three anchors
    /// therefore change at 6 and at 12. A blend from a grey low stop to
    /// `warn` passes through a dark tan that reads as more orange than `warn`
    /// itself, which put M rows visually above H rows. The gauge's length
    /// already carries the magnitude, so all the colour has to say is which
    /// threshold a row has crossed.
    pub fn ramp_band(&self, t: f64) -> Option<Rgb> {
        let last = self.ramp.len().checked_sub(1)?;
        let i = (t.clamp(0.0, 1.0) * last as f64).floor() as usize;
        Some(self.ramp[i.min(last)])
    }

    /// The urgency ramp as a `Style` for a position on the urgency scale.
    pub fn ramp_style(&self, t: f64) -> Style {
        let mut base = self.ramp_band(t).map_or_else(Style::default, Style::fg);
        base.ground = self.role("surface.canvas").bg;
        // The top band is bold in every theme, `mono` included, because
        // `NO_COLOR` keeps emphasis and drops hue. The `overdue` role pairs
        // `danger` with bold for the same reason. Nothing below the top band
        // is bold, so the one emphasis left spends where it matters.
        if t >= 1.0 {
            base.bold()
        } else {
            base
        }
    }

    /// Names of the roles this theme defines (for `theme show`).
    pub fn role_names(&self) -> Vec<String> {
        let names: std::collections::BTreeSet<&String> =
            self.roles.keys().chain(self.derived.keys()).collect();
        names.into_iter().cloned().collect()
    }
}

// ============================================================================
// Built-in themes
// ============================================================================

/// The canonical role set every built-in defines. Palette anchors: `bg`, `fg`,
/// `accent`, `warn`, `danger`, `muted` plus the role-specific hexes.
///
/// The `card.*` roles are deliberately the same achromatic grays in every
/// colored built-in (D76): the task card's design is "structure recedes into
/// gray, only what you act on is emphasized", and a card that turned blue under
/// nord would put the frame back in competition with the content. The grays are
/// mid-tone on purpose — readable on light and dark grounds alike — and
/// `card.strong` carries no color at all, so emphasis is always the terminal's
/// own strongest foreground. A user theme file can still override all three.
///
/// The urgency ramp follows the same reasoning (D119): its quiet end is that
/// grey (`table.label`'s `#8a8a8a`) in every coloured built-in, and its other
/// two anchors are the palette's own `warn` and `danger`. A cold row should
/// recede. It should not be painted in the green `timer.active` means.
fn build(
    name: &str,
    palette: &[(&str, &str)],
    roles: &[(&str, StyleSpec)],
    ramp: &[&str],
) -> Theme {
    let palette: BTreeMap<String, Rgb> = palette
        .iter()
        .filter_map(|(k, v)| Rgb::parse_hex(v).map(|c| (k.to_string(), c)))
        .collect();
    let resolve = |fg: Option<&str>| -> Option<Rgb> {
        let s = fg?;
        if let Some(c) = Rgb::parse_hex(s) {
            Some(c)
        } else {
            palette.get(s).copied()
        }
    };
    let roles: BTreeMap<String, Style> = roles
        .iter()
        .map(|(k, spec)| {
            (
                k.to_string(),
                Style {
                    fg: resolve(spec.fg.as_deref()),
                    bg: resolve(spec.bg.as_deref()),
                    ground: None,
                    bold: spec.bold.unwrap_or(false),
                    dim: spec.dim.unwrap_or(false),
                    underline: spec.underline.unwrap_or(false),
                },
            )
        })
        .collect();
    let ramp: Vec<Rgb> = ramp.iter().filter_map(|h| Rgb::parse_hex(h)).collect();
    Theme {
        name: name.to_string(),
        palette,
        roles,
        derived: BTreeMap::new(),
        ramp,
    }
    .grounded()
}

/// Emphasis a role carries on top of (or instead of) its hue.
#[derive(Clone, Copy)]
enum Em {
    No,
    Bold,
    Dim,
    BoldUnderline,
}

/// Where a role's hue comes from in its palette row: an anchor name (resolved
/// by [`build`]), one of the row's three per-theme hexes, one of its two
/// greys, or nothing at all.
#[derive(Clone, Copy)]
enum Hue {
    Named(&'static str),
    Project,
    Tag,
    Timer,
    /// Labels and the quiet end of the ramp: `#8a8a8a` in the themes that
    /// paint no ground (D76, D119), the row's own quiet text in those that do.
    Quiet,
    /// The card's frame: `#585858`, or the painted row's frame grey.
    Frame,
    Plain,
}

/// The one role template every built-in is made from: role, hue, emphasis
/// when the palette row carries hues, and emphasis when it carries none.
/// `mono` (no hues) spends bold and underline where the coloured themes
/// spend colour, so it stays correct on a NO_COLOR or 16-colour terminal.
///
/// Only a line without a colour is dim: the frame and the chart's ideal in
/// `mono`. Dim is a colour the terminal picks, about half of what the theme
/// asked for, so no contrast measured here would hold on screen (task #153).
const TEMPLATE: [(&str, Hue, Em, Em); 17] = [
    ("header", Hue::Named("accent"), Em::Bold, Em::Bold),
    ("project", Hue::Project, Em::No, Em::No),
    ("tag", Hue::Tag, Em::No, Em::No),
    ("priority.H", Hue::Named("danger"), Em::Bold, Em::Bold),
    ("priority.M", Hue::Named("warn"), Em::No, Em::No),
    ("priority.L", Hue::Named("muted"), Em::No, Em::No),
    ("overdue", Hue::Named("danger"), Em::Bold, Em::BoldUnderline),
    ("timer.active", Hue::Timer, Em::No, Em::Bold),
    ("muted", Hue::Named("muted"), Em::No, Em::No),
    ("danger", Hue::Named("danger"), Em::Bold, Em::Bold),
    ("warn", Hue::Named("warn"), Em::No, Em::No),
    ("accent", Hue::Named("accent"), Em::No, Em::Bold),
    ("table.label", Hue::Quiet, Em::No, Em::No),
    ("chart.ideal", Hue::Quiet, Em::No, Em::Dim),
    ("card.frame", Hue::Frame, Em::No, Em::Dim),
    ("card.label", Hue::Quiet, Em::No, Em::No),
    ("card.strong", Hue::Plain, Em::Bold, Em::Bold),
];

/// The roles a full-screen view paints its ground with (D301). Every built-in
/// defines all five, so a screen reads them without asking whether the theme
/// has them:
///
/// - `surface.canvas`: the whole frame, body text on the theme's ground.
/// - `surface.selected`: the band under the selected row; its foreground
///   replaces every colour on that row, so a state word stays readable on it.
/// - `surface.context`: the quieter band under the selected row's facts.
/// - `surface.keys`: the key strip, and its descriptions.
/// - `surface.key`: a key in the strip.
///
/// A theme that paints no ground (`nord` and the other upstream palettes)
/// leaves the first three empty, so they draw nothing, and sets the strip to
/// its `muted` and `accent` roles: exactly what those screens drew before.
pub const SURFACE_ROLES: [&str; 5] = [
    "surface.canvas",
    "surface.selected",
    "surface.context",
    "surface.keys",
    "surface.key",
];

/// The colours of the dashboard's charts, each read from an older role until a
/// theme file names it (D318), so a file that moves `project` or `tag` moves
/// the line drawn in it too. `chart.open` is the open tasks wherever they are
/// drawn, `chart.scope` the burndown's scope line, `chart.done` finished work
/// and `chart.time` a length of time.
pub const CHART_ROLES: [(&str, &str); 4] = [
    ("chart.open", "project"),
    ("chart.scope", "tag"),
    ("chart.done", "timer.active"),
    ("chart.time", "tag"),
];

/// The activity heatmap's steps, a quiet day to the busiest (D318); a day with
/// nothing done is a dot in `muted`, told apart by its shape. They fill cells
/// and never carry words, so the floor for words does not move them: a step
/// nudged to 4.5:1 would land on its neighbour.
pub const HEAT_ROLES: [&str; 4] = ["heat.1", "heat.2", "heat.3", "heat.4"];

/// The ground a painted theme draws on, as (foreground, background) pairs,
/// plus the two greys that replace the upstream themes' shared ones.
struct Surfaces {
    canvas: (&'static str, &'static str),
    selected: (&'static str, &'static str),
    context: (&'static str, &'static str),
    keys: (&'static str, &'static str),
    /// A key's foreground; it sits on `keys`' background.
    key: &'static str,
    quiet: &'static str,
    frame: &'static str,
}

/// One built-in's palette row: the six anchors every built-in sets, then the
/// three hexes the coloured built-ins differ in beyond them (`project`, `tag`,
/// `timer.active`). `hues: None` is a colourless row: roles take no colour,
/// the template's colourless emphasis, and no ramp. `surfaces: Some` is a
/// theme that paints its own ground. One that paints none is read on a dark
/// profile, and its `muted` on its own `bg` too, so nord's and dracula's are
/// their upstream comment colour lifted until it reads on both, and gruvbox's
/// and solarized's the next grey up in their own scale (task #153).
struct Palette {
    bg: &'static str,
    fg: &'static str,
    accent: &'static str,
    warn: &'static str,
    danger: &'static str,
    muted: &'static str,
    hues: Option<[&'static str; 3]>,
    /// The activity heatmap's four steps of work ([`HEAT_ROLES`]). One hue,
    /// the running timer's, solved for contrast on `bg`: 3.15:1, then up in
    /// equal ratios.
    heat: Option<[&'static str; 4]>,
    surfaces: Option<Surfaces>,
}

/// The palette rows, in [`BUILTINS`] order.
const PALETTES: [(&str, Palette); 7] = [
    (
        // The approved terminal study (terminal-style.md, "Dark slate and
        // mint"), hex for hex.
        "slate",
        Palette {
            bg: "#101b22",
            fg: "#ebeff0",
            accent: "#80e3ce",
            warn: "#f4cf82",
            danger: "#ffb49a",
            muted: "#a7bac5",
            // Projects in sky, tags in lilac (task #153): with both in the
            // muted grey, a dashboard row's facts read as one grey line.
            hues: Some(["#8cc8f0", "#c4b2f5", "#80e3ce"]),
            heat: Some(["#077665", "#2f9986", "#5cbfab", "#89ecd6"]),
            surfaces: Some(Surfaces {
                canvas: ("#ebeff0", "#101b22"),
                selected: ("#0c2424", "#9ce7d4"),
                context: ("#c1e8e3", "#1a353d"),
                keys: ("#d8e2e7", "#1d2c37"),
                key: "#80e3ce",
                quiet: "#a7bac5",
                frame: "#5d7380",
            }),
        },
    ),
    (
        // Slate's roles on an off-white ground (task #34): the mint darkened
        // to read on white, the selected band kept as slate's.
        "slate-light",
        Palette {
            bg: "#f8f9f7",
            fg: "#172321",
            accent: "#0c685b",
            warn: "#8a5a00",
            danger: "#b23a1e",
            muted: "#53635f",
            hues: Some(["#1d5d92", "#6b44a8", "#0c685b"]),
            heat: Some(["#4c9b8c", "#277a6c", "#055a4f", "#003b32"]),
            surfaces: Some(Surfaces {
                canvas: ("#172321", "#f8f9f7"),
                selected: ("#0c2424", "#9ce7d4"),
                context: ("#1f3d3a", "#dcefe9"),
                keys: ("#26343a", "#e3e9ec"),
                key: "#0c685b",
                quiet: "#53635f",
                frame: "#7d8c88",
            }),
        },
    ),
    (
        "nord",
        Palette {
            bg: "#2e3440",
            fg: "#d8dee9",
            accent: "#88c0d0",
            warn: "#ebcb8b",
            danger: "#c5656c",
            muted: "#9aa5bb",
            hues: Some(["#81a1c1", "#b48ead", "#a3be8c"]),
            heat: Some(["#6e8758", "#8aa474", "#aac593", "#ceebb7"]),
            surfaces: None,
        },
    ),
    (
        "gruvbox",
        Palette {
            bg: "#282828",
            fg: "#ebdbb2",
            accent: "#83a598",
            warn: "#fabd2f",
            danger: "#fb4934",
            muted: "#a89984",
            hues: Some(["#83a598", "#d3869b", "#b8bb26"]),
            heat: Some(["#77780a", "#94970f", "#b7b923", "#dce157"]),
            surfaces: None,
        },
    ),
    (
        "dracula",
        Palette {
            bg: "#282a36",
            fg: "#f8f8f2",
            accent: "#8be9fd",
            warn: "#f1fa8c",
            danger: "#ff5555",
            muted: "#8c9cce",
            hues: Some(["#bd93f9", "#ff79c6", "#50fa7b"]),
            heat: Some(["#048936", "#05ac45", "#1fd15a", "#52fc7c"]),
            surfaces: None,
        },
    ),
    (
        "solarized",
        Palette {
            bg: "#002b36",
            fg: "#839496",
            accent: "#268bd2",
            warn: "#b58900",
            danger: "#e8504c",
            muted: "#839496",
            hues: Some(["#268bd2", "#8a8ed8", "#859900"]),
            heat: Some(["#6a7a01", "#849800", "#a3b93a", "#c6de62"]),
            surfaces: None,
        },
    ),
    (
        "mono",
        Palette {
            bg: "#000000",
            fg: "#ffffff",
            accent: "#ffffff",
            warn: "#ffffff",
            danger: "#ffffff",
            muted: "#808080",
            hues: None,
            heat: None,
            surfaces: None,
        },
    ),
];

/// The two greys of the themes that paint no ground (D76, D119).
const QUIET_GREY: &str = "#8a8a8a";
const FRAME_GREY: &str = "#585858";

/// A palette row run through [`TEMPLATE`], then [`SURFACE_ROLES`]. A coloured
/// row's ramp is always its quiet grey, then its own `warn` and `danger`
/// (D119); a colourless row has none.
fn from_template(name: &str, p: &Palette) -> Theme {
    let (quiet, frame) = match &p.surfaces {
        Some(s) => (s.quiet, s.frame),
        None => (QUIET_GREY, FRAME_GREY),
    };
    let mut roles: Vec<(&str, StyleSpec)> = TEMPLATE
        .iter()
        .map(|&(role, hue, coloured, colourless)| {
            let (fg, em) = match p.hues {
                Some([project, tag, timer]) => {
                    let fg = match hue {
                        Hue::Named(s) => Some(s),
                        Hue::Project => Some(project),
                        Hue::Tag => Some(tag),
                        Hue::Timer => Some(timer),
                        Hue::Quiet => Some(quiet),
                        Hue::Frame => Some(frame),
                        Hue::Plain => None,
                    };
                    (fg, coloured)
                }
                None => (None, colourless),
            };
            let on = |b: bool| b.then_some(true);
            let spec = StyleSpec {
                fg: fg.map(str::to_string),
                bg: None,
                bold: on(matches!(em, Em::Bold | Em::BoldUnderline)),
                dim: on(matches!(em, Em::Dim)),
                underline: on(matches!(em, Em::BoldUnderline)),
            };
            (role, spec)
        })
        .collect();
    let pair = |(fg, bg): (&str, &str), bold: bool| StyleSpec {
        fg: Some(fg.to_string()),
        bg: Some(bg.to_string()),
        bold: bold.then_some(true),
        ..Default::default()
    };
    // A key carries no ground of its own: it is read on the strip's, so a
    // file that moves the strip moves the keys with it.
    let key = |fg: &str| StyleSpec {
        fg: Some(fg.to_string()),
        bold: Some(true),
        ..Default::default()
    };
    roles.extend(HEAT_ROLES.iter().enumerate().map(|(i, &r)| {
        let fg = p.heat.map(|h| h[i].to_string());
        (
            r,
            StyleSpec {
                fg,
                ..Default::default()
            },
        )
    }));
    let mut derived: BTreeMap<String, String> = CHART_ROLES
        .iter()
        .map(|&(role, from)| (role.to_string(), from.to_string()))
        .collect();
    match &p.surfaces {
        Some(s) => roles.extend(SURFACE_ROLES.into_iter().zip([
            pair(s.canvas, false),
            pair(s.selected, true),
            pair(s.context, false),
            pair(s.keys, false),
            key(s.key),
        ])),
        None => {
            roles.extend(
                SURFACE_ROLES[..3]
                    .iter()
                    .map(|&r| (r, StyleSpec::default())),
            );
            derived.insert("surface.keys".to_string(), "muted".to_string());
            derived.insert("surface.key".to_string(), "accent".to_string());
        }
    }
    let ramp: &[&str] = match p.hues {
        Some(_) => &[quiet, p.warn, p.danger],
        None => &[],
    };
    let mut theme = build(
        name,
        &[
            ("bg", p.bg),
            ("fg", p.fg),
            ("accent", p.accent),
            ("warn", p.warn),
            ("danger", p.danger),
            ("muted", p.muted),
        ],
        &roles,
        ramp,
    );
    theme.derived = derived;
    theme
}

/// Return a built-in theme by name, or None.
pub fn builtin(name: &str) -> Option<Theme> {
    PALETTES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(n, p)| from_template(n, p))
}

/// Every built-in theme name, in a stable order (for `theme list`).
pub const BUILTINS: [&str; 7] = [
    "slate",
    "slate-light",
    "nord",
    "gruvbox",
    "dracula",
    "solarized",
    "mono",
];

/// The default when nothing selects a theme: slate (D301; nord until then).
pub const DEFAULT_THEME: &str = "slate";

/// What a user theme file extends when it names no `extends`, or names one
/// that is not a built-in: nord, the default those files were written
/// against. A file tuned on nord's colours keeps them when the default moves
/// (D301).
pub const FILE_BASE: &str = "nord";

// ============================================================================
// Resolution + user-file loading
// ============================================================================

/// Resolve which theme *name* wins, by DESIGN.md §8 precedence:
/// `--theme` flag → `$TASQX_THEME` → `[theme] name` in config → default
/// ([`DEFAULT_THEME`]).
pub fn resolve_name(flag: Option<&str>, env: Option<&str>, config: Option<&str>) -> String {
    fn pick(v: Option<&str>) -> Option<&str> {
        v.map(str::trim).filter(|s| !s.is_empty())
    }
    pick(flag)
        .or_else(|| pick(env))
        .or_else(|| pick(config))
        .unwrap_or(DEFAULT_THEME)
        .to_string()
}

/// A parsed user theme file (before merging onto its base).
#[derive(Clone, Debug, Default)]
pub struct UserTheme {
    pub name: Option<String>,
    pub extends: Option<String>,
    pub palette: BTreeMap<String, Rgb>,
    roles: BTreeMap<String, StyleSpec>,
    ramp: Option<Vec<String>>,
    /// Values the parser had to throw away, as ready-to-print fragments (no file
    /// path — `load_reporting` prefixes that). Recorded here because this is the
    /// last point that still holds the raw text that failed to parse; by the time
    /// the overlay reaches `merge`, a mistyped `#gggggg` is indistinguishable
    /// from an anchor the user never wrote.
    pub dropped: Vec<String>,
}

/// Parse a user theme TOML string into an overlay (DESIGN.md §8 shape). Dotted
/// role keys (`priority.H`, `urgency.ramp`) arrive nested under `[roles]`; we
/// flatten them back to literal role names.
pub fn parse_user_theme(src: &str) -> Result<UserTheme, String> {
    let doc: toml_edit::DocumentMut = src
        .parse()
        .map_err(|e| format!("invalid theme TOML: {e}"))?;
    let mut ut = UserTheme {
        name: doc.get("name").and_then(|v| v.as_str()).map(str::to_string),
        extends: doc
            .get("extends")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        ..Default::default()
    };

    if let Some(pal) = doc.get("palette").and_then(|v| v.as_table_like()) {
        for (k, v) in sorted(pal) {
            match v.as_str().and_then(Rgb::parse_hex) {
                Some(hex) => {
                    ut.palette.insert(k.to_string(), hex);
                }
                // A `filter_map` here left `#gggggg` as a parse-clean file whose
                // color simply never applies — the quietest failure in the whole
                // theme path, with nothing on stderr to connect the missing color
                // to the typo that caused it.
                None => ut.dropped.push(format!(
                    "palette.{k} = {} is not #rrggbb; ignored",
                    plain(v)
                )),
            }
        }
    }

    if let Some(roles) = doc.get("roles").and_then(|v| v.as_table_like()) {
        flatten_roles("", roles, &mut ut);
    }

    Ok(ut)
}

/// A table's entries in key order — the order the `toml::Table` this was read
/// through before #737 iterated in, so which of two arrays becomes the ramp and
/// the order of the dropped-value notes do not move with the file's layout.
fn sorted(t: &dyn toml_edit::TableLike) -> Vec<(&str, &toml_edit::Item)> {
    let mut entries: Vec<_> = t.iter().collect();
    entries.sort_unstable_by_key(|(k, _)| *k);
    entries
}

/// A value as TOML spells it, without the file's own spacing, comments or
/// quoting: `'lit'` is quoted back as `"lit"`, as the old parser printed it.
fn plain(v: &toml_edit::Item) -> String {
    let Some(v) = v.as_value() else {
        return v.to_string().trim().to_string();
    };
    let mut v = match v {
        toml_edit::Value::String(s) => toml_edit::Value::from(s.value().as_str()),
        toml_edit::Value::Integer(n) => toml_edit::Value::from(*n.value()),
        toml_edit::Value::Float(f) => toml_edit::Value::from(*f.value()),
        other => other.clone(),
    };
    v.decor_mut().clear();
    v.to_string()
}

/// Recursively flatten a `[roles]` table into literal `a.b` role names,
/// separating style tables from the `urgency.ramp` array.
fn flatten_roles(prefix: &str, table: &dyn toml_edit::TableLike, ut: &mut UserTheme) {
    for (k, v) in sorted(table) {
        let name = if prefix.is_empty() {
            k.to_string()
        } else {
            format!("{prefix}.{k}")
        };
        if let Some(arr) = v.as_array() {
            let ramp: Vec<String> = arr
                .iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect();
            // Any array role is treated as the (single) urgency ramp.
            ut.ramp = Some(ramp);
        } else if v.is_array_of_tables() {
            // An array of tables holds no strings, so it is an empty ramp.
            ut.ramp = Some(Vec::new());
        } else if let Some(t) = v.as_table_like() {
            if is_style_table(t) {
                ut.roles.insert(name, style_from_table(t));
            } else {
                flatten_roles(&name, t, ut);
            }
        }
    }
}

/// A style table holds only scalar style keys; a namespace table holds sub-tables.
fn is_style_table(t: &dyn toml_edit::TableLike) -> bool {
    t.iter()
        .all(|(_, v)| v.is_str() || v.as_bool().is_some() || v.is_integer())
        && t.iter()
            .any(|(k, _)| matches!(k, "fg" | "bg" | "bold" | "dim" | "underline"))
}

fn style_from_table(t: &dyn toml_edit::TableLike) -> StyleSpec {
    // `None` for an absent key so merge() inherits that attribute from the base
    // role; only keys the user actually wrote override.
    StyleSpec {
        fg: t.get("fg").and_then(|v| v.as_str()).map(str::to_string),
        bg: t.get("bg").and_then(|v| v.as_str()).map(str::to_string),
        bold: t.get("bold").and_then(|v| v.as_bool()),
        dim: t.get("dim").and_then(|v| v.as_bool()),
        underline: t.get("underline").and_then(|v| v.as_bool()),
    }
}

/// Merge a `UserTheme` overlay onto a base theme: only keys present in the
/// overlay override; everything else falls through to `base` (partial override).
pub fn merge(base: &Theme, user: &UserTheme) -> Theme {
    let mut palette = base.palette.clone();
    for (k, v) in &user.palette {
        palette.insert(k.clone(), *v);
    }

    // Resolve an overlay role spec against the *merged* palette.
    let resolve = |fg: Option<&str>| -> Option<Rgb> {
        let s = fg?;
        if let Some(c) = Rgb::parse_hex(s) {
            Some(c)
        } else {
            palette.get(s).copied()
        }
    };

    // Attribute-partial override: start from the base role's resolved style and
    // apply only the attributes the overlay actually specifies. A color-only
    // override (`fg` alone) therefore keeps the base role's bold/dim/underline,
    // which matters most under NO_COLOR where emphasis is the only signal left.
    let mut roles = base.roles.clone();
    let mut derived = base.derived.clone();
    for (k, spec) in &user.roles {
        // A role the base derives from another starts from what it reads
        // now, and from here on is the file's own.
        let mut style = roles.get(k).copied().unwrap_or_else(|| base.role(k));
        derived.remove(k);
        if spec.fg.is_some() {
            style.fg = resolve(spec.fg.as_deref());
        }
        if spec.bg.is_some() {
            style.bg = resolve(spec.bg.as_deref());
        }
        if let Some(b) = spec.bold {
            style.bold = b;
        }
        if let Some(d) = spec.dim {
            style.dim = d;
        }
        if let Some(u) = spec.underline {
            style.underline = u;
        }
        roles.insert(k.clone(), style);
    }

    let ramp = match &user.ramp {
        Some(list) => list.iter().filter_map(|h| Rgb::parse_hex(h)).collect(),
        None => base.ramp.clone(),
    };

    Theme {
        name: user.name.clone().unwrap_or_else(|| base.name.clone()),
        palette,
        roles,
        derived,
        ramp,
    }
    .grounded()
}

/// What the user's `<name>.toml` contributed to a load, and what it cost.
///
/// The two call paths need different answers to the same load, which is why the
/// severity is in the type rather than in a bare string: the render path warns
/// and renders anyway (a broken theme must never fail a task capture), while
/// `theme show` must refuse a `Rejected` outright — printing nord when the user
/// asked for `mine` is exactly the failure
/// `theme_show_rejects_an_unknown_name` was written to stop, reached through a
/// file instead of a name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileOutcome {
    /// No `<name>.toml` (or no themes dir at all): a built-in, or the default.
    /// The overwhelmingly common case — it must stay silent, or every run of
    /// every built-in theme prints a warning.
    Untouched,
    /// The file was read and merged. Each string names a piece of it that had to
    /// be dropped anyway: an `extends` naming a non-built-in, a hex value that
    /// does not parse. Empty means a clean file.
    Merged(Vec<String>),
    /// The file exists but yielded no theme at all — unreadable, or invalid
    /// TOML. The theme handed back is a fallback the user never asked for.
    Rejected(String),
}

// Both readers now live in `config_cmd.rs`/`context.rs` (#193, completing D46): the
// render path (`build_ctx`) warns and continues, `theme show` refuses a
// rejection the way it already refuses an unknown *name*, and `theme list`
// marks a file it could not load rather than offering it plain.
impl FileOutcome {
    /// The complaint that means "this is not the theme you asked for". `None`
    /// for `Merged`, however many pieces it dropped: the user's name, palette
    /// and roles did apply, so `theme show` is still showing their theme.
    pub fn rejection(&self) -> Option<&str> {
        match self {
            FileOutcome::Rejected(m) => Some(m),
            FileOutcome::Untouched | FileOutcome::Merged(_) => None,
        }
    }

    /// Every complaint, in file order — what the render path prints, which does
    /// not care about the severity because it continues either way.
    pub fn messages(&self) -> &[String] {
        match self {
            FileOutcome::Untouched => &[],
            FileOutcome::Merged(v) => v,
            // One rejection is still one message; `from_ref` avoids storing the
            // single-element case as a Vec that could then hold two.
            FileOutcome::Rejected(m) => std::slice::from_ref(m),
        }
    }
}

/// A theme plus what loading it had to say. `load` throws the second half away.
pub struct Loaded {
    pub theme: Theme,
    pub file: FileOutcome,
}

/// Load a theme by name: a user file `<themes_dir>/<name>.toml` wins (extending
/// its `extends` base or `nord`); otherwise a built-in; otherwise the default.
///
/// This is `load` with the diagnostics kept instead of discarded. Every failure
/// here used to be an `if let Ok` or a `filter_map` that fell through to nord at
/// exit 0 with an empty stderr: a mistyped bracket in `themes/mine.toml`
/// rendered every subsequent command in nord and never said why, even though
/// `parse_user_theme` had already formatted the line and column.
pub fn load_reporting(name: &str, themes_dir: Option<&std::path::Path>) -> Loaded {
    load_file(name, read_theme_file(name, themes_dir).as_ref())
}

/// A user's `<name>.toml` as read once: where it is and what reading it gave.
/// Split from the parse so a caller can key a cache on exactly the bytes it
/// then parses (`config edit`'s preview), with no second read in between.
pub(crate) struct ThemeFile {
    pub path: std::path::PathBuf,
    pub read: std::io::Result<String>,
}

/// Read `<themes_dir>/<name>.toml`; `None` when there is no themes dir.
pub(crate) fn read_theme_file(
    name: &str,
    themes_dir: Option<&std::path::Path>,
) -> Option<ThemeFile> {
    let path = themes_dir?.join(format!("{name}.toml"));
    let read = std::fs::read_to_string(&path);
    Some(ThemeFile { path, read })
}

/// [`load_reporting`] on a file already read: no file system access.
pub(crate) fn load_file(name: &str, file: Option<&ThemeFile>) -> Loaded {
    // The fallback used by every early return below: the built-in of the same
    // name if there is one, else the default. Unchanged from before.
    let fallback = || Loaded {
        theme: builtin(name).unwrap_or_else(default_theme),
        file: FileOutcome::Untouched,
    };
    let Some(file) = file else {
        return fallback();
    };
    // `at` prefixes every message: a user with several theme files needs to know
    // WHICH one is being skipped, and the path is the only thing that says so.
    let at = format!("theme file {}", file.path.display());

    let src = match &file.read {
        Ok(src) => src,
        // "No such file" is how a built-in name resolves, not a problem.
        // Anything else — a directory, a permission bit, a bad symlink — is a
        // file the user meant to be read and that they will never see used.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return fallback(),
        Err(e) => {
            return Loaded {
                theme: builtin(name).unwrap_or_else(default_theme),
                file: FileOutcome::Rejected(format!("{at}: {e}")),
            };
        }
    };

    let user = match parse_user_theme(src) {
        Ok(user) => user,
        // The toml error carries the line and column; that string was built and
        // then dropped on the floor by the old `if let Ok`.
        Err(e) => {
            return Loaded {
                theme: builtin(name).unwrap_or_else(default_theme),
                file: FileOutcome::Rejected(format!("{at}: {e}")),
            };
        }
    };

    // Everything below is a file that DID load, with pieces of it dropped.
    let mut dropped: Vec<String> = user
        .dropped
        .iter()
        .map(|what| format!("{at}: {what}"))
        .collect();

    let base_name = user
        .extends
        .clone()
        .unwrap_or_else(|| FILE_BASE.to_string());
    let base = match builtin(&base_name) {
        Some(base) => base,
        None => {
            // Say "built-in", not just "unknown": `builtin()` is the only lookup
            // here, so `extends = "myothertheme"` naming another *user* file is
            // dropped exactly the same way, and a message that merely listed the
            // known names would leave that user re-reading their own file.
            dropped.push(format!(
                "{at}: extends {base_name:?}, which is not a built-in theme (extends must name one of: {}); extended {FILE_BASE} instead",
                BUILTINS.join(", ")
            ));
            builtin(FILE_BASE).expect("the file base is a built-in")
        }
    };
    let mut merged = merge(&base, &user);

    // `merge` drops unparsable ramp entries and unresolvable role colors through
    // a filter_map and an `Option`, and neither keeps the raw string, so the
    // complaints are reconstructed here from the overlay against the *merged*
    // palette — the same palette `merge` resolved against, so this cannot
    // disagree with what actually happened.
    if let Some(list) = &user.ramp {
        for h in list.iter().filter(|h| Rgb::parse_hex(h).is_none()) {
            dropped.push(format!(
                "{at}: urgency.ramp entry {h:?} is not #rrggbb; ignored"
            ));
        }
    }
    for (role, spec) in &user.roles {
        for (key, value) in [("fg", &spec.fg), ("bg", &spec.bg)] {
            let Some(value) = value.as_deref() else {
                continue;
            };
            if Rgb::parse_hex(value).is_none() && !merged.palette.contains_key(value) {
                // Note this is worse than "ignored": `merge` writes the
                // unresolved `None` over the base role's color, so the role
                // ends up with no color at all rather than the one it
                // inherited.
                dropped.push(format!(
                    "{at}: roles.{role} {key} {value:?} is neither #rrggbb nor a [palette] key; {role} rendered without that color"
                ));
            }
        }
    }

    if user.name.is_none() {
        merged.name = name.to_string();
    }
    Loaded {
        theme: merged,
        file: FileOutcome::Merged(dropped),
    }
}

/// Load a theme by name, discarding what loading it had to say: the tests'
/// shorthand. The program itself reports (`load_reporting`), or, for
/// `config edit`'s live preview, parses one read it keyed a cache on
/// ([`load_file`]), where an `eprintln!` would corrupt the frame.
#[cfg(test)]
pub fn load(name: &str, themes_dir: Option<&std::path::Path>) -> Theme {
    load_reporting(name, themes_dir).theme
}

/// The compiled-in default theme ([`DEFAULT_THEME`]), always available with
/// zero files.
pub fn default_theme() -> Theme {
    builtin(DEFAULT_THEME).expect("the default is a built-in")
}

// ============================================================================
// Render context
// ============================================================================

/// The bundle every render function receives: the active theme + the detected
/// terminal capability + how wide the surface is. One lookup surface, so no
/// command hard-codes a color — or a column width.
pub struct Ctx {
    pub theme: Theme,
    pub caps: Caps,
    /// How many CELLS wide a table may lay itself out over. Not a capability
    /// (it changes when the user drags a window edge, and `Caps` is `Copy` state
    /// several tests build by literal), so it rides on the context instead.
    pub cols: usize,
    /// How the task-detail view writes timestamps and durations
    /// (`detail.time_format`, resolved once per process the same way the MCP
    /// server already does — see `config_cmd::config_detail_time_format`).
    /// Defaults to [`TimeFormat::Both`], `detail.time_format`'s own default, so
    /// a `Ctx` built by a test or another render path that never calls
    /// [`Ctx::with_time_format`] renders exactly as before this field existed.
    pub time_format: TimeFormat,
}

impl Ctx {
    /// The width to lay out for when the real one is unknowable — piped,
    /// redirected, or a terminal that will not answer. Deliberately a constant
    /// rather than "unbounded": a pipe has no width, and a table that grows to
    /// its content there would be a different shape for every store, which is
    /// exactly what a script diffing two runs must not see.
    pub const DEFAULT_COLS: usize = 100;
    /// Narrower than this and the table has no room for its own headers, so the
    /// minimum column budgets take over and rows are allowed to overflow.
    pub const MIN_COLS: usize = 40;
    /// An ultrawide terminal is not an invitation to draw a 300-cell row; past
    /// this the eye loses the line it is reading (see `typography`).
    pub const MAX_COLS: usize = 160;

    pub fn new(theme: Theme, caps: Caps) -> Self {
        Ctx {
            theme,
            caps,
            cols: Self::DEFAULT_COLS,
            time_format: TimeFormat::Both,
        }
    }

    /// Lay out for `cols` cells, clamped to the range a table can actually use.
    pub fn with_cols(mut self, cols: usize) -> Self {
        self.cols = cols.clamp(Self::MIN_COLS, Self::MAX_COLS);
        self
    }

    /// Render timestamps and durations per `detail.time_format` (D49's "on
    /// the one retreat" reaching `show`, not only `tasqx_get_task`).
    pub fn with_time_format(mut self, time_format: TimeFormat) -> Self {
        self.time_format = time_format;
        self
    }

    pub fn paint(&self, role: &str, text: &str) -> String {
        self.theme.paint(role, text, &self.caps)
    }

    /// Leading marker for footer hints (`▸` / `>`).
    pub fn arrow(&self) -> &'static str {
        if self.caps.unicode {
            "▸"
        } else {
            ">"
        }
    }

    /// Inline separator (`·` / `-`), ASCII on dumb/legacy terminals.
    pub fn mid(&self) -> &'static str {
        if self.caps.unicode {
            "·"
        } else {
            "-"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---- capability degradation --------------------------------------------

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
    fn parse_hex_rejects_non_ascii_six_bytes() {
        // "1€45" is exactly 6 bytes but not 6 ASCII chars — must not panic.
        assert_eq!(Rgb::parse_hex("1€45"), None);
        assert_eq!(Rgb::parse_hex("#88c0d0"), Some(Rgb::new(0x88, 0xc0, 0xd0)));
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

    /// A pipe is not a legacy console, and the console probe does not speak for
    /// one. `GetConsoleMode` fails on every redirected Windows handle, so
    /// colour forced through a pipe — `CLICOLOR_FORCE=1 tasqx list | less -R`,
    /// a CI log, and this suite's own forced fixtures — was handed `cmd.exe`'s
    /// profile. The same command on Linux and macOS got the modern one, since
    /// `enable_vt` is hardcoded true there, which is why only Windows went red.
    #[test]
    fn a_failed_console_probe_speaks_only_for_a_console() {
        // A real pre-VT console: its own answer stands, both ways.
        assert!(!vt_for(true, || false), "a console answers for itself");
        assert!(vt_for(true, || true));
        // A pipe: the probe cannot answer for it, so it does not get a veto.
        assert!(vt_for(false, || false), "a pipe is not a legacy console");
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

    /// VT is a per-HANDLE mode on Windows, so "is VT on?" has no answer until
    /// the stream is named — and `enable_vt` probed `STD_OUTPUT_HANDLE`
    /// whatever it was asked about, while `Caps::detect_stderr` passed
    /// stderr's own `is_terminal()`. On `tasqx export > slice.json` with a
    /// console stderr — D126's own example — the note's capability was read
    /// off the redirected stdout, and the probe vetoed for a console nobody
    /// had asked about. Both callers now name their own handle; this pins that
    /// those two handles are not the same one.
    #[test]
    fn each_stream_names_its_own_console_handle() {
        assert_eq!(STD_OUTPUT_HANDLE, -11i32 as u32, "GetStdHandle's stdout id");
        assert_eq!(STD_ERROR_HANDLE, -12i32 as u32, "GetStdHandle's stderr id");
        assert_ne!(
            STD_OUTPUT_HANDLE, STD_ERROR_HANDLE,
            "stderr's capability would be read off stdout's console"
        );
    }

    // ---- style rendering at each depth -------------------------------------

    fn caps(depth: ColorDepth, ansi: bool) -> Caps {
        Caps {
            depth,
            ansi,
            unicode: true,
        }
    }

    #[test]
    fn truecolor_emits_24bit_escape() {
        let s = Style::fg(Rgb::new(0x88, 0xc0, 0xd0));
        let out = s.paint("x", &caps(ColorDepth::Truecolor, true));
        assert!(out.contains("\x1b[38;2;136;192;208m"), "{out:?}");
    }

    #[test]
    fn ansi256_emits_indexed_escape() {
        let s = Style::fg(Rgb::new(0x88, 0xc0, 0xd0));
        let out = s.paint("x", &caps(ColorDepth::Ansi256, true));
        assert!(out.contains("\x1b[38;5;"), "{out:?}");
        assert!(!out.contains("38;2;"));
    }

    #[test]
    fn ansi16_emits_basic_escape() {
        let s = Style::fg(Rgb::new(0xbf, 0x61, 0x6a));
        let out = s.paint("x", &caps(ColorDepth::Ansi16, true));
        // basic fg is 3x or 9x, never a 38;2 / 38;5 color.
        assert!(!out.contains("38;2;") && !out.contains("38;5;"), "{out:?}");
        assert!(out.starts_with("\x1b["), "{out:?}");
    }

    #[test]
    fn no_color_emits_zero_color_but_keeps_bold() {
        let s = Style::fg(Rgb::new(0xbf, 0x61, 0x6a)).bold();
        let out = s.paint("x", &caps(ColorDepth::None, true));
        assert!(
            !out.contains("38;2;") && !out.contains("38;5;"),
            "no color: {out:?}"
        );
        assert!(out.contains("\x1b[1m"), "bold kept: {out:?}");
    }

    /// #234 item 7: `NO_COLOR` (§8's degradation table) names bold/underline
    /// as what survives — dim is not on that list, and `paint`'s own doc
    /// comment says "color dropped, bold/underline kept (NO_COLOR)". A dim
    /// role emitting `ESC[2m` under `NO_COLOR` is a colour-substitute SGR
    /// slipping through a filter that was supposed to zero every SGR but the
    /// two named ones.
    #[test]
    fn no_color_drops_dim_along_with_color() {
        let s = Style {
            dim: true,
            ..Default::default()
        };
        let out = s.paint("x", &caps(ColorDepth::None, true));
        assert_eq!(out, "x", "dim must not survive NO_COLOR: {out:?}");
    }

    #[test]
    fn plain_emits_zero_ansi() {
        let s = Style {
            underline: true,
            ..Style::fg(Rgb::new(0xbf, 0x61, 0x6a)).bold()
        };
        let out = s.paint("hello", &Caps::PLAIN);
        assert_eq!(out, "hello");
        assert!(!out.contains('\x1b'));
    }

    // ---- theme resolution + precedence -------------------------------------

    #[test]
    fn precedence_flag_beats_all() {
        let n = resolve_name(Some("dracula"), Some("gruvbox"), Some("mono"));
        assert_eq!(n, "dracula");
    }

    #[test]
    fn precedence_env_beats_config() {
        let n = resolve_name(None, Some("gruvbox"), Some("mono"));
        assert_eq!(n, "gruvbox");
    }

    #[test]
    fn precedence_config_beats_default() {
        let n = resolve_name(None, None, Some("solarized"));
        assert_eq!(n, "solarized");
    }

    #[test]
    fn precedence_empty_falls_to_default() {
        let n = resolve_name(Some(""), Some(""), None);
        assert_eq!(n, DEFAULT_THEME);
    }

    #[test]
    fn all_builtins_load() {
        for name in BUILTINS {
            let t = builtin(name).unwrap_or_else(|| panic!("missing {name}"));
            assert_eq!(t.name, name);
            // Every built-in defines the core roles.
            for role in [
                "header",
                "overdue",
                "priority.H",
                "project",
                "tag",
                "card.frame",
                "card.label",
                "card.strong",
            ] {
                assert!(
                    t.role_names().iter().any(|r| r == role),
                    "{name} missing {role}"
                );
            }
        }
    }

    /// The four colored built-ins repeat a structurally identical role table
    /// where only the hexes differ, and `all_builtins_load` checks a hand-fixed
    /// eight-role list — so role #16 present in three themes and missing from
    /// the fourth passed the suite. Derived from the themes themselves: every
    /// colored built-in must define exactly the role-name set nord does, so a
    /// role added to one joins all four or this goes red naming the gap.
    /// `mono` is exempt by design — it is the deliberately-reduced theme.
    #[test]
    fn the_colored_builtins_define_one_role_set() {
        let reference: Vec<String> = builtin("nord").unwrap().role_names();
        for name in BUILTINS.iter().filter(|n| **n != "mono") {
            let roles = builtin(name).unwrap().role_names();
            assert_eq!(
                roles, reference,
                "{name} defines a different role set than nord — a role added \
                 to one colored theme must be added to all of them"
            );
        }
    }

    // ---- 'extends' partial override -----------------------------------------

    #[test]
    fn extends_partial_override_merges() {
        let src = r##"
name    = "mine"
extends = "nord"

[palette]
danger = "#ff0000"

[roles]
tag        = { fg = "#123456" }
priority.H = { fg = "danger", bold = true }
"##;
        let user = parse_user_theme(src).expect("parse");
        assert_eq!(user.extends.as_deref(), Some("nord"));
        let base = builtin("nord").unwrap();
        let merged = merge(&base, &user);

        // Overridden: tag fg is the user hex.
        assert_eq!(merged.role("tag").fg, Some(Rgb::new(0x12, 0x34, 0x56)));
        // Overridden palette anchor flows into priority.H's "danger" reference.
        assert_eq!(
            merged.role("priority.H").fg,
            Some(Rgb::new(0xff, 0x00, 0x00))
        );
        assert!(merged.role("priority.H").bold);
        // NOT overridden: header falls through to nord's accent (bold).
        assert_eq!(merged.role("header"), base.role("header"));
        assert!(merged.role("header").bold);
        // NOT overridden: ramp inherited from base.
        assert_eq!(merged.ramp().len(), base.ramp().len());
    }

    #[test]
    fn color_only_override_keeps_base_emphasis() {
        // Recoloring an emphasized role via `fg` alone must preserve the base
        // role's bold (attribute-partial merge), not silently de-emphasize it.
        let src = r##"
extends = "nord"
[roles]
header = { fg = "#abcdef" }
"##;
        let user = parse_user_theme(src).expect("parse");
        let base = builtin("nord").unwrap();
        let merged = merge(&base, &user);
        assert_eq!(merged.role("header").fg, Some(Rgb::new(0xab, 0xcd, 0xef)));
        assert!(
            merged.role("header").bold,
            "base bold survives a color-only override"
        );
        // An explicit `bold = false` still clears it.
        let src2 = r##"
extends = "nord"
[roles]
header = { bold = false }
"##;
        let user2 = parse_user_theme(src2).expect("parse");
        let merged2 = merge(&base, &user2);
        assert!(
            !merged2.role("header").bold,
            "explicit bold=false clears emphasis"
        );
        // fg untouched by the emphasis-only override.
        assert_eq!(merged2.role("header").fg, base.role("header").fg);
    }

    #[test]
    fn extends_ramp_override() {
        let src = r##"
extends = "nord"
[roles]
urgency.ramp = ["#000000", "#ffffff"]
"##;
        let user = parse_user_theme(src).unwrap();
        let merged = merge(&builtin("nord").unwrap(), &user);
        assert_eq!(merged.ramp(), &[Rgb::new(0, 0, 0), Rgb::new(255, 255, 255)]);
    }

    /// D119: the ramp is read in bands, one per anchor, and never blended.
    ///
    /// Blending from a grey low stop to `warn` passes through a dark tan of
    /// the same hue as `warn` and lower lightness, and that reads as MORE
    /// orange than `warn` itself: rendered on a real store, the M rows looked
    /// warmer than the H rows above them. So rule 6's ranking broke in the
    /// colour channel. The bar already carries the magnitude, which leaves the
    /// colour to say only which threshold a row has crossed.
    #[test]
    fn the_ramp_is_read_in_bands_not_blended() {
        let t = builtin("nord").unwrap();
        let a = t.ramp().to_vec();
        assert_eq!(a.len(), 3);
        for (at, want) in [
            (0.0, a[0]),
            (0.49, a[0]),
            (0.5, a[1]),
            (0.99, a[1]),
            (1.0, a[2]),
            (1.7, a[2]),
        ] {
            assert_eq!(t.ramp_style(at).fg, Some(want), "at {at}");
        }
    }

    /// D119: every coloured built-in's ramp runs quiet, then `warn`, then
    /// `danger`, and the quiet end is the achromatic `table.label` grey.
    ///
    /// It used to start at the theme's green, the hue `timer.active` uses, so a
    /// cold row's urgency read as reassuring rather than quiet (#329). The
    /// middle and top are the palette's own `warn` and `danger` so the ramp
    /// cannot disagree with the roles that already mean those things.
    #[test]
    fn every_coloured_builtin_ramp_runs_quiet_then_warn_then_danger() {
        for name in BUILTINS.iter().filter(|n| **n != "mono") {
            let t = builtin(name).unwrap();
            let quiet = t.role("table.label").fg.expect("table.label has a colour");
            assert_eq!(
                t.ramp(),
                &[
                    quiet,
                    t.palette_color("warn").unwrap(),
                    t.palette_color("danger").unwrap(),
                ],
                "{name}'s ramp is not quiet → warn → danger"
            );
            // A theme on the reader's own ground keeps D119's achromatic
            // grey. A painted one uses its quiet text, which is tuned to its
            // canvas and measured by the contrast test (D301).
            let painted = t.role("surface.canvas").bg.is_some();
            assert!(
                painted || (quiet.r == quiet.g && quiet.g == quiet.b),
                "{name}'s quiet end has a hue: {quiet:?}"
            );
        }
    }

    /// The top band is bold in EVERY built-in, not only in `mono`.
    ///
    /// `NO_COLOR` keeps emphasis and drops hue (DESIGN.md §8), so a top band
    /// that was `danger` and nothing else gave the one overdue row on a real
    /// store no mark at all under it. The `overdue` role is `danger` plus
    /// bold for the same reason.
    #[test]
    fn the_top_band_is_bold_in_every_builtin_so_it_survives_no_color() {
        for name in BUILTINS {
            let t = builtin(name).unwrap();
            assert!(t.ramp_style(1.0).bold, "{name}: top band not bold");
            assert!(!t.ramp_style(0.99).bold, "{name}: bold below the top band");
        }
    }

    /// Every built-in is a palette row of the one role template: each defines
    /// exactly the template's roles plus the surface roles, with the emphasis
    /// column its row selects (coloured or colourless), and only a colourless row drops hue.
    #[test]
    fn every_builtin_is_a_palette_row_of_the_one_template() {
        let names: Vec<&str> = PALETTES.iter().map(|(n, _)| *n).collect();
        assert_eq!(names, BUILTINS);
        let mut template: Vec<&str> = TEMPLATE.iter().map(|r| r.0).collect();
        template.extend(SURFACE_ROLES);
        template.extend(CHART_ROLES.map(|(role, _)| role));
        template.extend(HEAT_ROLES);
        template.sort_unstable();
        for (name, p) in &PALETTES {
            let t = builtin(name).unwrap();
            assert_eq!(t.role_names(), template, "{name}");
            for &(role, hue, coloured, colourless) in &TEMPLATE {
                let s = t.role(role);
                let em = if p.hues.is_some() {
                    coloured
                } else {
                    colourless
                };
                let want = (
                    matches!(em, Em::Bold | Em::BoldUnderline),
                    matches!(em, Em::Dim),
                    matches!(em, Em::BoldUnderline),
                );
                assert_eq!((s.bold, s.dim, s.underline), want, "{name} {role}");
                let hued = p.hues.is_some() && !matches!(hue, Hue::Plain);
                assert_eq!(s.fg.is_some(), hued, "{name} {role} fg");
            }
        }
    }

    /// `mono` has no ramp, so the top band reads as bold and nothing below it
    /// does: the one emphasis mono has is spent where a coloured theme spends
    /// `danger`, not on a row that is merely high priority.
    #[test]
    fn mono_has_no_ramp_color_and_bolds_only_the_top_band() {
        let t = builtin("mono").unwrap();
        assert_eq!(t.ramp_style(0.5).fg, None);
        assert!(!t.ramp_style(0.9).bold, "below the top band is not bold");
        assert!(t.ramp_style(1.0).bold, "the top band must still read");
    }

    // ---- user-file diagnostics ----------------------------------------------
    //
    // Every case below used to fall through to nord in silence: the `if let Ok`
    // pair in `load` threw away both the io error and the toml error (which
    // already carries the line and column the user needs), `builtin(&base_name)`
    // turned an unknown `extends` into the default, and both hex parsers are
    // `filter_map`s. A mistyped bracket in `~/.config/tasqx/themes/mine.toml`
    // therefore rendered every subsequent `tasqx list` in nord with nothing on
    // stderr and exit 0.

    /// A scratch themes directory, unique per test so the suite's threads cannot
    /// collide, and never the user's real `~/.config/tasqx/themes`.
    fn scratch_themes_dir(tag: &str) -> std::path::PathBuf {
        let mut d = std::env::temp_dir();
        d.push(format!("tasqx-theme-diag-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("create scratch themes dir");
        d
    }

    fn write_theme(dir: &std::path::Path, name: &str, src: &str) {
        std::fs::write(dir.join(format!("{name}.toml")), src).expect("write theme file");
    }

    #[test]
    fn missing_user_file_reports_nothing() {
        // The common case: every built-in name resolves with no file on disk, so
        // a NotFound must stay silent or the warning fires on every single run.
        let dir = scratch_themes_dir("absent");
        let loaded = load_reporting("gruvbox", Some(&dir));
        assert_eq!(loaded.theme.name, "gruvbox");
        assert_eq!(loaded.file, FileOutcome::Untouched);
    }

    /// The property is that the io error REACHES the user, so they learn why the
    /// file could not be read — not that the operating system phrases it any
    /// particular way.
    ///
    /// # Why this asks the platform instead of naming the message
    ///
    /// The assertion used to be `msg.contains("directory")`, which is Linux's
    /// phrasing of this failure ("Is a directory (os error 21)") and is not
    /// Windows's ("Access is denied. (os error 5)"). The technique below — a
    /// DIRECTORY where a file belongs, so the read fails without depending on
    /// chmod, which root ignores — is genuinely portable; only the assertion on
    /// top of it was not, and it turned `test (windows-latest)` red from
    /// 2026-07-26 until it was fixed. A permanently red platform job is worse
    /// than a missing one: it trains everyone to stop reading the only signal
    /// that would catch a real Windows regression.
    ///
    /// So the expected text is obtained by performing the SAME read here and
    /// asking the resulting `io::Error` what it says. That is stronger than the
    /// old spelling as well as portable: it pins the exact error the user is
    /// shown rather than one word that happened to appear in it.
    #[test]
    fn unreadable_user_file_is_rejected_with_the_io_error() {
        let dir = scratch_themes_dir("unreadable");
        let path = dir.join("mine.toml");
        std::fs::create_dir_all(&path).expect("mkdir mine.toml");

        // What this platform says about reading a directory as a file. Taken
        // from the same call `load_reporting` makes, so the two cannot disagree.
        let expected = std::fs::read_to_string(&path)
            .expect_err("reading a directory as a file must fail on every platform")
            .to_string();

        let loaded = load_reporting("mine", Some(&dir));
        let msg = loaded
            .file
            .rejection()
            .expect("an unreadable theme file must be rejected, not swallowed");
        assert!(msg.contains("mine.toml"), "must name the file: {msg}");
        assert!(
            msg.contains(&expected),
            "must carry the io error this platform reports ({expected:?}), so the \
             user learns why it could not be read: {msg}"
        );
        assert_eq!(loaded.theme.name, DEFAULT_THEME, "falls back, as before");
    }

    /// #737: theme files moved from the `toml` crate onto `toml_edit`. The
    /// overlay read from a file using every shape a role or palette entry
    /// takes must be the one the old parser produced, down to the order and
    /// spelling of the dropped-value notes (`toml::Table` iterated sorted).
    #[test]
    fn a_theme_file_parses_to_the_same_overlay_on_one_parser() {
        let src = r##"
name = "mine"
extends = "nord"  # trailing comment

[palette]
zz = "#gggggg"
danger = "#ff0000"
aa = 5
mm = 'lit'
ff = 1.0

[roles]
tag = { fg = "danger", underline = true, }
priority.H = { fg = "#123456", bold = true }
urgency.ramp = ["#000000", 7, "#ffffff"]

[roles.status]
done = { dim = true }
note = "not a style"

[roles.header]
fg = "#abcdef"
bold = false
"##;
        let user = parse_user_theme(src).expect("parse");
        assert_eq!(user.name.as_deref(), Some("mine"));
        assert_eq!(user.extends.as_deref(), Some("nord"));
        assert_eq!(
            user.palette.into_iter().collect::<Vec<_>>(),
            vec![("danger".to_string(), Rgb::new(0xff, 0, 0))]
        );
        assert_eq!(
            user.dropped,
            vec![
                "palette.aa = 5 is not #rrggbb; ignored",
                "palette.ff = 1.0 is not #rrggbb; ignored",
                "palette.mm = \"lit\" is not #rrggbb; ignored",
                "palette.zz = \"#gggggg\" is not #rrggbb; ignored",
            ]
        );
        assert_eq!(
            format!("{:?}", user.roles),
            "{\"header\": StyleSpec { fg: Some(\"#abcdef\"), bg: None, bold: Some(false), \
             dim: None, underline: None }, \"priority.H\": StyleSpec { fg: Some(\"#123456\"), \
             bg: None, bold: Some(true), dim: None, underline: None }, \"status.done\": \
             StyleSpec { fg: None, bg: None, bold: None, dim: Some(true), underline: None }, \
             \"tag\": StyleSpec { fg: Some(\"danger\"), bg: None, bold: None, dim: None, \
             underline: Some(true) }}"
        );
        assert_eq!(
            user.ramp,
            Some(vec!["#000000".to_string(), "#ffffff".to_string()])
        );
        let err = parse_user_theme("[palette\n").unwrap_err();
        assert_eq!(
            err,
            "invalid theme TOML: TOML parse error at line 1, column 9\n  |\n1 | [palette\n  \
             |         ^\nunclosed table, expected `]`\n"
        );
    }

    #[test]
    fn malformed_toml_is_rejected_with_line_and_column() {
        let dir = scratch_themes_dir("malformed");
        write_theme(&dir, "mine", "[palette\ndanger = \"#ff0000\"\n");
        let loaded = load_reporting("mine", Some(&dir));
        let msg = loaded
            .file
            .rejection()
            .expect("invalid TOML must be rejected, not swallowed");
        assert!(msg.contains("mine.toml"), "must name the file: {msg}");
        assert!(
            msg.contains("invalid theme TOML"),
            "must carry the parser's own complaint: {msg}"
        );
        // parse_user_theme already formats the position; it was being dropped at
        // the `if let Ok`. Line 1 is where the unclosed bracket is.
        assert!(
            msg.contains("line 1"),
            "must carry the position the parser knows: {msg}"
        );
    }

    #[test]
    fn unknown_extends_is_reported_but_the_file_still_applies() {
        let dir = scratch_themes_dir("extends");
        write_theme(
            &dir,
            "mine",
            "extends = \"nosuchbase\"\n[roles]\ntag = { fg = \"#123456\" }\n",
        );
        let loaded = load_reporting("mine", Some(&dir));
        assert!(
            loaded.file.rejection().is_none(),
            "the user's own overrides still applied, so this is not a rejection"
        );
        let msgs = loaded.file.messages();
        assert_eq!(msgs.len(), 1, "one complaint, about extends: {msgs:?}");
        assert!(msgs[0].contains("nosuchbase"), "names the value: {msgs:?}");
        // `builtin()` knows built-ins ONLY, so `extends = "myothertheme"` naming
        // another user file is dropped too — the message has to say so.
        assert!(
            msgs[0].contains("built-in"),
            "must say the base has to be a built-in: {msgs:?}"
        );
        assert_eq!(
            loaded.theme.role("tag").fg,
            Some(Rgb::new(0x12, 0x34, 0x56)),
            "the rest of the file is still the user's"
        );
    }

    #[test]
    fn unparsable_palette_hex_is_reported() {
        // Parse-clean file, color simply never applies: the quietest case of all.
        let dir = scratch_themes_dir("badhex");
        write_theme(
            &dir,
            "mine",
            "extends = \"nord\"\n[palette]\ndanger = \"#gggggg\"\n",
        );
        let msgs = load_reporting("mine", Some(&dir)).file.messages().to_vec();
        assert_eq!(msgs.len(), 1, "expected one complaint: {msgs:?}");
        assert!(msgs[0].contains("danger"), "names the anchor: {msgs:?}");
        assert!(msgs[0].contains("#gggggg"), "names the value: {msgs:?}");
    }

    #[test]
    fn unparsable_ramp_entry_is_reported() {
        let dir = scratch_themes_dir("badramp");
        write_theme(
            &dir,
            "mine",
            "extends = \"nord\"\n[roles]\nurgency.ramp = [\"#000000\", \"nope\"]\n",
        );
        let msgs = load_reporting("mine", Some(&dir)).file.messages().to_vec();
        assert_eq!(msgs.len(), 1, "expected one complaint: {msgs:?}");
        assert!(msgs[0].contains("ramp"), "names the role: {msgs:?}");
        assert!(msgs[0].contains("nope"), "names the value: {msgs:?}");
    }

    #[test]
    fn role_fg_naming_nothing_is_reported() {
        // `merge` resolves an unknown fg to None, which does not fall back to the
        // base color — it strips it. Worse than ignored, and equally silent.
        let dir = scratch_themes_dir("badrole");
        write_theme(
            &dir,
            "mine",
            "extends = \"nord\"\n[roles]\nheader = { fg = \"dangre\" }\n",
        );
        let loaded = load_reporting("mine", Some(&dir));
        let msgs = loaded.file.messages();
        assert_eq!(msgs.len(), 1, "expected one complaint: {msgs:?}");
        assert!(msgs[0].contains("header"), "names the role: {msgs:?}");
        assert!(msgs[0].contains("dangre"), "names the typo: {msgs:?}");
        assert_eq!(loaded.theme.role("header").fg, None, "color really is gone");
    }

    #[test]
    fn a_good_user_file_reports_nothing() {
        // The guard on every message above: none of them may fire on a file that
        // is simply correct, or the render path warns on every run forever.
        let dir = scratch_themes_dir("clean");
        write_theme(
            &dir,
            "mine",
            r##"
name    = "mine"
extends = "gruvbox"

[palette]
danger = "#ff0000"

[roles]
tag          = { fg = "#123456" }
priority.H   = { fg = "danger", bold = true }
urgency.ramp = ["#000000", "#ffffff"]
"##,
        );
        let loaded = load_reporting("mine", Some(&dir));
        assert_eq!(loaded.file, FileOutcome::Merged(Vec::new()));
        assert_eq!(loaded.theme.name, "mine");
    }

    #[test]
    fn load_is_load_reporting_without_the_diagnostic() {
        // The 8 existing call sites keep the old signature; only the two that can
        // print anything need the richer one.
        let dir = scratch_themes_dir("delegates");
        write_theme(
            &dir,
            "mine",
            "extends = \"nord\"\n[roles]\ntag = { fg = \"#123456\" }\n",
        );
        assert_eq!(
            load("mine", Some(&dir)).role("tag").fg,
            load_reporting("mine", Some(&dir)).theme.role("tag").fg
        );
    }

    // ---- painted themes: slate, slate-light (D301) ---------------------------

    /// WCAG 2 contrast ratio: the one the HTML report already clears its
    /// palette with.
    fn contrast(a: Rgb, b: Rgb) -> f64 {
        crate::html::contrast_ratio(a, b)
    }

    fn hex(s: &str) -> Rgb {
        Rgb::parse_hex(s).unwrap()
    }

    /// Roles that draw a line or a frame, not words: WCAG's non-text floor
    /// (3:1) applies to them, not the 4.5:1 text floor.
    const GRAPHIC_ROLES: [&str; 2] = ["card.frame", "chart.ideal"];

    /// The contrast floor a role is held to: WCAG's for non-text where it
    /// draws a line or fills a cell, the one for text everywhere else.
    fn floor(role: &str) -> f64 {
        if GRAPHIC_ROLES.contains(&role) || HEAT_ROLES.contains(&role) {
            3.0
        } else {
            4.5
        }
    }

    #[test]
    fn the_contrast_ratio_matches_the_wcag_reference_values() {
        assert!((contrast(hex("#000000"), hex("#ffffff")) - 21.0).abs() < 1e-9);
        assert!((contrast(hex("#777777"), hex("#ffffff")) - 4.48).abs() < 0.01);
        assert_eq!(contrast(hex("#123456"), hex("#123456")), 1.0);
    }

    /// The owner's ruling of 2026-12-20: slate/mint is the default, and the
    /// old default stays selectable by name.
    #[test]
    fn slate_is_the_default_and_nord_stays_selectable() {
        assert_eq!(DEFAULT_THEME, "slate");
        assert_eq!(resolve_name(None, None, None), "slate");
        assert_eq!(default_theme().name, "slate");
        for name in [
            "slate",
            "slate-light",
            "nord",
            "gruvbox",
            "dracula",
            "solarized",
            "mono",
        ] {
            assert!(BUILTINS.contains(&name), "{name} is not a built-in");
            assert_eq!(builtin(name).unwrap().name, name);
        }
    }

    /// Task #64's acceptance, hex for hex: the palette of the approved
    /// terminal study (docs/maintainers/terminal-style.md, "Dark slate and
    /// mint").
    #[test]
    fn slate_is_the_approved_slate_and_mint_palette() {
        let t = builtin("slate").unwrap();
        let pair = |role: &str| {
            let s = t.role(role);
            (s.fg.map(|c| c.hex()), s.bg.map(|c| c.hex()))
        };
        let both = |fg: &str, bg: &str| (Some(fg.to_string()), Some(bg.to_string()));
        assert_eq!(pair("surface.canvas"), both("#ebeff0", "#101b22"));
        assert_eq!(pair("surface.selected"), both("#0c2424", "#9ce7d4"));
        assert!(t.role("surface.selected").bold, "the selected band is bold");
        assert_eq!(pair("surface.context"), both("#c1e8e3", "#1a353d"));
        assert_eq!(pair("surface.keys"), both("#d8e2e7", "#1d2c37"));
        // A key is read on the strip's ground and carries none of its own,
        // so a file that moves the strip moves the keys with it.
        assert_eq!(pair("surface.key"), (Some("#80e3ce".to_string()), None));
        assert!(t.role("surface.key").bold, "keys in the strip are bold");
        let fg = |role: &str| t.role(role).fg.map(|c| c.hex());
        let some = |h: &str| Some(h.to_string());
        assert_eq!(fg("muted"), some("#a7bac5"));
        for role in ["accent", "header", "timer.active"] {
            assert_eq!(fg(role), some("#80e3ce"), "{role}");
        }
        for role in ["overdue", "danger", "priority.H"] {
            assert_eq!(fg(role), some("#ffb49a"), "{role}");
        }
        for role in ["warn", "priority.M"] {
            assert_eq!(fg(role), some("#f4cf82"), "{role}");
        }
        // Dimming is a colour the terminal picks, so it would undo the
        // measured contrast: a painted theme dims nothing.
        for role in t.role_names() {
            assert!(!t.role(&role).dim, "slate dims {role}");
        }
    }

    /// The background a role's words land on: its own, the strip's for a
    /// key, or the canvas.
    fn ground(t: &Theme, role: &str) -> Option<Rgb> {
        let strip = (role == "surface.key").then(|| t.role("surface.keys").bg);
        t.role(role)
            .bg
            .or(strip.flatten())
            .or(t.role("surface.canvas").bg)
    }

    /// Every text token of every built-in that paints its own background
    /// reads at 4.5:1 or better on the background it is drawn on, and every
    /// line or frame at 3:1 (WCAG 2 AA). A built-in that paints no background
    /// draws on the reader's own terminal colours, which no test can know;
    /// `the_legacy_builtins_paint_no_surface` pins that those paint nothing.
    #[test]
    fn every_painted_builtin_reads_at_4_5_to_1() {
        let mut painted = 0;
        for name in BUILTINS {
            let t = builtin(name).unwrap();
            if t.role("surface.canvas").bg.is_none() {
                continue;
            }
            painted += 1;
            for role in SURFACE_ROLES {
                assert!(
                    t.role(role).fg.is_some(),
                    "{name} {role} has no text colour"
                );
            }
            let body = t.role("surface.canvas").fg.unwrap();
            for role in t.role_names() {
                // A role with no colour of its own is read in the canvas's.
                let fg = t.role(&role).fg.unwrap_or(body);
                let bg = ground(&t, &role).expect("a painted theme grounds every role");
                let floor = floor(&role);
                let got = contrast(fg, bg);
                assert!(
                    got >= floor,
                    "{name} {role}: {} on {} is {got:.2}:1, under {floor}:1",
                    fg.hex(),
                    bg.hex()
                );
            }
            let canvas = t.role("surface.canvas").bg.unwrap();
            for c in t.ramp() {
                let got = contrast(*c, canvas);
                assert!(got >= 4.5, "{name} ramp {}: {got:.2}:1", c.hex());
            }
        }
        assert_eq!(painted, 2, "slate and slate-light paint their background");
    }

    /// The colours a role's words and their ground become on a 256- or
    /// 16-colour terminal: the reference colours of the indices sent. A role
    /// with no colour of its own is read in the canvas's.
    fn shown(t: &Theme, role: &str, depth: ColorDepth) -> (Rgb, Rgb) {
        let canvas = t.role("surface.canvas");
        let s = t.role(role);
        let fg = s
            .fg_index(depth)
            .or(canvas.fg_index(depth))
            .unwrap_or_else(|| panic!("{} {role} has no colour at {depth:?}", t.name));
        let ground = s
            .ground_index(depth)
            .unwrap_or_else(|| panic!("{} {role} has no ground at {depth:?}", t.name));
        (Rgb::reference(fg), Rgb::reference(ground))
    }

    /// A painted theme keeps its contrast where the terminal has only 256 or
    /// 16 colours: each pair is judged as the indices the terminal is sent,
    /// read in the reference xterm colours, and a foreground whose nearest
    /// index falls under the floor takes the nearest one that clears it.
    /// Under the plain nearest-colour mapping slate-light's keys read at
    /// 3.18:1 and its muted words at 4.00:1 on 16 colours.
    #[test]
    fn every_painted_builtin_reads_at_4_5_to_1_at_256_and_16_colours() {
        for name in ["slate", "slate-light"] {
            let t = builtin(name).unwrap();
            for depth in [ColorDepth::Ansi256, ColorDepth::Ansi16] {
                // The heatmap's steps are not nudged and have a test of their
                // own, `the_heatmaps_steps_are_told_apart_in_every_builtin`.
                let heat = |role: &String| HEAT_ROLES.contains(&role.as_str());
                for role in t.role_names().into_iter().filter(|r| !heat(r)) {
                    let floor = floor(&role);
                    let (fg, bg) = shown(&t, &role, depth);
                    let got = contrast(fg, bg);
                    assert!(
                        got >= floor,
                        "{name} {role} at {depth:?}: {} on {} is {got:.2}:1",
                        fg.hex(),
                        bg.hex()
                    );
                    // xterm draws a bold colour 0-7 as its bright twin
                    // (boldColors), so a pair that keeps its bold there is
                    // judged in both.
                    let s = t.role(&role);
                    if let Some(i) = s.fg_index(depth).filter(|&i| i < 8) {
                        if depth == ColorDepth::Ansi16 && s.bold_at(depth) {
                            let got = contrast(Rgb::reference(i + 8), bg);
                            assert!(
                                got >= floor,
                                "{name} {role} bold at 16: bright {} on {} is {got:.2}:1",
                                i + 8,
                                bg.hex()
                            );
                        }
                    }
                }
                let (_, canvas) = shown(&t, "surface.canvas", depth);
                for x in [0.0, 0.5, 1.0] {
                    let i = t.ramp_style(x).fg_index(depth).unwrap();
                    let got = contrast(Rgb::reference(i), canvas);
                    assert!(got >= 4.5, "{name} ramp {x} at {depth:?}: {got:.2}:1");
                }
            }
        }
    }

    /// Slate's band at 16 colours is black words on xterm's light grey, and
    /// bold black is drawn as dark grey there (3.18:1), so the band drops its
    /// bold at that depth and the row's marker carries the selection; the
    /// words stay black. At truecolor and 256 colours it stays bold.
    #[test]
    fn a_bold_that_would_brighten_under_the_floor_is_dropped_at_16_colours() {
        let t = builtin("slate").unwrap();
        let band = t.role("surface.selected");
        assert!(band.bold_at(ColorDepth::Truecolor) && band.bold_at(ColorDepth::Ansi256));
        assert!(!band.bold_at(ColorDepth::Ansi16));
        assert_eq!(band.fg_index(ColorDepth::Ansi16), Some(0));
        let c16 = Caps {
            depth: ColorDepth::Ansi16,
            ansi: true,
            unicode: true,
        };
        assert_eq!(band.paint("x", &c16), "\x1b[30;47mx\x1b[0m");
        assert!(
            t.role("overdue").bold_at(ColorDepth::Ansi16),
            "overdue keeps its bold"
        );
    }

    /// A theme that paints no ground keeps the plain nearest-colour mapping:
    /// it has no ground to judge a pair on, and nord's bytes stay nord's.
    #[test]
    fn a_legacy_theme_quantises_to_the_nearest_colour() {
        let t = builtin("nord").unwrap();
        for role in t.role_names() {
            let Some(fg) = t.role(&role).fg else { continue };
            assert_eq!(
                t.role(&role).fg_index(ColorDepth::Ansi16),
                Some(fg.to_ansi16())
            );
            assert_eq!(
                t.role(&role).fg_index(ColorDepth::Ansi256),
                Some(fg.to_xterm256())
            );
        }
    }

    /// The key strip of a theme that paints no ground is `accent` keys over
    /// `muted` words, read after a user file is merged: a file that recolours
    /// `accent` or `muted` recolours the strip, as it did before the strip
    /// had roles of its own. A strip role the file names itself wins.
    #[test]
    fn a_legacy_themes_key_strip_follows_a_users_accent_and_muted() {
        let nord = builtin("nord").unwrap();
        let with = |roles: &str| {
            let src = format!("extends = \"nord\"\n[roles]\n{roles}");
            merge(&nord, &parse_user_theme(&src).unwrap())
        };
        let t = with("accent = { fg = \"#123456\" }\nmuted = { fg = \"#654321\" }\n");
        assert_eq!(t.role("surface.key"), t.role("accent"));
        assert_eq!(t.role("surface.key").fg, Some(hex("#123456")));
        assert_eq!(t.role("surface.keys").fg, Some(hex("#654321")));
        assert!(t.role_names().contains(&"surface.key".to_string()));

        let t = with("accent = { fg = \"#123456\" }\nsurface.key = { fg = \"#111111\" }\n");
        assert_eq!(t.role("surface.key").fg, Some(hex("#111111")));
        assert_eq!(t.role("surface.key").bold, nord.role("accent").bold);
        assert_eq!(t.role("accent").fg, Some(hex("#123456")));
    }

    /// A dark terminal profile, for the built-ins that paint no ground of
    /// their own: the background Windows Terminal showed in task #153's
    /// captures. Campbell's own black is darker, so it reads better still.
    const DARK_PROFILE: &str = "#141414";

    /// What a terminal shows for a role's words: its colour at `depth`, or
    /// `plain` for a role without one, and half of it when the role is
    /// faint, which is how Windows Terminal draws SGR 2.
    fn displayed(s: &Style, depth: ColorDepth, plain: Rgb) -> Rgb {
        let c = match depth {
            ColorDepth::Truecolor => s.fg,
            _ => s.fg_index(depth).map(Rgb::reference),
        }
        .unwrap_or(plain);
        if s.dim {
            Rgb::new(c.r / 2, c.g / 2, c.b / 2)
        } else {
            c
        }
    }

    /// Task #153: every word of every built-in reads at 4.5:1 as the
    /// terminal shows it, faint included. nord's IDs, dates and key hints
    /// were 1.3:1 on a dark profile, solarized's 1.5:1, because faint was
    /// laid over a grey the theme had already picked. A theme that paints no
    /// ground is judged on a dark profile, and its secondary words on its own
    /// upstream background too, where a reader who picked it is likely to be.
    #[test]
    fn every_builtins_words_read_as_the_terminal_shows_them() {
        for name in BUILTINS {
            let t = builtin(name).unwrap();
            let canvas = t.role("surface.canvas");
            let painted = canvas.bg.is_some();
            // Campbell's text colour, where the theme names none.
            let plain = canvas.fg.unwrap_or(hex("#cccccc"));
            for depth in [ColorDepth::Truecolor, ColorDepth::Ansi256] {
                let reads = |what: &str, s: &Style, on: Rgb| {
                    let c = displayed(s, depth, plain);
                    let got = contrast(c, on);
                    assert!(
                        got >= 4.5,
                        "{name} {what} at {depth:?}: {} on {} is {got:.2}:1",
                        c.hex(),
                        on.hex()
                    );
                };
                let on = |role: &str| match ground(&t, role).filter(|_| painted) {
                    Some(g) if depth == ColorDepth::Truecolor => g,
                    Some(g) => Rgb::reference(g.to_xterm256()),
                    None => hex(DARK_PROFILE),
                };
                for role in t.role_names() {
                    if floor(&role) == 4.5 {
                        reads(&role, &t.role(&role), on(&role));
                    }
                }
                for x in [0.0, 0.5, 1.0] {
                    reads("ramp", &t.ramp_style(x), on("surface.canvas"));
                }
                if !painted {
                    let own = t.palette_color("bg").unwrap();
                    reads("muted on its own ground", &t.role("muted"), own);
                }
            }
        }
    }

    /// The activity heatmap's steps (D318) clear the floor of a line, 3:1, on
    /// every ground they can land on, and each is clearly stronger than the
    /// one before it: by 1.4 times at truecolor, and by 1.2 where 256 colours
    /// round them. Where a depth or a theme cannot keep them
    /// apart, `heat` says so and the panel draws a glyph per step instead.
    /// A ramp is only a ramp on the ground it is painted on: a file that
    /// changes the canvas and nothing else can put a step in the canvas's own
    /// colour, and the glyphs take over.
    #[test]
    fn a_step_the_canvas_swallows_turns_the_ramp_into_glyphs() {
        let on = |canvas: &str| {
            let file =
                format!("extends = \"slate\"\n[roles]\nsurface.canvas = {{ bg = \"{canvas}\" }}\n");
            merge(
                &builtin("slate").unwrap(),
                &parse_user_theme(&file).unwrap(),
            )
            .heat(ColorDepth::Truecolor)
        };
        assert!(on("#101b22").is_some(), "slate's own canvas");
        assert!(on("#077665").is_none(), "heat.1's own colour");
        assert!(on("#5cbfab").is_none(), "a step in the middle");
    }

    #[test]
    fn the_heatmaps_steps_are_told_apart_in_every_builtin() {
        for name in BUILTINS {
            let t = builtin(name).unwrap();
            for depth in [ColorDepth::Ansi16, ColorDepth::None] {
                assert!(t.heat(depth).is_none(), "{name} at {depth:?}");
            }
            if name == "mono" {
                assert!(t.heat(ColorDepth::Truecolor).is_none());
                continue;
            }
            let own = t.palette_color("bg").unwrap();
            let mut grounds = vec![t.role("surface.canvas").bg.unwrap_or(own)];
            if t.role("surface.canvas").bg.is_none() {
                grounds.push(hex(DARK_PROFILE));
            }
            for (depth, apart) in [(ColorDepth::Truecolor, 1.4), (ColorDepth::Ansi256, 1.2)] {
                let steps = match t.heat(depth) {
                    Some(steps) => steps,
                    // Rounded onto a neighbour: the glyphs take over.
                    None if depth == ColorDepth::Ansi256 => continue,
                    None => panic!("{name} has no ramp at {depth:?}"),
                };
                for on in &grounds {
                    let mut last = 0.0;
                    for (i, s) in steps.iter().enumerate() {
                        let c = displayed(s, depth, hex("#cccccc"));
                        let got = contrast(c, *on);
                        assert!(
                            got >= 3.0 && got >= last * apart,
                            "{name} heat.{} at {depth:?}: {} on {} is {got:.2}:1 after {last:.2}:1",
                            i + 1,
                            c.hex(),
                            on.hex()
                        );
                        last = got;
                    }
                }
            }
        }
    }

    /// A chart takes the colour of the thing it draws until a file names its
    /// own role, and a file that makes two heat steps one loses the ramp, not
    /// the difference between the steps.
    #[test]
    fn a_theme_file_moves_the_charts_through_the_roles_they_follow() {
        let load = |src: &str| merge(&builtin("slate").unwrap(), &parse_user_theme(src).unwrap());
        let t = load("extends = \"slate\"\n[roles]\nproject = { fg = \"#ffffff\" }\n");
        assert_eq!(t.role("chart.open").fg, Some(hex("#ffffff")));
        let t = load(
            "extends = \"slate\"\n[roles]\nproject = { fg = \"#ffffff\" }\n\
             chart.open = { fg = \"#eeeeee\" }\nheat.1 = { fg = \"#89ecd6\" }\n",
        );
        assert_eq!(t.role("chart.open").fg, Some(hex("#eeeeee")));
        assert!(t.heat(ColorDepth::Truecolor).is_none());
    }

    #[test]
    fn braille_is_drawn_everywhere_but_where_it_is_known_to_be_missing() {
        assert!(!braille_for("linux", false, false), "the Linux console");
        assert!(!braille_for("", true, false), "a bare Windows console");
        assert!(braille_for("", true, true), "Windows Terminal");
        assert!(braille_for("xterm-256color", true, false));
        assert!(braille_for("xterm-256color", false, false));
    }

    /// Faint is a colour the terminal picks, so it is never laid over one the
    /// theme picked. Only `mono`, which picks none, dims, and only the lines
    /// of a frame or a chart (task #153).
    #[test]
    fn nothing_with_a_colour_or_words_is_faint() {
        for name in BUILTINS {
            let t = builtin(name).unwrap();
            for role in t.role_names() {
                let line = name == "mono" && GRAPHIC_ROLES.contains(&role.as_str());
                assert_eq!(t.role(&role).dim, line, "{name} {role}");
            }
        }
    }

    /// Task #34: the light theme reads on a plain white terminal too, not only
    /// on its own off-white canvas, so a printed table, which paints no
    /// canvas, still gets 4.5:1.
    #[test]
    fn slate_light_reads_on_white() {
        let t = builtin("slate-light").unwrap();
        let white = hex("#ffffff");
        for role in t.role_names() {
            let s = t.role(&role);
            let Some(fg) = s.fg else { continue };
            if s.bg.is_some() || GRAPHIC_ROLES.contains(&role.as_str()) {
                continue;
            }
            let got = contrast(fg, white);
            assert!(
                got >= floor(&role),
                "slate-light {role}: {} on white is {got:.2}:1",
                fg.hex()
            );
        }
        for c in t.ramp() {
            assert!(contrast(*c, white) >= 4.5, "ramp {}", c.hex());
        }
    }

    /// The old built-ins draw exactly as before: no surface is painted, the
    /// selected row keeps only its marker, and the key strip is `accent` keys
    /// over `muted` words.
    #[test]
    fn the_legacy_builtins_paint_no_surface() {
        for name in ["nord", "gruvbox", "dracula", "solarized", "mono"] {
            let t = builtin(name).unwrap();
            for role in t.role_names() {
                assert_eq!(t.role(&role).bg, None, "{name} {role} paints a background");
            }
            assert_eq!(t.role("surface.canvas"), Style::default(), "{name}");
            assert_eq!(t.role("surface.selected"), Style::default(), "{name}");
            assert_eq!(t.role("surface.context"), Style::default(), "{name}");
            assert_eq!(t.role("surface.key"), t.role("accent"), "{name}");
            assert_eq!(t.role("surface.keys"), t.role("muted"), "{name}");
        }
    }

    /// A theme file written before slate, with no `extends`, inherited nord,
    /// and still does: the default moving must not repaint a file its owner
    /// tuned against nord.
    #[test]
    fn a_user_file_without_extends_still_extends_nord() {
        let dir = scratch_themes_dir("implicit-base");
        write_theme(&dir, "mine", "[roles]\ntag = { fg = \"#123456\" }\n");
        let t = load("mine", Some(&dir));
        let nord = builtin("nord").unwrap();
        assert_eq!(t.role("tag").fg, Some(hex("#123456")));
        assert_eq!(t.role("header"), nord.role("header"));
        assert_eq!(t.role("surface.canvas"), Style::default());
    }

    /// A user file can set a role's background, by hex or by palette anchor,
    /// and a bg-only override keeps the base role's foreground.
    #[test]
    fn a_user_role_can_set_a_background() {
        let src = r##"
extends = "slate"
[palette]
band = "#336699"
[roles]
surface.selected = { bg = "band" }
surface.keys = { fg = "#ffffff", bg = "#000000" }
"##;
        let user = parse_user_theme(src).unwrap();
        let base = builtin("slate").unwrap();
        let t = merge(&base, &user);
        assert_eq!(t.role("surface.selected").bg, Some(hex("#336699")));
        assert_eq!(
            t.role("surface.selected").fg,
            base.role("surface.selected").fg
        );
        assert!(t.role("surface.selected").bold);
        assert_eq!(t.role("surface.keys").bg, Some(hex("#000000")));
        assert_eq!(t.role("surface.keys").fg, Some(hex("#ffffff")));
    }

    #[test]
    fn a_role_bg_naming_nothing_is_reported() {
        let dir = scratch_themes_dir("bad-bg");
        write_theme(
            &dir,
            "mine",
            "extends = \"slate\"\n[roles]\nsurface.keys = { bg = \"nope\" }\n",
        );
        let got = load_reporting("mine", Some(&dir));
        let FileOutcome::Merged(notes) = got.file else {
            panic!("{:?}", got.file)
        };
        assert!(
            notes.iter().any(|n| n.contains("surface.keys bg \"nope\"")),
            "{notes:?}"
        );
    }

    /// `paint` draws the background too, and a pair that the terminal's
    /// palette folds into one colour drops both colours and keeps the words
    /// readable in the terminal's own colours, bold.
    #[test]
    fn paint_draws_the_background_and_drops_a_pair_that_collapses() {
        let s = Style {
            fg: Some(hex("#0c2424")),
            bg: Some(hex("#9ce7d4")),
            ..Default::default()
        };
        let tc = Caps {
            depth: ColorDepth::Truecolor,
            ansi: true,
            unicode: true,
        };
        assert_eq!(
            s.paint("x", &tc),
            "\x1b[38;2;12;36;36;48;2;156;231;212mx\x1b[0m"
        );
        // Two greys one step apart are one black on a 16-colour terminal, so
        // the words take the nearest colour that reads on it (D301).
        let close = Style {
            fg: Some(hex("#101010")),
            bg: Some(hex("#141414")),
            ..Default::default()
        };
        let c16 = Caps {
            depth: ColorDepth::Ansi16,
            ..tc
        };
        assert!(!close.collapses(ColorDepth::Ansi16));
        assert_eq!(close.paint("x", &c16), "\x1b[90;40mx\x1b[0m");
        // Words set to their own ground are one colour at any depth: drawn in
        // the terminal's own colours, bold.
        let same = Style {
            fg: Some(hex("#141414")),
            ..close
        };
        assert!(same.collapses(ColorDepth::Truecolor));
        assert_eq!(same.paint("x", &tc), "\x1b[1;39;49mx\x1b[0m");
        let none = Caps {
            depth: ColorDepth::None,
            ..tc
        };
        assert_eq!(s.paint("x", &none), "x");
    }

    /// Task #153: on slate the dashboard's signals were one grey. Projects,
    /// tags, priority and the quiet urgency band all read `#a7bac5`, so only
    /// the selection band and the odd warning had any colour at all. Each
    /// signal a row carries has a hue of its own now, apart from the body
    /// text, from the muted grey and from each other, at truecolor and at
    /// 256 colours.
    #[test]
    fn a_painted_themes_signals_each_have_a_hue_of_their_own() {
        for name in ["slate", "slate-light"] {
            let t = builtin(name).unwrap();
            let signals = [
                "project",
                "tag",
                "accent",
                "priority.H",
                "priority.M",
                "muted",
            ];
            let body = t.role("surface.canvas").fg.unwrap();
            for depth in [ColorDepth::Truecolor, ColorDepth::Ansi256] {
                let at = |role: &str| {
                    let s = t.role(role);
                    match depth {
                        ColorDepth::Truecolor => s.fg.map(|c| (c.r, c.g, c.b)),
                        _ => s.fg_index(depth).map(|i| (i, 0, 0)),
                    }
                    .unwrap_or_else(|| panic!("{name} {role} has no colour"))
                };
                for (i, a) in signals.iter().enumerate() {
                    for b in &signals[i + 1..] {
                        assert_ne!(at(a), at(b), "{name} {a} and {b} at {depth:?}");
                    }
                }
                if depth == ColorDepth::Truecolor {
                    for role in signals {
                        assert_ne!(t.role(role).fg, Some(body), "{name} {role}");
                    }
                }
            }
        }
    }

    /// The selected task's context line keeps its signals' colours on its
    /// band (task #153) where it used to take the band's one grey: each
    /// role, read on `surface.context`, clears 4.5:1 at every depth, judged
    /// as the colours or indices the terminal is sent.
    #[test]
    fn a_role_read_on_the_context_band_keeps_4_5_to_1() {
        for name in ["slate", "slate-light"] {
            let t = builtin(name).unwrap();
            let band = t.role("surface.context").bg.unwrap();
            let mut roles: Vec<Style> =
                ["priority.H", "priority.M", "priority.L", "tag", "project"]
                    .iter()
                    .map(|r| t.role_on(r, "surface.context"))
                    .collect();
            roles.extend([0.0, 0.5, 1.0].map(|x| t.ramp_on(x, "surface.context")));
            for s in roles {
                let fg = s.fg.unwrap();
                assert_eq!(s.bg, Some(band), "{name}: read on the band");
                let got = contrast(fg, band);
                assert!(got >= 4.5, "{name} {} on the band: {got:.2}:1", fg.hex());
                for depth in [ColorDepth::Ansi256, ColorDepth::Ansi16] {
                    let i = s.fg_index(depth).unwrap();
                    let g = s.ground_index(depth).unwrap();
                    let got = index_contrast(i, g);
                    assert!(got >= 4.5, "{name} {} at {depth:?}: {got:.2}:1", fg.hex());
                }
            }
        }
    }

    /// A theme that paints no band reads its roles as they are, and a file
    /// that puts a role's colour too close to the band gets the band's own
    /// words instead of an unreadable signal.
    #[test]
    fn a_role_on_a_band_that_would_not_read_takes_the_bands_words() {
        let nord = builtin("nord").unwrap();
        assert_eq!(nord.role_on("tag", "surface.context"), nord.role("tag"));
        let src = "extends = \"slate\"\n[roles]\ntag = { fg = \"#1b363e\" }\n";
        let t = merge(&builtin("slate").unwrap(), &parse_user_theme(src).unwrap());
        let band = t.role("surface.context");
        let got = t.role_on("tag", "surface.context");
        assert_eq!((got.fg, got.bg), (band.fg, band.bg));
    }

    /// Task #64: overdue, blocked and running stay three colours, none of
    /// them the canvas's, at 256 colours. At 16 the shared quantiser folds
    /// slate's coral and amber into one white, so there the words and the
    /// rail glyphs carry the state (D117) and `overdue` keeps its bold, as
    /// under `NO_COLOR`; none of the three may land on the canvas colour.
    #[test]
    fn a_painted_themes_states_stay_apart_at_256_and_16_colours() {
        for name in ["slate", "slate-light"] {
            let t = builtin(name).unwrap();
            let fg = |role: &str| t.role(role).fg.unwrap();
            let canvas = t.role("surface.canvas").bg.unwrap();
            for depth in [ColorDepth::Ansi256, ColorDepth::Ansi16] {
                let at = |c: Rgb| c.at_depth(depth).unwrap();
                let states = [fg("overdue"), fg("warn"), fg("timer.active")];
                for (i, a) in states.iter().enumerate() {
                    assert_ne!(
                        at(*a),
                        at(canvas),
                        "{name} state {i} on the canvas at {depth:?}"
                    );
                    if depth == ColorDepth::Ansi16 {
                        continue;
                    }
                    for b in &states[i + 1..] {
                        assert_ne!(at(*a), at(*b), "{name} {a:?} and {b:?} at {depth:?}");
                    }
                }
            }
            assert!(
                t.role("overdue").bold && !t.role("warn").bold,
                "{name}: overdue and blocked differ by weight where colour folds"
            );
        }
    }
}
