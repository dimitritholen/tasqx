//! Which files `memory import` picks up.

use super::import_files::{docs_under_path, every_doc, ImportLimits};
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

/// D357: a folder over a limit is refused before a file of it is read, with
/// the limit in the words; one exactly at it is imported.
#[test]
fn a_path_import_stops_at_the_limit_and_names_it() {
    let dir = std::env::temp_dir().join(format!("tasqx-memimp-limit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.md"), "12345").unwrap();
    std::fs::write(dir.join("b.md"), "12345").unwrap();
    let path = dir.to_str().unwrap();
    let read = |files, bytes| docs_under_path(path, &ImportLimits { files, bytes });

    let (docs, _) = read(2, 10).expect("a folder at both limits");
    assert_eq!(docs.len(), 2);
    for (files, bytes, says) in [(1, 10, "at most 1 "), (2, 9, "at most 9 ")] {
        let Err(err) = read(files, bytes) else {
            panic!("{files} files and {bytes} bytes must refuse this folder");
        };
        assert!(err.message.contains(says), "{}", err.message);
        assert!(err.message.contains("nothing was imported"));
    }
    // One that grew after it was measured is stopped by what was read of it.
    let files = [
        (dir.join("a.md"), "a".into()),
        (dir.join("b.md"), "b".into()),
    ];
    assert!(every_doc(&files, path, 10).is_ok());
    assert!(every_doc(&files, path, 9).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
