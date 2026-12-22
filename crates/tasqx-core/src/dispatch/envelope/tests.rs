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

    let answer = handle_envelope_taking(&import(&dir), || {
        std::fs::remove_dir_all(&dir).unwrap();
        &engine
    });
    assert_eq!(answer["result"]["imported"], 1, "{answer}");
    assert_eq!(answer["id"], "i");
}

#[test]
fn an_import_that_fails_on_its_files_never_takes_the_engine() {
    let gone = std::env::temp_dir().join("tasqx-envelope-import-no-such-folder");
    let answer = handle_envelope_taking(&import(&gone), || -> &Engine {
        panic!("the engine was taken for a folder that cannot be read")
    });
    assert_eq!(answer["error"]["code"], "bad_request", "{answer}");
}

/// The unknown-key gate stands in front of this route too.
#[test]
fn an_import_with_a_misspelled_key_is_refused_before_the_engine() {
    let input = r#"{"tasqx":"1","method":"memory.import","params":{"paht":"/x"}}"#;
    let answer = handle_envelope_taking(input, || -> &Engine { panic!("engine taken") });
    let message = answer["error"]["message"].as_str().unwrap();
    assert!(message.contains("unknown params key `paht`"), "{message}");
}
