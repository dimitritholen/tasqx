//! The app icons are renders of the brand symbol, `docs/brand/tasqx-icon.svg`
//! (task 97), not the scaffold's checkmark. Each test samples a render at
//! points where the master has a known colour, so a stale, foreign or
//! mis-generated icon fails here instead of only in a screenshot.
//!
//! Regenerate every file after the master changes:
//! `npx tauri icon ../../docs/brand/tasqx-icon.svg` from `apps/tasqx-desktop`,
//! then delete the `android/` and `ios/` folders it adds (desktop only).

use std::fs;
use std::path::{Path, PathBuf};

use tasqx_scratch as _;

/// The master's palette: slate tile, mint loop, near-white tick.
const SLATE: [u8; 3] = [0x10, 0x1B, 0x22];
const MINT: [u8; 3] = [0x80, 0xE3, 0xCE];
const LIGHT: [u8; 3] = [0xEB, 0xEF, 0xF0];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Ink {
    Clear,
    Slate,
    Mint,
    Light,
}

/// Points on the master's 1024 grid and the colour the master has there,
/// each chosen so that even a 16 px render keeps a whole pixel of that colour.
const SAMPLES: [(u32, u32, Ink); 5] = [
    (4, 4, Ink::Clear),     // outside the rounded corner
    (512, 20, Ink::Slate),  // the tile's top edge
    (512, 380, Ink::Slate), // inside the loop
    (208, 512, Ink::Mint),  // the loop's left bar
    (517, 517, Ink::Light), // the tick's round head
];

fn icons_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("icons")
}

fn classify(px: [u8; 4]) -> Ink {
    if px[3] < 128 {
        return Ink::Clear;
    }
    let dist = |c: [u8; 3]| -> u32 {
        (0..3)
            .map(|i| (i32::from(px[i]) - i32::from(c[i])).unsigned_abs().pow(2))
            .sum()
    };
    [(Ink::Slate, SLATE), (Ink::Mint, MINT), (Ink::Light, LIGHT)]
        .into_iter()
        .min_by_key(|(_, c)| dist(*c))
        .map(|(ink, _)| ink)
        .unwrap()
}

/// Asserts a square RGBA render matches the master at every sample point.
fn assert_is_the_symbol(what: &str, size: u32, rgba: &[u8]) {
    assert_eq!(rgba.len(), (size * size * 4) as usize, "{what}: not RGBA");
    for (x, y, want) in SAMPLES {
        let (px, py) = (x * size / 1024, y * size / 1024);
        let i = ((py * size + px) * 4) as usize;
        let got = classify([rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]);
        assert_eq!(
            got,
            want,
            "{what} ({size} px) at master point ({x},{y}) -> pixel ({px},{py}): \
             expected {want:?}, got {got:?} {:?}; regenerate from docs/brand/tasqx-icon.svg",
            &rgba[i..i + 4]
        );
    }
}

fn decode_png(what: &str, bytes: &[u8]) -> (u32, Vec<u8>) {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder
        .read_info()
        .unwrap_or_else(|e| panic!("{what}: {e}"));
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    assert_eq!(info.width, info.height, "{what}: not square");
    assert_eq!(info.bit_depth, png::BitDepth::Eight, "{what}: not 8-bit");
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf[..info.buffer_size()].to_vec(),
        png::ColorType::GrayscaleAlpha => buf[..info.buffer_size()]
            .chunks(2)
            .flat_map(|ga| [ga[0], ga[0], ga[0], ga[1]])
            .collect(),
        other => panic!("{what}: unexpected colour type {other:?}"),
    };
    (info.width, rgba)
}

#[test]
fn every_png_icon_is_the_brand_symbol() {
    let mut seen = 0;
    for entry in fs::read_dir(icons_dir()).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "png") {
            let what = path.file_name().unwrap().to_string_lossy().into_owned();
            let (size, rgba) = decode_png(&what, &fs::read(&path).unwrap());
            assert_is_the_symbol(&what, size, &rgba);
            seen += 1;
        }
    }
    // tauri.conf.json names 32x32, 128x128 and 128x128@2x; the rest are the
    // Windows Store and the 512 px master render `tauri icon` writes.
    assert!(seen >= 3, "only {seen} PNG icons found");
}

#[test]
fn the_windows_ico_holds_every_shell_size_of_the_brand_symbol() {
    let file = fs::File::open(icons_dir().join("icon.ico")).unwrap();
    let dir = ico::IconDir::read(file).unwrap();
    let mut sizes = Vec::new();
    for entry in dir.entries() {
        let image = entry.decode().unwrap();
        assert_is_the_symbol("icon.ico", image.width(), image.rgba_data());
        sizes.push(image.width());
    }
    // 16 for the title bar and small lists, 32 for the taskbar, 256 for
    // large icon views; Explorer scales the others from the nearest.
    for want in [16, 32, 256] {
        assert!(sizes.contains(&want), "icon.ico lacks {want} px: {sizes:?}");
    }
}

#[test]
fn the_macos_icns_holds_the_brand_symbol() {
    let bytes = fs::read(icons_dir().join("icon.icns")).unwrap();
    assert_eq!(&bytes[..4], b"icns", "icon.icns: bad magic");
    let mut at = 8;
    let mut renders = 0;
    while at + 8 <= bytes.len() {
        let kind = &bytes[at..at + 4];
        let len = u32::from_be_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = &bytes[at + 8..at + len];
        if body.starts_with(b"\x89PNG") {
            let what = format!("icon.icns {}", String::from_utf8_lossy(kind));
            let (size, rgba) = decode_png(&what, body);
            assert_is_the_symbol(&what, size, &rgba);
            renders += 1;
        }
        at += len;
    }
    assert!(renders > 0, "icon.icns holds no PNG renders");
}
