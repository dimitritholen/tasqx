//! The CLI crate's module dependencies stay written down.
//!
//! The crate root once re-imported nine sibling modules with `use x::*;` and
//! eighteen child modules opened with `use super::*;`, so every module saw
//! every other module's items and no file said what it depended on. Each
//! module now names its imports; this keeps a new glob from quietly bringing
//! the ring back. Test modules (`mod tests`, `*/tests.rs`) may still glob
//! their parent: that is what a unit test is for. A `pub use x::*;` facade
//! (`render.rs` re-exporting its children) is a re-export, not a re-import,
//! and is not what this guards.

use tasqx_scratch as _;

use std::path::{Path, PathBuf};

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read src dir") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn no_module_outside_tests_globs_its_parent_or_a_sibling() {
    let mut files = Vec::new();
    sources(Path::new("src"), &mut files);
    assert!(
        files.iter().any(|p| p.ends_with("lib.rs")),
        "the walk must reach src/lib.rs"
    );
    let mut offenders = Vec::new();
    for path in &files {
        if path.file_name().is_some_and(|n| n == "tests.rs") {
            continue;
        }
        let src = std::fs::read_to_string(path).expect("read source");
        for (i, line) in src.lines().enumerate() {
            // Column zero only: an indented glob sits inside an inline
            // `mod tests { ... }`, which is allowed.
            let glob = line.starts_with("use ") && line.trim_end().ends_with("::*;");
            if glob {
                offenders.push(format!("{}:{}: {line}", path.display(), i + 1));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "module-level glob imports hide what a module depends on; name the items instead:\n{}",
        offenders.join("\n")
    );
}
