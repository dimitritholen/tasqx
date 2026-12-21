//! The mutation sweep reaches every file of this module.

const CONFIG: &str = include_str!("../../../../../.cargo/mutants.toml");

/// `examine_globs` names each file, so one added here and not there would never
/// be swept, and nothing in the sweep's report would say so.
#[test]
fn the_mutation_sweep_names_every_file_of_the_filter() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src/filter");
    let files: Vec<String> = std::fs::read_dir(dir)
        .expect("src/filter is readable")
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .filter(|f| f.ends_with(".rs") && f != "tests.rs")
        .collect();
    assert!(!files.is_empty(), "{dir} holds no source file");
    for file in files {
        let entry = format!("\"crates/tasqx-core/src/filter/{file}\",");
        assert!(CONFIG.contains(&entry), ".cargo/mutants.toml lacks {entry}");
    }
}
