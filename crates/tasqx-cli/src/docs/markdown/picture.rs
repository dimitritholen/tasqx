//! The pictures a page may show: captures of the desktop app, which has no
//! terminal text to show instead.
//!
//! A page writes `![what it shows](img/<name>-light.webp)`. The guide is one
//! file that asks no server for anything, so the picture is put in as a
//! `data:` address, with `<name>-dark.webp` beside it for a dark page. GitHub
//! shows the light one. `npm run captures` in `apps/tasqx-desktop` takes them
//! again, from a scratch store.

/// Generate [`bytes`] and [`names`] from one list of pictures.
macro_rules! pictures {
    ($($name:literal),* $(,)?) => {
        /// One picture by name, or `None` when there is no such file.
        fn bytes(name: &str) -> Option<&'static [u8]> {
            match name {
                $($name => Some(include_bytes!(concat!("../../../../../docs/wiki/img/", $name, ".webp"))),)*
                _ => None,
            }
        }

        /// Every picture's name, without `.webp`.
        #[cfg(test)]
        fn names() -> &'static [&'static str] {
            &[$($name),*]
        }
    };
}

pictures![
    "desktop-dashboard-light",
    "desktop-dashboard-dark",
    "desktop-charts-light",
    "desktop-charts-dark",
    "desktop-task-pane-light",
    "desktop-task-pane-dark",
];

/// The markup for `![alt](dest)` in `file`. Stops the build on a picture that
/// is not in the list, or one without its dark twin.
pub(super) fn html(file: &str, dest: &str, alt: &str) -> String {
    let light = dest
        .strip_prefix("img/")
        .and_then(|d| d.strip_suffix("-light.webp"))
        .map(|stem| format!("{stem}-light"));
    let Some(light) = light.filter(|n| bytes(n).is_some()) else {
        panic!(
            "{file}: the image `{dest}` cannot be shown. A page may show only the \
             pictures listed in docs/markdown/picture.rs, as img/<name>-light.webp"
        )
    };
    let dark = light.replace("-light", "-dark");
    let (Some(day), Some(night)) = (bytes(&light), bytes(&dark)) else {
        panic!("{file}: `{dest}` has no dark twin `img/{dark}.webp`")
    };
    let (width, height) = size(day).unwrap_or_else(|| panic!("{light}.webp is no WebP file"));
    format!(
        "<picture><source media=\"(prefers-color-scheme: dark)\" srcset=\"{}\">\
         <img src=\"{}\" alt=\"{}\" width=\"{width}\" height=\"{height}\"></picture>",
        data_url(night),
        data_url(day),
        crate::html::esc(alt)
    )
}

/// Width and height from a lossy (`VP8 `) or extended (`VP8X`) WebP header.
fn size(webp: &[u8]) -> Option<(u32, u32)> {
    if webp.get(..4)? != b"RIFF" || webp.get(8..12)? != b"WEBP" {
        return None;
    }
    let le = |at: usize, n: usize| -> Option<u32> {
        let b = webp.get(at..at + n)?;
        Some(b.iter().rev().fold(0, |acc, &x| (acc << 8) | u32::from(x)))
    };
    match webp.get(12..16)? {
        b"VP8 " => Some((le(26, 2)? & 0x3fff, le(28, 2)? & 0x3fff)),
        b"VP8X" => Some((le(24, 3)? + 1, le(27, 3)? + 1)),
        _ => None,
    }
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `bytes` as a `data:image/webp;base64,` address.
fn data_url(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(23 + bytes.len().div_ceil(3) * 4);
    out.push_str("data:image/webp;base64,");
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |acc, (i, &b)| acc | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            let shown = i <= chunk.len();
            let digit = ALPHABET[(n >> (18 - 6 * i) & 63) as usize];
            out.push(if shown { char::from(digit) } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests;
