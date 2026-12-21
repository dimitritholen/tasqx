//! The colour type, and which of xterm's 256 or 16 stands for it.

use crate::theme::caps::ColorDepth;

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
    pub(super) fn sgr_fg(&self, depth: ColorDepth) -> Option<String> {
        match depth {
            ColorDepth::Truecolor => Some(format!("38;2;{};{};{}", self.r, self.g, self.b)),
            ColorDepth::Ansi256 => Some(format!("38;5;{}", self.to_xterm256())),
            ColorDepth::Ansi16 => Some(self.to_ansi16_fg()),
            ColorDepth::None => None,
        }
    }

    /// SGR background parameter for a given depth: [`Rgb::sgr_fg`]'s
    /// quantisation with the background codes.
    pub(super) fn sgr_bg(&self, depth: ColorDepth) -> Option<String> {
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
    pub(super) fn at_depth(self, depth: ColorDepth) -> Option<(u8, u8, u8)> {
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
pub(super) const TEXT_FLOOR: f64 = 4.5;

/// The contrast a mark that carries no words needs on its ground (D317).
pub(super) const LINE_FLOOR: f64 = 3.0;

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
pub(super) fn index_contrast(a: u8, b: u8) -> f64 {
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

#[cfg(test)]
mod tests;
