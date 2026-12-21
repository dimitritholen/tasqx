use std::fs;
use std::path::Path;

/// Every `.rs` file of the engine module tree, `engine.rs` and everything under
/// `engine/` at any depth, as `(path relative to src, contents)` sorted by path.
pub(crate) fn read() -> Vec<(String, String)> {
    read_from(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"))
}

/// [`read`] over any `src` root, so a fixture tree can check it exactly.
pub(crate) fn read_from(src: &Path) -> Vec<(String, String)> {
    read_module(src, "engine")
}

/// The same for any module tree: `module.rs` and everything under `module/`.
/// Panics when either is not there.
pub(crate) fn read_module(src: &Path, module: &str) -> Vec<(String, String)> {
    let mut files = vec![format!("{module}.rs")];
    let mut dirs = vec![module.to_string()];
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
    // Each parent is lexed once, however many files sit beside it.
    let mut parents: std::collections::BTreeMap<String, Vec<String>> = Default::default();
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
            let Some((_, text)) = sources.iter().find(|(other, _)| *other == parent) else {
                return false;
            };
            parents
                .entry(parent)
                .or_insert_with(|| test_modules(text))
                .iter()
                .any(|m| m == stem)
        })
        .map(|(name, _)| name.clone())
        .collect();
    sources
        .into_iter()
        .filter(|(name, _)| !test_only.contains(name))
        .collect()
}

/// The stems `parent` certainly compiles beside it under `cfg(test)` only.
/// A stem is one when its one top-level `mod stem;` (so not inside an inline
/// module) is private and carries `#[cfg(test)]` and no `#[path]`, and no
/// `#[path]` anywhere in `parent` names `stem.rs`. `parent` is read through
/// the shared lexer in `tests/support/rust_source.rs`, so a declaration or an
/// attribute in a comment or a string is not one. Anything less is ambiguous,
/// and an ambiguous file stays in the production roster: a guard then scans
/// more, never less.
fn test_modules(parent: &str) -> Vec<String> {
    use crate::rust_source::{attributes, items};
    let paths: Vec<String> = attributes(parent)
        .into_iter()
        .filter(|a| a.starts_with("path"))
        .collect();
    let decls: Vec<_> = items(parent)
        .into_iter()
        .filter(|i| i.kind == "mod" && !i.block)
        .collect();
    decls
        .iter()
        .filter(|d| {
            let file = format!("{}.rs", d.name);
            decls.iter().filter(|o| o.name == d.name).count() == 1
                && d.vis.is_empty()
                && d.attrs.iter().any(|a| a == "cfg(test)")
                && !d.attrs.iter().any(|a| a.starts_with("path"))
                && !paths.iter().any(|a| a.contains(&file))
        })
        .map(|d| d.name.clone())
        .collect()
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

/// The production roster of the shared mutation fixture
/// (`tests/fixtures/source-guards.rs`, task #95), standing in for `engine.rs`:
/// beside it the `tests.rs` its `#[path]` compiles, holding one more real
/// offender, and the `seed.rs` it declares `#[cfg(test)]`, which only decoys.
#[cfg(test)]
pub(crate) fn guard_fixture_roster() -> Vec<(String, String)> {
    production_of(vec![
        (
            String::from("engine.rs"),
            String::from(crate::rust_source::GUARD_FIXTURE),
        ),
        (
            String::from("engine/seed.rs"),
            String::from(
                "impl Engine {\n    pub fn seeded(&self, p: &Value) {\n        \
                 self.resolve_ref(p);\n        let tx = self.begin_mutation();\n        \
                 insert_event(tx, Entity::Task, id, \"seed.op\", p);\n        \
                 let _ = p.get(\"seed_key\").and_then(Value::as_str);\n    }\n}\n",
            ),
        ),
        (
            String::from("engine/tests.rs"),
            String::from(
                "impl Engine {\n    pub fn via_path(&self) {\n        \
                 let tx = self.begin_mutation();\n    }\n}\n",
            ),
        ),
    ])
}
