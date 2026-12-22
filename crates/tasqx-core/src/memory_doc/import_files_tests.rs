//! Which files `memory import` picks up.

use super::import_files::{docs_under_path, ImportLimits};
use super::memory_docs_from_path;

/// The `*.md` filter is case-insensitive: README.MD is a markdown file on
/// every platform, and skipping it silently on the OS whose filesystems
/// are case-insensitive was the exact wrong place to be strict.
#[test]
fn memory_import_reads_upper_case_md() {
    let dir = std::env::temp_dir().join(format!("tasqx-memimp-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lower.md"), "# Lower doc\n\nbody").unwrap();
    std::fs::write(dir.join("UPPER.MD"), "# Upper doc\n\nbody").unwrap();

    let (docs, notes) = memory_docs_from_path(dir.to_str().unwrap()).expect("both files import");
    assert_eq!(docs.len(), 2, "UPPER.MD must not be skipped");
    assert!(notes.is_empty(), "distinct files are not aliases");
    let _ = std::fs::remove_dir_all(&dir);
}

/// D357: the limits hold for what is listed and what is read, not for what
/// the file system says of it; a folder exactly at both is imported.
#[test]
fn a_path_import_stops_at_the_limit_and_names_it() {
    let dir = std::env::temp_dir().join(format!("tasqx-memimp-limit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["a.md", "b.md", "c.md"] {
        std::fs::write(dir.join(name), "12345").unwrap();
    }
    let path = dir.to_str().unwrap();
    let read = |files, bytes| docs_under_path(path, &ImportLimits { files, bytes });
    let refused = |files, bytes| match read(files, bytes) {
        Ok(_) => panic!("{files} files and {bytes} bytes must refuse this folder"),
        Err(e) => e.message,
    };

    let (docs, _) = read(3, 15).expect("a folder at both limits");
    assert_eq!(docs.len(), 3);
    // "More than": it stopped there, and does not know how many there are.
    let said = refused(1, 15);
    assert!(said.contains("more than 1 files"), "{said}");
    let said = refused(3, 7);
    assert!(said.contains("more than 7 bytes"), "{said}");
    assert!(said.contains("nothing was imported"), "{said}");
    // Over the limit is said before anyone looks at what the bytes are.
    std::fs::write(dir.join("a.md"), [0xff; 16]).unwrap();
    let said = refused(3, 15);
    assert!(said.contains("more than 15 bytes"), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}
