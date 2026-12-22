//! Which files `memory import` picks up.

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
