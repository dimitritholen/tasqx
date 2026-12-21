use std::collections::BTreeSet;
use std::path::Path;

use super::{bytes, data_url, html, names, size};

/// The list and `docs/wiki/img` name the same pictures: a file nothing lists
/// is never shown, and is not taken again by `npm run captures` either.
#[test]
fn the_list_and_the_folder_agree() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/wiki/img");
    let on_disk: BTreeSet<String> = std::fs::read_dir(&dir)
        .expect("docs/wiki/img is readable")
        .map(|e| {
            e.expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    let listed: BTreeSet<String> = names().iter().map(|n| format!("{n}.webp")).collect();
    assert_eq!(listed, on_disk);
}

#[test]
fn every_picture_has_a_size_and_a_dark_twin_of_the_same_size() {
    for name in names().iter().filter(|n| n.ends_with("-light")) {
        let dark = name.replace("-light", "-dark");
        let (w, h) = size(bytes(name).expect("listed")).expect("a WebP header");
        assert_eq!(Some((w, h)), bytes(&dark).and_then(size), "{dark}");
        let markup = html("x.md", &format!("img/{name}.webp"), "a <shot>");
        assert!(markup.contains(&format!("width=\"{w}\" height=\"{h}\"")));
        assert!(markup.contains("alt=\"a &lt;shot&gt;\""));
        assert!(markup.contains("prefers-color-scheme: dark"));
    }
}

/// The pictures ride inside the one file of the site, compressed or not, so
/// together they stay under 100 KB: crop and quality are set in
/// `apps/tasqx-desktop/e2e/captures/captures.spec.ts`.
#[test]
fn the_pictures_together_stay_under_100_kb() {
    let total: usize = names()
        .iter()
        .filter_map(|n| bytes(n))
        .map(<[u8]>::len)
        .sum();
    assert!(total <= 100 * 1024, "{total} bytes");
}

#[test]
fn base64_pads_like_the_standard() {
    let body = |b: &[u8]| data_url(b)["data:image/webp;base64,".len()..].to_string();
    assert_eq!(body(b""), "");
    assert_eq!(body(b"f"), "Zg==");
    assert_eq!(body(b"fo"), "Zm8=");
    assert_eq!(body(b"foo"), "Zm9v");
    assert_eq!(body(b"foobar"), "Zm9vYmFy");
}

#[test]
fn a_header_that_is_not_webp_has_no_size() {
    assert_eq!(size(b"RIFF\0\0\0\0WAVEfmt "), None);
    assert_eq!(size(b"RIFF"), None);
}

#[test]
#[should_panic(expected = "cannot be shown")]
fn a_picture_not_in_the_list_stops_the_build() {
    html("x.md", "img/nothing-light.webp", "");
}

#[test]
#[should_panic(expected = "cannot be shown")]
fn the_dark_one_cannot_be_named() {
    html("x.md", "img/desktop-charts-dark.webp", "");
}
