//! Titles, frontmatter, the BOM and the file time.

use super::read::{read_doc, unix_seconds};

/// Review findings on `memory import`: a UTF-8 BOM defeated the `# `
/// title match and leaked into the stored body.
#[test]
fn memory_import_reads_upper_case_md_and_strips_the_bom() {
    let dir = std::env::temp_dir().join(format!("tasqx-memimp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let lower = dir.join("lower.md");
    let upper = dir.join("UPPER.MD");
    std::fs::write(&lower, "# Lower doc\n\nbody").unwrap();
    std::fs::write(&upper, "\u{FEFF}# Upper doc\n\nbody").unwrap();

    let (lower_title, lower_body) = read_doc(&lower).expect("lower.md reads");
    let (upper_title, upper_body) = read_doc(&upper).expect("UPPER.MD reads");
    assert_eq!(lower_title, "Lower doc");
    assert_eq!(
        upper_title, "Upper doc",
        "the BOM must not defeat title derivation"
    );
    for body in [&lower_body, &upper_body] {
        assert!(
            !body.starts_with('\u{FEFF}'),
            "the BOM must not reach the stored body"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// #228.4: YAML frontmatter (the shape every file in a
/// `~/.claude/.../memory/` directory carries) was indexed and shown as
/// document body, so `originSessionId`/`modified`/`type` dominated search
/// snippets over the prose that answers the query. It must be cut before
/// storage, and its `title:` used when the body has no `# ` heading of
/// its own.
#[test]
fn memory_import_strips_frontmatter_and_reads_its_title() {
    let dir = std::env::temp_dir().join(format!("tasqx-memimp-fm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("note.md");
    std::fs::write(
        &file,
        "---\ntitle: \"release workflow\"\noriginSessionId: 71aa288e\nmodified: 2026-07-23\n---\nHow releases actually ship.\n",
    )
    .unwrap();

    let (title, body) = read_doc(&file).expect("note.md reads");
    assert_eq!(
        title, "release workflow",
        "frontmatter's `title:` must be used when there is no `# ` heading"
    );
    assert!(
        !body.contains("originSessionId"),
        "frontmatter metadata must not reach the stored/indexed body: {body:?}"
    );
    assert!(
        body.contains("How releases actually ship."),
        "the real prose must survive the cut: {body:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// #789: the helper the CLI's importer used to own privately. It is the
/// one derivation of `origin_mtime` now, so it answers in WHOLE seconds
/// — the unit the column stores — and a file written just now has a
/// plausible one, not a zero the freshness check would read as 1970.
#[test]
fn unix_seconds_answers_whole_seconds_for_a_file_written_now() {
    let dir = std::env::temp_dir().join(format!("tasqx-memdoc-mtime-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("a.md");
    std::fs::write(&file, "# A\n\nbody").unwrap();

    let meta = std::fs::metadata(&file).expect("metadata");
    let secs = unix_seconds(&meta).expect("a platform that answers modified()");
    // 2020-01-01, safely below any clock this runs on and safely above a
    // zero or a value in milliseconds.
    assert!(
        (1_577_836_800..4_102_444_800).contains(&secs),
        "not a plausible unix-seconds mtime: {secs}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
