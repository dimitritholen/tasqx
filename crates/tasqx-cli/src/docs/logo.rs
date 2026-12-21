//! The logo and the icon, inside the file: the guide asks no host for a picture.

use std::sync::LazyLock;

#[cfg(test)]
mod tests;

const LOCKUP: &str = include_str!("../../../../docs/brand/tasqx-lockup-on-dark.svg");
const ICON: &str = include_str!("../../../../docs/brand/tasqx-icon.svg");

/// The wordmark, in the colours of the page's theme: one copy of the paths, two
/// fills from the stylesheet. The shapes are the brand file's own.
pub(super) fn lockup() -> String {
    let svg = LOCKUP
        .trim()
        .replace("fill=\"#80E3CE\"", "fill=\"var(--logo-loop)\"")
        .replace("fill=\"#EBEFF0\"", "fill=\"var(--logo-ink)\"");
    without_title(&svg)
}

/// The icon as a `data:` address for `<link rel="icon">`.
pub(super) static FAVICON: LazyLock<String> = LazyLock::new(|| {
    let mut out = String::from("data:image/svg+xml,");
    for c in without_title(ICON.trim()).chars() {
        match c {
            '"' => out.push('\''),
            '#' | '%' | '<' | '>' | '&' => out.push_str(&format!("%{:02X}", c as u32)),
            _ => out.push(c),
        }
    }
    out
});

/// The link beside it names the picture, so its own title would be read twice.
fn without_title(svg: &str) -> String {
    match (svg.find("<title>"), svg.find("</title>")) {
        (Some(from), Some(to)) => format!("{}{}", &svg[..from], &svg[to + 8..]),
        _ => svg.to_string(),
    }
}
