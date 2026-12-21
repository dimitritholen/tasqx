//! One role's style, and the escapes that paint it.

use crate::theme::caps::{Caps, ColorDepth};
use crate::theme::rgb::{index_contrast, Rgb, TEXT_FLOOR};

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
pub(super) struct StyleSpec {
    pub(super) fg: Option<String>,
    pub(super) bg: Option<String>,
    pub(super) bold: Option<bool>,
    pub(super) dim: Option<bool>,
    pub(super) underline: Option<bool>,
}

#[cfg(test)]
mod tests;
