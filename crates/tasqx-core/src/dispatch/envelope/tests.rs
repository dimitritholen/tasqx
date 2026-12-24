//! When a call takes the engine it shares with others (D357).

use super::*;

fn import(path: &std::path::Path) -> String {
    json!({
        "tasqx": "1", "id": "i", "method": "memory.import",
        "params": { "path": path.to_str().unwrap() },
    })
    .to_string()
}

/// The folder is gone by the time the engine is taken, and the import still
/// lands: every file was read while other clients could use the store.
#[test]
fn an_import_by_path_reads_its_files_before_it_takes_the_engine() {
    let dir = std::env::temp_dir().join(format!("tasqx-envelope-import-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.md"), "# Alpha\n\nfirst").unwrap();
    let engine = Engine::open_in_memory().unwrap();

    let answer = handle_envelope_taking(&import(&dir), None, || {
        std::fs::remove_dir_all(&dir).unwrap();
        &engine
    });
    assert_eq!(answer["result"]["imported"], 1, "{answer}");
    assert_eq!(answer["id"], "i");
}

#[test]
fn an_import_that_fails_on_its_files_never_takes_the_engine() {
    let gone = std::env::temp_dir().join("tasqx-envelope-import-no-such-folder");
    let answer = handle_envelope_taking(&import(&gone), None, || -> &Engine {
        panic!("the engine was taken for a folder that cannot be read")
    });
    assert_eq!(answer["error"]["code"], "bad_request", "{answer}");
}

/// The unknown-key gate stands in front of this route too.
#[test]
fn an_import_with_a_misspelled_key_is_refused_before_the_engine() {
    let input = r#"{"tasqx":"1","method":"memory.import","params":{"paht":"/x"}}"#;
    let answer = handle_envelope_taking(input, None, || -> &Engine { panic!("engine taken") });
    let message = answer["error"]["message"].as_str().unwrap();
    assert!(message.contains("unknown params key `paht`"), "{message}");
}

/// Two files, and a store with a doc that was read from the first.
struct Race {
    dir: std::path::PathBuf,
    engine: Engine,
    id: String,
    taken: std::cell::Cell<u32>,
}

impl Race {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("tasqx-race-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["a.md", "b.md", "c.md"] {
            std::fs::write(dir.join(name), format!("# {name}\n\nfrom disk")).unwrap();
        }
        let mut race = Self {
            dir,
            engine: Engine::open_in_memory().unwrap(),
            id: String::new(),
            taken: std::cell::Cell::new(0),
        };
        let done = race.engine.memory_import(&race.batch("a.md", "as it was"));
        race.id = done.unwrap()["docs"][0]["id"].as_str().unwrap().into();
        race
    }

    fn batch(&self, file: &str, body: &str) -> Value {
        json!({ "docs": [{
            "title": "Doc", "body": body, "source": "repo/README.md",
            "origin_path": self.dir.join(file).to_str().unwrap(),
        }] })
    }

    /// The answer to `method`, with `meanwhile` done by another client between
    /// the first time the call takes the store and the second.
    fn call(&self, method: &str, params: &Value, meanwhile: impl Fn(&Engine)) -> Value {
        self.taken.set(0);
        let input = json!({ "tasqx": "1", "method": method, "params": params }).to_string();
        handle_envelope_taking(&input, None, || {
            self.taken.set(self.taken.get() + 1);
            if self.taken.get() == 2 {
                meanwhile(&self.engine);
            }
            &self.engine
        })
    }

    fn doc(&self) -> Value {
        self.engine.memory_get(&json!({ "id": self.id })).unwrap()
    }

    fn edit(&self, engine: &Engine) {
        engine
            .memory_update(&json!({ "id": self.id, "body": "newer" }))
            .unwrap();
    }

    /// Another text at the revision the doc has, as `store.import` puts one back.
    fn put_back(&self, engine: &Engine, field: &str) {
        let mut doc = engine.store_export(&json!({})).unwrap()["docs"][0].take();
        assert_eq!(doc["id"], json!(self.id));
        doc[field] = json!("newer");
        engine
            .store_import(&json!({ "tasks": [], "docs": [doc] }))
            .unwrap();
        assert_eq!(self.doc()["_rev"], 0, "the revision says nothing");
    }
}

impl Drop for Race {
    fn drop(&mut self) {
        tasqx_scratch::remove(&self.dir);
    }
}

/// D370: the text read for a doc is older than an edit made while it was read.
#[test]
fn a_refresh_does_not_write_over_a_doc_that_changed_meanwhile() {
    let race = Race::new("refresh-edit");
    let answer = race.call("memory.refresh", &json!({}), |e| race.edit(e));
    let done = &answer["result"];
    assert_eq!(done["refreshed"], json!([]), "{answer}");
    assert_eq!(done["failed"][0]["id"], json!(race.id), "{answer}");
    let why = done["failed"][0]["reason"].as_str().unwrap();
    assert!(why.contains("changed while"), "{why}");
    assert_eq!(race.doc()["body"], "newer");
}

/// Two sessions that start at once refresh the same docs: no work left is no
/// failure.
#[test]
fn a_doc_another_refresh_was_first_with_is_unchanged() {
    let race = Race::new("refresh-twice");
    let answer = race.call("memory.refresh", &json!({}), |e| {
        e.memory_refresh(&json!({})).unwrap();
    });
    let done = &answer["result"];
    assert_eq!(
        (&done["unchanged"], &done["failed"], &done["refreshed"]),
        (&json!(1), &json!([]), &json!([])),
        "{answer}"
    );
    assert_eq!(race.doc()["_rev"], 1, "written once");
}

#[test]
fn a_refresh_does_not_bring_back_a_doc_that_was_removed_meanwhile() {
    let race = Race::new("refresh-removed");
    let remove = |e: &Engine| {
        e.memory_remove(&json!({ "id": race.id })).unwrap();
    };
    let answer = race.call("memory.refresh", &json!({}), remove);
    assert_eq!(answer["result"]["checked"], 0, "{answer}");
    let left = race.engine.memory_list(&json!({})).unwrap();
    assert_eq!(left["count"], 0, "{left}");
}

/// The stored file is gone, so the import may replace its doc, but not a text
/// that was written while tasqx looked for the file.
#[test]
fn an_import_does_not_write_over_a_doc_that_changed_meanwhile() {
    let race = Race::new("import-edit");
    std::fs::remove_file(race.dir.join("a.md")).unwrap();
    let batch = race.batch("b.md", "imported");
    let answer = race.call("memory.import", &batch, |e| race.edit(e));
    assert_eq!(answer["error"]["code"], "conflict", "{answer}");
    let said = answer["error"]["message"].as_str().unwrap();
    assert!(
        said.contains(&race.id) && said.contains("changed"),
        "{said}"
    );
    assert_eq!(race.doc()["body"], "newer");

    let again = race.call("memory.import", &batch, |_| {});
    assert_eq!(again["result"]["replaced"], 1, "{again}");
    assert_eq!(race.taken.get(), 2, "the file is looked at between");
}

/// What was found out about one file says nothing about another: the doc has
/// the import's text by now, but from a file that is there (D203).
#[test]
fn an_origin_that_changed_meanwhile_is_looked_at_too() {
    let race = Race::new("import-origin");
    std::fs::remove_file(race.dir.join("a.md")).unwrap();
    let answer = race.call("memory.import", &race.batch("b.md", "imported"), |e| {
        e.memory_import(&race.batch("c.md", "imported")).unwrap();
    });
    assert_eq!(answer["error"]["code"], "conflict", "{answer}");
    let said = answer["error"]["message"].as_str().unwrap();
    assert!(said.contains("c.md"), "{said}");
}

/// The usual import needs no look at a stored file, and takes the store once.
#[test]
fn an_import_from_the_same_file_takes_the_engine_once() {
    let race = Race::new("import-same");
    let answer = race.call("memory.import", &race.batch("a.md", "edited"), |_| {});
    assert_eq!(answer["result"]["replaced"], 1, "{answer}");
    assert_eq!(race.taken.get(), 1);
}

/// A text that was put back under the same revision is newer all the same.
#[test]
fn a_refresh_does_not_write_over_a_text_put_back_at_the_same_revision() {
    for field in ["title", "body"] {
        let race = Race::new(&format!("refresh-back-{field}"));
        let answer = race.call("memory.refresh", &json!({}), |e| race.put_back(e, field));
        let done = &answer["result"];
        assert_eq!(done["refreshed"], json!([]), "{field}: {answer}");
        assert_eq!(done["failed"][0]["id"], json!(race.id), "{field}: {answer}");
        assert_eq!(race.doc()[field], "newer");
    }
}

#[test]
fn an_import_does_not_write_over_a_text_put_back_at_the_same_revision() {
    for field in ["title", "body"] {
        let race = Race::new(&format!("import-back-{field}"));
        std::fs::remove_file(race.dir.join("a.md")).unwrap();
        let batch = race.batch("b.md", "imported");
        let answer = race.call("memory.import", &batch, |e| race.put_back(e, field));
        assert_eq!(answer["error"]["code"], "conflict", "{field}: {answer}");
        assert_eq!(race.doc()[field], "newer");
    }
}
