use std::fs;
use std::path::Path;

/// Every `.rs` file of the engine module tree, `engine.rs` and everything under
/// `engine/` at any depth, as `(path relative to src, contents)` sorted by path.
pub(crate) fn read() -> Vec<(String, String)> {
    read_from(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"))
}

/// [`read`] over any `src` root, so a fixture tree can check it exactly.
pub(crate) fn read_from(src: &Path) -> Vec<(String, String)> {
    let mut files = vec![String::from("engine.rs")];
    let mut dirs = vec![String::from("engine")];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(src.join(&dir)).unwrap_or_else(|e| panic!("reading {dir}: {e}")) {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            let path = format!("{dir}/{}", entry.file_name().to_str().unwrap());
            if kind.is_dir() {
                dirs.push(path);
            } else if kind.is_file() && path.ends_with(".rs") {
                files.push(path);
            }
        }
    }
    files.sort_unstable();
    files
        .into_iter()
        .map(|name| {
            let text = fs::read_to_string(src.join(&name))
                .unwrap_or_else(|e| panic!("reading {name}: {e}"));
            (name, text)
        })
        .collect()
}

/// A roster without its standalone test modules: a file `dir/NAME.rs` that its
/// parent `dir.rs` declares as `#[cfg(test)] mod NAME;`. The file itself carries
/// no `#[cfg(test)]`, so a consumer that cuts each file at that attribute reads
/// it whole. The guards over production code filter their roster through this.
pub(crate) fn production_of(sources: Vec<(String, String)>) -> Vec<(String, String)> {
    let test_only: Vec<String> = sources
        .iter()
        .filter(|(name, _)| {
            let Some((dir, file)) = name.rsplit_once('/') else {
                return false;
            };
            let Some(stem) = file.strip_suffix(".rs") else {
                return false;
            };
            let parent = format!("{dir}.rs");
            sources
                .iter()
                .find(|(other, _)| *other == parent)
                .is_some_and(|(_, text)| declares_test_module(text, stem))
        })
        .map(|(name, _)| name.clone())
        .collect();
    sources
        .into_iter()
        .filter(|(name, _)| !test_only.contains(name))
        .collect()
}

/// Whether `parent` certainly compiles `stem.rs` beside it under `cfg(test)`
/// only. That holds when its one `mod stem;` sits at the top level (column 0,
/// so not inside an inline module) under an attribute run holding
/// `#[cfg(test)]` and no `#[path]`, and no `#[path]` anywhere in `parent`
/// names `stem.rs`. Anything less is ambiguous, and an ambiguous file stays in
/// the production roster: a guard then scans more, never less.
fn declares_test_module(parent: &str, stem: &str) -> bool {
    let file = format!("{stem}.rs");
    if parent
        .lines()
        .any(|l| l.trim_start().starts_with("#[path") && l.contains(&file))
    {
        return false;
    }
    let decl = format!("mod {stem};");
    let lines: Vec<&str> = parent.lines().collect();
    let decls: Vec<usize> = (0..lines.len())
        .filter(|&i| {
            let l = lines[i].trim();
            l == decl || (l.starts_with("pub") && l.ends_with(&format!(" {decl}")))
        })
        .collect();
    let [at] = decls[..] else {
        return false;
    };
    if lines[at] != decl {
        return false;
    }
    let attrs: Vec<&str> = lines[..at]
        .iter()
        .rev()
        .take_while(|l| l.starts_with("#["))
        .copied()
        .collect();
    attrs.contains(&"#[cfg(test)]") && !attrs.iter().any(|l| l.starts_with("#[path"))
}

/// Writes `files` (paths relative to `src`) under a fresh temp root named after
/// `tag` and returns that root: a tree small enough to check results exactly.
#[cfg(test)]
pub(crate) fn fixture(tag: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
    let root =
        std::env::temp_dir().join(format!("tasqx-engine-sources-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    for (name, text) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    root
}
