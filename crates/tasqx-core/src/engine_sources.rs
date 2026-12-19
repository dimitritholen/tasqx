use std::fs;
use std::path::Path;

pub(crate) fn read() -> Vec<(String, String)> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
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
