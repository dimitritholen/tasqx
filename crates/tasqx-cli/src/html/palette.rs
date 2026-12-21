//! The theme's roles onto the page's tokens, and the WCAG contrast that moves them.

use crate::theme::{Rgb, Theme};

/// The light and dark token blocks. `accent`, `warn`, `danger` and `good`
/// (`timer.active`) come from the active theme, moved just far enough to clear
/// WCAG AA against the ground they sit on (#163); the neutrals are the page's
/// own on light and derived from the theme's `bg`/`fg`/`muted` on dark.
pub(crate) fn palette(theme: &Theme) -> String {
    let color = |name: &str, fallback: Rgb| theme.palette_color(name).unwrap_or(fallback);
    let accent = color("accent", Rgb::new(0x88, 0xc0, 0xd0));
    let warn = color("warn", Rgb::new(0xeb, 0xcb, 0x8b));
    let danger = color("danger", Rgb::new(0xbf, 0x61, 0x6a));
    let good = theme
        .role("timer.active")
        .fg
        .unwrap_or(Rgb::new(0xa3, 0xbe, 0x8c));
    let bg = color("bg", Rgb::new(0x2e, 0x34, 0x40));
    let fg = color("fg", Rgb::new(0xd8, 0xde, 0xe9));
    // The dark scheme is built on the theme's dark end. For a theme that
    // paints a light ground (`slate-light`) that is its text colour, not its
    // `bg`: built on the off-white, the "dark" page was a light one whose
    // grounds were then pushed darker under text tuned to the light one.
    let (bg, fg) = if relative_luminance(bg) > relative_luminance(fg) {
        (fg, bg)
    } else {
        (bg, fg)
    };
    let muted = color("muted", Rgb::new(0x4c, 0x56, 0x6a));
    let white = Rgb::new(0xff, 0xff, 0xff);
    let light = format!(
        "--bg:#f7f8fa;--surface:#ffffff;--sunken:#eceff3;--fg:#1a1f29;--muted:#576071;--line:#dce1e8;--line-strong:#bcc4cf;\
         --accent:{};--warn:{};--danger:{};--good:{};--on-accent:#ffffff;--shadow:#1a1f2933;color-scheme:light;",
        adjusted_for_contrast(accent, white, 4.5).hex(),
        adjusted_for_contrast(warn, white, 4.5).hex(),
        adjusted_for_contrast(danger, white, 4.5).hex(),
        adjusted_for_contrast(good, white, 4.5).hex(),
    );
    let b = bg.hex();
    let dark = format!(
        "--bg:color-mix(in srgb,{b} 82%,#000000);--surface:{b};--sunken:color-mix(in srgb,{b} 90%,#ffffff);\
         --fg:{};--muted:{};--line:color-mix(in srgb,{b} 86%,#ffffff);--line-strong:color-mix(in srgb,{b} 70%,#ffffff);\
         --accent:{};--warn:{};--danger:{};--good:{};--on-accent:{b};--shadow:#00000080;color-scheme:dark;",
        adjusted_for_contrast(fg, bg, 7.0).hex(),
        adjusted_for_contrast(muted, bg, 4.5).hex(),
        adjusted_for_contrast(accent, bg, 4.5).hex(),
        adjusted_for_contrast(warn, bg, 4.5).hex(),
        adjusted_for_contrast(danger, bg, 4.5).hex(),
        adjusted_for_contrast(good, bg, 4.5).hex(),
    );
    format!(
        ":root{{{light}}}\n\
         @media screen and (prefers-color-scheme:dark){{:root:not([data-theme=\"light\"]){{{dark}}}}}\n\
         @media screen{{:root[data-theme=\"dark\"]{{{dark}}}}}\n"
    )
}

// ---- WCAG contrast (#163) --------------------------------------------------
//
// Theme roles (`accent`/`warn`/`danger`) are colors picked for a dark
// terminal ground. The report used to hand them to the light scheme
// verbatim, so `mono`'s white accent — 21:1 against its own dark background —
// became 1:1 (invisible) on the light card, and every other built-in theme's
// `warn` landed between 1.1:1 and 3.2:1 on white, all under the 4.5:1 WCAG AA
// floor for text. These functions compute that ratio and, where it
// fails, darken the color just enough to clear it — one algorithm covering
// every current and future theme rather than a second hand-picked palette.

/// WCAG relative luminance of an sRGB color (0.0 = black, 1.0 = white).
pub(crate) fn relative_luminance(c: Rgb) -> f64 {
    let chan = |v: u8| -> f64 {
        let v = f64::from(v) / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * chan(c.r) + 0.7152 * chan(c.g) + 0.0722 * chan(c.b)
}

/// WCAG contrast ratio between two colors, order-independent, in `[1.0, 21.0]`.
pub(crate) fn contrast_ratio(a: Rgb, b: Rgb) -> f64 {
    let (la, lb) = (relative_luminance(a), relative_luminance(b));
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Move `c` toward whichever pole `bg` is not — a dark ground wants a lighter
/// colour, a light ground a darker one, so one call covers a theme whose
/// "dark" scheme is in fact light — just far enough that it clears
/// `min_contrast` against `bg`; `c` unchanged if it already does. Contrast
/// rises monotonically as a colour nears the far pole (which always clears AA),
/// so a bisection over the mix fraction finds the least mix that clears; 24
/// steps land within 1/16-million of the ratio, far tighter than an 8-bit
/// channel can represent.
fn adjusted_for_contrast(c: Rgb, bg: Rgb, min_contrast: f64) -> Rgb {
    if contrast_ratio(c, bg) >= min_contrast {
        return c;
    }
    let pole = if relative_luminance(bg) < 0.18 {
        255.0
    } else {
        0.0
    };
    let mix = |t: f64| -> Rgb {
        let ch = |v: u8| -> u8 { (f64::from(v) + (pole - f64::from(v)) * t).round() as u8 };
        Rgb::new(ch(c.r), ch(c.g), ch(c.b))
    };
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if contrast_ratio(mix(mid), bg) >= min_contrast {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    mix(hi)
}
