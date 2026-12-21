use serde_json::json;
use tasqx_core::Engine;

use crate::backend::Backend;
use crate::verbs::annotate::annotation_body;

/// `task.get` pages its notes; `--edit` on the oldest of 25 must still find it.
#[test]
fn the_oldest_of_many_notes_is_found() {
    let mut be = Backend::Local(Engine::open_in_memory().unwrap());
    be.call("task.add", &json!({ "title": "T" })).unwrap();
    let mut first = String::new();
    for i in 0..25 {
        let r = be
            .call(
                "annotation.add",
                &json!({ "ref": 1, "body": format!("note {i}") }),
            )
            .unwrap();
        if i == 0 {
            first = r["annotation"]["id"].as_str().unwrap().to_string();
        }
    }
    assert_eq!(annotation_body(&mut be, "1", &first).unwrap(), "note 0");
}
