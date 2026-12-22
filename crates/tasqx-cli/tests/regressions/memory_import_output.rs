//! What `memory import` prints and answers, byte for byte: the reader behind it
//! is shared with the daemon (D357), and this side of it stays as it was.

use super::support::{bin, dir_name, fresh_config_dir};
use serde_json::{json, Value};

struct Importer {
    tag: &'static str,
    home: std::path::PathBuf,
}

impl Importer {
    /// A git repository with `docs/` in it, so every key is relative to it.
    fn new(tag: &'static str) -> Importer {
        let home = fresh_config_dir(tag);
        for dir in ["repo/.git", "repo/docs/deeper", "repo/empty"] {
            std::fs::create_dir_all(home.join(dir)).expect("create folder");
        }
        Importer { tag, home }
    }

    fn write(&self, name: &str, bytes: &[u8]) {
        std::fs::write(self.home.join("repo").join(name), bytes).expect("write file");
    }

    /// Exit code, stdout and stderr of `memory import <args>` in the repository.
    fn import(&self, args: &[&str]) -> (i32, String, String) {
        let out = bin(self.tag, &self.home)
            .current_dir(self.home.join("repo"))
            .args(["memory", "import"])
            .args(args)
            .output()
            .expect("run tasqx");
        (
            out.status.code().expect("an exit code"),
            String::from_utf8(out.stdout).expect("utf-8"),
            String::from_utf8(out.stderr).expect("utf-8"),
        )
    }

    fn json(&self) -> Value {
        let (code, out, err) = self.import(&["docs", "--json"]);
        assert_eq!(code, 0, "{err}");
        serde_json::from_str(&out).expect("json")
    }
}

/// Direct `.md` children in any case, sorted; a deeper folder and other files
/// are left alone, and the title is the heading, the frontmatter or the name.
#[test]
fn memory_import_answers_the_same_rows_for_a_folder() {
    let it = Importer::new("memory-import-output-rows");
    it.write(
        "docs/b.md",
        b"---\ntitle: From the block\n---\nno heading\n",
    );
    it.write("docs/A.MD", b"\xEF\xBB\xBF# Alpha\n\nbody\n");
    it.write("docs/c.md", b"only text\n");
    it.write("docs/notes.txt", b"# Not markdown\n");
    it.write("docs/deeper/d.md", b"# Deeper\n");

    let mut answer = it.json();
    for doc in answer["docs"].as_array_mut().expect("docs") {
        assert!(doc.as_object_mut().expect("row").remove("id").is_some());
    }
    let row = |title: &str, file: &str| {
        json!({ "title": title, "source": format!("repo/docs/{file}"), "project": null,
                "replaced": false, "unchanged": false, "_rev": 0 })
    };
    assert_eq!(
        answer,
        json!({
            "imported": 3, "replaced": 0, "unchanged": 0, "replaced_docs": [],
            "aliases_skipped": [],
            "docs": [row("Alpha", "A.MD"), row("From the block", "b.md"), row("c", "c.md")],
        })
    );
    assert_eq!(dir_name(&it.home.join("repo")), "repo");
}

#[test]
fn memory_import_prints_the_same_text() {
    let it = Importer::new("memory-import-output-text");
    it.write("docs/a.md", b"# Alpha\n\nbody\n");
    it.write("docs/b.md", b"# Beta\n\nbody\n");
    let ok = |text: &str| (0, text.to_string(), String::new());
    assert_eq!(it.import(&["docs"]), ok("Imported 2 doc(s) into memory\n"));
    assert_eq!(
        it.import(&["docs"]),
        ok("Imported 2 doc(s) into memory (2 unchanged)\n")
    );

    let id = it.json()["docs"][0]["id"].as_str().expect("id").to_string();
    it.write("docs/a.md", b"# Alpha two\n\nbody\n");
    let (code, out, err) = it.import(&["docs"]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert_eq!(
        out,
        format!(
            "Imported 2 doc(s) into memory (1 replaced, 1 unchanged; the previous text is not \
             recoverable)\nnote: replaced repo/docs/a.md ({id}), previously titled \"Alpha\"\n"
        )
    );
}

#[test]
fn memory_import_refuses_in_the_same_words() {
    let it = Importer::new("memory-import-output-refusals");
    let refused = |args: &[&str]| {
        let (code, out, err) = it.import(args);
        assert_eq!((code, out.as_str()), (2, ""));
        err
    };
    assert_eq!(
        refused(&["empty"]),
        "error [bad_request]: no .md files found in empty — memory import takes a markdown file or a \
         directory containing them\n"
    );
    assert!(refused(&["nowhere"]).starts_with("error [bad_request]: cannot read nowhere: "));
    it.write("docs/bad.md", b"\xFF\xFE\n");
    let bad = std::path::Path::new("docs").join("bad.md");
    assert_eq!(
        refused(&["docs"]),
        format!(
            "error [bad_request]: cannot read {}: stream did not contain valid UTF-8\n",
            bad.display()
        )
    );
    // Any one file is taken, whatever it is called.
    it.write("docs/notes.txt", b"# Text\n");
    let (code, out, _) = it.import(&["docs/notes.txt"]);
    assert_eq!((code, out.as_str()), (0, "Imported 1 doc(s) into memory\n"));
}

/// D357: a file that an editor or a sync tool left empty for a moment took the
/// text of its doc with it.
#[test]
fn memory_import_refresh_keeps_the_doc_of_an_empty_file_and_names_it() {
    let it = Importer::new("memory-import-output-emptied");
    it.write("docs/a.md", b"# Alpha\n\nbody\n");
    let id = it.json()["docs"][0]["id"].as_str().expect("id").to_string();
    it.write("docs/a.md", b"");
    let (code, out, err) = it.import(&["--refresh"]);
    assert_eq!((code, err.as_str()), (0, ""));
    let file = std::path::Path::new("docs").join("a.md");
    assert!(
        out.contains(&format!(
            "{} was not taken: it has no text — the doc is kept\n",
            file.display()
        )),
        "{out}"
    );
    assert!(
        out.ends_with("1 checked, 0 refreshed, 0 unchanged, 0 missing, 1 not taken\n"),
        "{out}"
    );
    let doc = bin(it.tag, &it.home)
        .args(["memory", "show", &id])
        .output()
        .expect("run tasqx");
    let shown = String::from_utf8_lossy(&doc.stdout);
    assert!(shown.contains("Alpha") && shown.contains("body"), "{shown}");
}
