//! What an open still repairs in a store that is already up to date.

use super::stale_models::STALE_MODEL_GENERATIONS;
use super::*;

/// #12: an older binary's `INSERT` into `docs` leaves `search_body` at
/// its default; the next open still backfills it, stamp or no stamp.
#[test]
fn an_up_to_date_open_still_backfills_a_doc_an_older_binary_wrote() {
    let path = stamped_store_with(
        "backfill",
        "INSERT INTO docs (id, title, body, created, modified) \
         VALUES ('d', 't', 'the cache ruling', 't', 't');",
    );

    let conn = open(&path).unwrap();

    let search_body: String = conn
        .query_row("SELECT search_body FROM docs WHERE id = 'd'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(search_body, "the cache ruling");
    drop(conn);
    let _ = std::fs::remove_file(&path);
}

/// #91: an empty-fence doc ahead of a doc an older binary wrote does not
/// hide it from the probe, and the backfill leaves the fenced one at the
/// `''` it derives.
#[test]
fn an_up_to_date_open_backfills_past_an_empty_frontmatter_doc() {
    let path = stamped_store_with(
        "backfill-fenced",
        &format!(
            "{EMPTY_FRONTMATTER_DOC} \
             INSERT INTO docs (id, title, body, created, modified) \
             VALUES ('d', 't', 'the cache ruling', 't', 't');"
        ),
    );

    let conn = open(&path).unwrap();

    let rows: Vec<(String, String)> = conn
        .prepare("SELECT id, search_body FROM docs ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        rows,
        [
            ("d".to_string(), "the cache ruling".to_string()),
            ("fenced".to_string(), String::new()),
        ]
    );
    drop(conn);
    let _ = std::fs::remove_file(&path);
}

/// #12: D23's repair still runs on a stamped store.
#[test]
fn an_up_to_date_open_still_drops_a_default_project_that_is_archived() {
    let path = stamped_store_with(
        "default",
        "INSERT INTO projects (id, name, archived, created) VALUES ('p', 'old', 1, 't'); \
         INSERT OR REPLACE INTO config (key, value) VALUES ('default_project', 'old');",
    );

    let conn = open(&path).unwrap();

    assert_eq!(get_config(&conn, "default_project").unwrap(), None);
    drop(conn);
    let _ = std::fs::remove_file(&path);
}

/// #12: D172's tag fold still runs on a stamped store.
#[test]
fn an_up_to_date_open_still_folds_a_tag_an_older_binary_wrote() {
    let path = stamped_store_with(
        "tags",
        "INSERT INTO tags (id, name) VALUES ('g', 'Has Space');",
    );

    let conn = open(&path).unwrap();

    let name: String = conn
        .query_row("SELECT name FROM tags WHERE id = 'g'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(name, "has-space");
    drop(conn);
    let _ = std::fs::remove_file(&path);
}

/// #12: the stale-model sweep still runs on a stamped store.
#[test]
fn an_up_to_date_open_still_sweeps_a_stale_model() {
    let path = stamped_store_with(
        "sweep",
        &format!(
            "UPDATE memory_generation SET gen = {gen} WHERE id = 1; \
             INSERT INTO memory_vector_models (model, last_used, last_used_generation) \
             VALUES ('retired', 0, 0); \
             INSERT INTO memory_vectors (kind, owner_id, model, chunk, vec) \
             VALUES ('doc', 'd', 'retired', -1, NULL);",
            gen = STALE_MODEL_GENERATIONS
        ),
    );

    let conn = open(&path).unwrap();

    let left: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM memory_vectors WHERE model = 'retired'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(left, 0);
    drop(conn);
    let _ = std::fs::remove_file(&path);
}
