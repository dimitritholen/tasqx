//! D336: every store names itself with an id of its own, through
//! `core.capabilities`, so a client can tell two stores apart that share a
//! path, have none, or hold the same tasks.

mod common;

use common::{add, call, engine, ok};
use serde_json::{json, Value};
use tasqx_core::Engine;

fn id_of(e: &Engine) -> Value {
    ok(e, "core.capabilities", json!({}))["store_id"].clone()
}

#[test]
fn an_in_memory_store_has_an_id_and_another_has_another() {
    let (one, two) = (engine(), engine());
    assert!(id_of(&one).is_string(), "{}", id_of(&one));
    assert_ne!(id_of(&one), id_of(&two));
}

#[test]
fn a_store_keeps_its_id_when_it_is_opened_again() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("tasks.db");
    let path = path.to_str().expect("utf-8 path");
    let first = id_of(&Engine::open(path).expect("open"));
    assert!(first.is_string());
    assert_eq!(id_of(&Engine::open(path).expect("open again")), first);
    assert_eq!(
        id_of(&Engine::open_read_only(path).expect("read only")),
        first
    );
}

#[test]
fn an_import_does_not_take_the_id_of_the_store_it_came_from() {
    let from = engine();
    add(&from, "shared");
    let export = call(&from, "store.export", json!({})).expect("export");
    let to = engine();
    let before = id_of(&to);
    call(
        &to,
        "store.import",
        json!({ "tasks": export["tasks"], "projects": export["projects"] }),
    )
    .expect("import");
    assert_eq!(id_of(&to), before);
    assert_ne!(id_of(&to), id_of(&from));
}

/// The id is a stable name for the store; it must not also say when the store
/// was made, so it is random through and through (UUID version 4).
#[test]
fn the_id_is_random_and_carries_no_time() {
    let id = id_of(&engine());
    let id = id.as_str().expect("an id");
    let parsed = uuid::Uuid::parse_str(id).expect("a uuid");
    assert_eq!(parsed.get_version_num(), 4, "{id}");
}
