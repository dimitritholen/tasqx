//! The manifest, the directory and the embedded list must agree.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("docs-fixtures")
}

/// The manifest's first column, comments and the header line skipped.
fn manifest_names() -> Vec<String> {
    let path = dir().join("manifest.tsv");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("reading {}: {e}", path.display()));
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| {
            let row: Vec<&str> = l.split('\t').collect();
            assert_eq!(
                row.len(),
                7,
                "every manifest row is name/kind/cols/rows/args/keys/stdin, \
                 tab-separated — this one has {} field(s):\n{l}",
                row.len()
            );
            row[0].to_string()
        })
        .collect()
}

/// Three lists that must be one: the manifest, the directory, the binary.
///
/// Checked in BOTH directions, because each gap is a different silent
/// failure. A manifest row with no file is a screen the site asks for and
/// does not get (`screen()` answers `None`, and the caller unwraps). A file
/// no row describes is a screen `--check` never re-captures, so it can rot
/// past every gate. And a name in the macro that is in neither is a compile
/// error already — which is the half `include_str!` can guard on its own,
/// and the reason the list lives there.
#[test]
fn the_manifest_the_directory_and_the_embedded_names_agree() {
    let manifest: Vec<String> = manifest_names();
    let embedded: Vec<String> = super::names().iter().map(|s| (*s).to_string()).collect();
    assert_eq!(
        manifest, embedded,
        "docs-fixtures/manifest.tsv and the screens![] list in fixtures.rs \
         must name the same screens in the same order"
    );

    let on_disk: BTreeSet<String> = std::fs::read_dir(dir())
        .expect("docs-fixtures is readable")
        .map(|e| e.expect("a readable directory entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "ansi"))
        .map(|p| {
            p.file_stem()
                .expect("an .ansi file has a stem")
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    let listed: BTreeSet<String> = manifest.iter().cloned().collect();
    assert_eq!(
        listed,
        on_disk,
        "the manifest and docs-fixtures/*.ansi disagree. Missing files: \
         {:?}; files no row describes: {:?}. Re-run scripts/docs-capture.sh.",
        listed.difference(&on_disk).collect::<Vec<_>>(),
        on_disk.difference(&listed).collect::<Vec<_>>(),
    );

    for name in &embedded {
        assert!(
            super::screen(name).is_some_and(|s| !s.is_empty()),
            "{name} embeds nothing — an empty capture is a screen that \
             printed nothing, which is a defect in the row, not a fixture"
        );
    }
    assert!(
        super::screen("no-such-screen").is_none(),
        "screen() must answer None for a name nothing captured"
    );
}

/// The fixtures are captured with colour forced on, and a screen with no
/// SGR in it is a screen captured through a plain pipe — the defect that
/// would otherwise reach the site as a grey, weightless table.
///
/// The `api-` rows are exempt, and only those: `tasqx api` writes one JSON
/// envelope and paints nothing, by design — it is a transport, not a
/// screen. Exempting them by prefix rather than by a second list keeps the
/// rule readable: everything tasqx DRAWS is coloured.
#[test]
fn every_captured_screen_still_carries_its_colour() {
    let plain: Vec<&&str> = super::names()
        .iter()
        .filter(|n| !n.starts_with("api-"))
        .filter(|n| {
            !super::screen(n)
                .expect("an embedded screen")
                .contains('\u{1b}')
        })
        .collect();
    assert!(
        plain.is_empty(),
        "captured with no escape sequence at all, so TASQX_FORCE_COLOR did \
         not reach the binary: {plain:?}"
    );
}
