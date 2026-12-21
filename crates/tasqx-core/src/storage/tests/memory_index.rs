//! Upgrading the `docs` table and the full-text indexes.

use super::*;

/// #128: a store built before the porter tokenizer landed has `docs_fts`
/// and `annotations_fts` without `tokenize='porter unicode61'` — opening
/// it must drop + recreate both indexes onto the new tokenizer AND
/// rebuild them from the content tables that are the only thing
/// migrated, since a virtual table's module arguments cannot be ALTERed.
/// Simulated by hand-building the pre-#128 shape (the exact DDL this
/// migration replaced) and inserting a row through it directly — the
/// migration path this exercises runs on a real upgrade, where the row
/// already exists before the binary that knows about porter ever opens
/// the file.
#[test]
fn migration_adds_the_porter_tokenizer_to_a_legacy_fts5_index_and_rebuilds_it() {
    let conn = Connection::open_in_memory().unwrap();
    configure(&conn).unwrap();
    // The pre-#128 memory schema: no `tokenize=`, so unicode61's default
    // exact-token matching is all a query gets.
    conn.execute_batch(
        r#"
            CREATE TABLE docs (
                id       TEXT PRIMARY KEY,
                source   TEXT,
                title    TEXT NOT NULL,
                body     TEXT NOT NULL,
                created  TEXT NOT NULL,
                modified TEXT NOT NULL
            );
            CREATE VIRTUAL TABLE docs_fts USING fts5(
                title, body, content='docs', content_rowid='rowid'
            );
            CREATE TRIGGER docs_fts_ai AFTER INSERT ON docs BEGIN
                INSERT INTO docs_fts(rowid, title, body) VALUES (new.rowid, new.title, new.body);
            END;
            CREATE TABLE tasks (
                id TEXT PRIMARY KEY, short_id INTEGER NOT NULL UNIQUE, title TEXT NOT NULL,
                status TEXT NOT NULL, priority TEXT, project TEXT, due TEXT, scheduled TEXT,
                wait TEXT, estimate TEXT, recurrence TEXT, urgency REAL NOT NULL DEFAULT 0,
                active_since TEXT, tracked_seconds INTEGER NOT NULL DEFAULT 0,
                rev INTEGER NOT NULL DEFAULT 0, created TEXT NOT NULL, modified TEXT NOT NULL,
                completed TEXT
            );
            CREATE TABLE annotations (
                id TEXT PRIMARY KEY, task_id TEXT NOT NULL, body TEXT NOT NULL, created TEXT NOT NULL
            );
            CREATE VIRTUAL TABLE annotations_fts USING fts5(
                body, content='annotations', content_rowid='rowid'
            );
            CREATE TRIGGER annotations_fts_ai AFTER INSERT ON annotations BEGIN
                INSERT INTO annotations_fts(rowid, body) VALUES (new.rowid, new.body);
            END;
            "#,
    )
    .unwrap();
    conn.execute(
        "INSERT INTO docs (id, source, title, body, created, modified) \
         VALUES ('d1', NULL, 'PR checklist', 'review the diff before merging', 't', 't')",
        [],
    )
    .unwrap();

    migrate_in_tx(&conn).unwrap();

    let sql: String = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type='table' AND name='docs_fts'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        sql.contains("porter"),
        "docs_fts must be recreated onto the porter tokenizer: {sql}"
    );
    let ann_sql: String = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type='table' AND name='annotations_fts'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        ann_sql.contains("porter"),
        "annotations_fts must be recreated onto the porter tokenizer: {ann_sql}"
    );

    // The pre-existing row must still be searchable at all (the rebuild
    // actually ran), and now by STEM, not just exact spelling.
    let stemmed_hit: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM docs_fts WHERE docs_fts MATCH 'reviewing'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        stemmed_hit, 1,
        "a doc migrated from a pre-porter index must be found by a stemmed query"
    );

    // Re-running the migration on an already-porter store must be a no-op
    // that does not choke on its own idempotence guard.
    migrate_in_tx(&conn).unwrap();
    let sql_again: String = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type='table' AND name='docs_fts'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        sql, sql_again,
        "a second migrate() must not touch a store already on porter"
    );
}

/// Task #12/D135: a store written by code that predates `docs.search_body`
/// entirely has none — `docs_fts`'s content column no longer even
/// exists there. `migrate()` must add it and backfill it from `body` so
/// `memory.search`'s FTS5 `snippet()` (external-content, so it reads
/// `docs.search_body` straight from the row) stops leaking a leading
/// fence's `---` and raw `key: value` lines — WITHOUT ever touching
/// `docs.body` itself, unlike this fix's first cut (review finding):
/// `memory.get`/`memory show`/`store.export` must all still see the doc
/// exactly as written.
///
/// Simulated the same way the porter-tokenizer migration above is: the
/// pre-migration schema (no `search_body` column, `docs_fts` still
/// declared over `body`) is hand-built and a row inserted directly,
/// exactly as an old binary's write would have landed before this column
/// existed.
#[test]
fn migration_backfills_search_body_and_leaves_the_stored_body_alone() {
    let conn = Connection::open_in_memory().unwrap();
    configure(&conn).unwrap();
    conn.execute_batch(
        r#"
            CREATE TABLE docs (
                id       TEXT PRIMARY KEY,
                source   TEXT,
                title    TEXT NOT NULL,
                body     TEXT NOT NULL,
                created  TEXT NOT NULL,
                modified TEXT NOT NULL
            );
            CREATE VIRTUAL TABLE docs_fts USING fts5(
                title, body, content='docs', content_rowid='rowid', tokenize='porter unicode61'
            );
            CREATE TRIGGER docs_fts_ai AFTER INSERT ON docs BEGIN
                INSERT INTO docs_fts(rowid, title, body) VALUES (new.rowid, new.title, new.body);
            END;
            CREATE TRIGGER docs_fts_ad AFTER DELETE ON docs BEGIN
                INSERT INTO docs_fts(docs_fts, rowid, title, body)
                    VALUES ('delete', old.rowid, old.title, old.body);
            END;
            CREATE TRIGGER docs_fts_au AFTER UPDATE ON docs BEGIN
                INSERT INTO docs_fts(docs_fts, rowid, title, body)
                    VALUES ('delete', old.rowid, old.title, old.body);
                INSERT INTO docs_fts(rowid, title, body) VALUES (new.rowid, new.title, new.body);
            END;
            CREATE TABLE annotations (
                id TEXT PRIMARY KEY, task_id TEXT NOT NULL, body TEXT NOT NULL, created TEXT NOT NULL
            );
            CREATE VIRTUAL TABLE annotations_fts USING fts5(
                body, content='annotations', content_rowid='rowid', tokenize='porter unicode61'
            );
            "#,
    )
    .unwrap();
    let raw_body = "---\ndescription: How an SDK release is cut\n---\nCut the branch.";
    conn.execute(
        "INSERT INTO docs (id, source, title, body, created, modified) \
         VALUES ('d1', NULL, 'release-process', ?1, 't', 't')",
        params![raw_body],
    )
    .unwrap();

    // Re-running migrate() is exactly what the next `tasqx` open does on
    // this same file — the path an upgrade actually takes.
    migrate_in_tx(&conn).unwrap();

    let body: String = conn
        .query_row("SELECT body FROM docs WHERE id = 'd1'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        body, raw_body,
        "the stored body must stay exactly what was written"
    );

    let search_body: String = conn
        .query_row("SELECT search_body FROM docs WHERE id = 'd1'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert!(
        !search_body.contains("---"),
        "the derived search text must not fence: {search_body:?}"
    );
    assert!(
        search_body.contains("description  How an SDK release is cut"),
        "the description survives as prose in the index text: {search_body:?}"
    );

    // The index must read the backfilled column, not just the row: a
    // query for a word that lived only in the frontmatter must still
    // resolve, and its snippet must be clean.
    let snip: String = conn
        .query_row(
            "SELECT snippet(docs_fts, 1, '', '', '…', 12) FROM docs_fts \
             WHERE docs_fts MATCH 'SDK'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        !snip.contains("---"),
        "the reindexed snippet still fences: {snip:?}"
    );

    // The index's text column keeps the name D41 gave it, so a raw
    // `body:` column filter still resolves after the upgrade.
    let by_column: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM docs_fts WHERE docs_fts MATCH 'body:SDK'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(by_column, 1, "`body:` must still name the text column");

    // A store already migrated must not be touched again.
    migrate_in_tx(&conn).unwrap();
    let body_again: String = conn
        .query_row("SELECT body FROM docs WHERE id = 'd1'", [], |r| r.get(0))
        .unwrap();
    let search_body_again: String = conn
        .query_row("SELECT search_body FROM docs WHERE id = 'd1'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(body, body_again, "a third migrate() must be a no-op here");
    assert_eq!(search_body, search_body_again);
}

/// #101/D156: a store written before `docs.standing` existed must gain the
/// column on the way in, with every doc already in it reading back as NOT
/// standing — a migration that promoted existing docs would put a store's
/// whole memory into every session at once.
///
/// Driven through `memory.get`/`memory.update` rather than through SQL,
/// because the column landing and the engine being able to read and flip
/// it on an upgraded row are two different claims, and only the second is
/// what an agent on a real (upgraded) store experiences.
///
/// File-backed, unlike the in-memory fixtures above: the upgrade path IS a
/// close and a reopen — `Engine::open` is what runs `migrate` — and an
/// in-memory store does not survive one.
#[test]
fn migration_adds_standing_and_leaves_an_existing_doc_not_standing() {
    use serde_json::json;

    let path = std::env::temp_dir()
        .join(format!(
            "tasqx-standing-migration-{}-{}.db",
            std::process::id(),
            crate::clock::uuid_v7()
        ))
        .to_string_lossy()
        .into_owned();
    // A UUID because `memory.get` refuses any other shape before it ever
    // asks the store (#229 item 4).
    let id = crate::clock::uuid_v7().to_string();
    {
        let conn = Connection::open(&path).unwrap();
        configure(&conn).unwrap();
        // The pre-#101 `docs` shape: every column this one arrived next
        // to, and no `standing`.
        conn.execute_batch(
            "CREATE TABLE docs (
                    id         TEXT PRIMARY KEY,
                    source     TEXT,
                    title      TEXT NOT NULL,
                    body       TEXT NOT NULL,
                    created    TEXT NOT NULL,
                    modified   TEXT NOT NULL,
                    project    TEXT,
                    rev        INTEGER NOT NULL DEFAULT 0,
                    search_body TEXT NOT NULL DEFAULT ''
                );",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO docs (id, source, title, body, created, modified) \
             VALUES (?1, NULL, 'the ruling', 'reinstall after merging', 't', 't')",
            params![id],
        )
        .unwrap();
    }

    let e = crate::Engine::open(&path).unwrap();
    let before = e.memory_get(&json!({ "id": id })).unwrap();
    assert_eq!(
        before["standing"],
        json!(false),
        "a doc that predates the column must read back as ordinary memory: {before}"
    );

    let flipped = e
        .memory_update(&json!({ "id": id, "standing": true }))
        .expect("the upgraded row takes the flag");
    assert_eq!(flipped["standing"], json!(true));
    let after = e.memory_get(&json!({ "id": id })).unwrap();
    assert_eq!(
        after["standing"],
        json!(true),
        "the flip must be what the store now holds, not only what the update echoed: {after}"
    );

    drop(e);
    let _ = std::fs::remove_file(&path);
}

/// #788/D180: a store written before `docs.origin_path`/`origin_mtime`/
/// `origin_size` existed gains all three, and the docs already in it read
/// back with no origin at all — NULL, not a zero mtime or an empty path.
/// The freshness check these feed (#789) branches on exactly that
/// difference: a doc nobody imported from a file has nothing to compare
/// against, and a migration that invented a value would make every legacy
/// doc look like a file that had since changed.
#[test]
fn migration_adds_the_origin_columns_as_null_on_an_existing_doc() {
    let conn = Connection::open_in_memory().unwrap();
    configure(&conn).unwrap();
    // The pre-#788 `docs` shape: every column the three arrived next to,
    // and no origin.
    conn.execute_batch(
        "CREATE TABLE docs (
                id          TEXT PRIMARY KEY,
                source      TEXT,
                title       TEXT NOT NULL,
                body        TEXT NOT NULL,
                created     TEXT NOT NULL,
                modified    TEXT NOT NULL,
                project     TEXT,
                rev         INTEGER NOT NULL DEFAULT 0,
                search_body TEXT NOT NULL DEFAULT '',
                standing    INTEGER NOT NULL DEFAULT 0
            );",
    )
    .unwrap();
    conn.execute_batch(
        "INSERT INTO docs (id, source, title, body, created, modified) \
         VALUES ('d1', 'docs/a.md', 'the ruling', 'reinstall after merging', 't', 't');",
    )
    .unwrap();

    migrate_in_tx(&conn).unwrap();

    let origin: (Option<String>, Option<i64>, Option<i64>) = conn
        .query_row(
            "SELECT origin_path, origin_mtime, origin_size FROM docs WHERE id = 'd1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        origin,
        (None, None, None),
        "an existing doc must gain the columns with no origin invented for it"
    );
}

/// D174 (task #85): `docs.source` is a doc's identity, backed by a partial
/// UNIQUE index — but a store written before it can already hold two rows
/// on one source. The migration must resolve them WITHOUT deleting
/// anything: the most recently modified row keeps the source, the older
/// ones keep their title and body with the source cleared, and only then
/// does the index go on.
#[test]
fn migration_resolves_duplicate_doc_sources_and_adds_the_unique_index() {
    let conn = Connection::open_in_memory().unwrap();
    configure(&conn).unwrap();
    migrate_in_tx(&conn).unwrap();
    // The pre-D174 shape: every column, no index on `source`.
    conn.execute_batch("DROP INDEX IF EXISTS idx_docs_source;")
        .unwrap();
    // `newest`'s whole-second stamp against `mid`'s trimmed fraction is
    // the D142 trap: as raw text `...10Z` sorts ABOVE `...10.5Z`.
    for (id, source, modified) in [
        ("old", Some("deploy.md"), "2026-09-01T09:00:00Z"),
        ("newest", Some("deploy.md"), "2026-09-10T10:00:11Z"),
        ("mid", Some("deploy.md"), "2026-09-10T10:00:10.5Z"),
        ("alone", Some("other.md"), "2026-09-01T09:00:00Z"),
        ("loose", None, "2026-09-01T09:00:00Z"),
        // An empty source is no identity (D174): both keep their `""`.
        ("empty1", Some(""), "2026-09-01T09:00:00Z"),
        ("empty2", Some(""), "2026-09-02T09:00:00Z"),
    ] {
        conn.execute(
            "INSERT INTO docs (id, source, title, body, created, modified) \
             VALUES (?1, ?2, ?1, 'body of ' || ?1, 't', ?3)",
            params![id, source, modified],
        )
        .unwrap();
    }

    migrate_in_tx(&conn).unwrap();

    let rows: Vec<(String, Option<String>, String)> = conn
        .prepare("SELECT id, source, body FROM docs ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let src = |id: &str| rows.iter().find(|r| r.0 == id).unwrap().1.clone();
    assert_eq!(rows.len(), 7, "nothing may be deleted: {rows:?}");
    assert_eq!(src("empty1").as_deref(), Some(""), "{rows:?}");
    assert_eq!(src("empty2").as_deref(), Some(""), "{rows:?}");
    assert_eq!(src("newest").as_deref(), Some("deploy.md"), "{rows:?}");
    assert_eq!(src("mid"), None, "{rows:?}");
    assert_eq!(src("old"), None, "{rows:?}");
    assert_eq!(src("alone").as_deref(), Some("other.md"), "{rows:?}");
    assert!(
        rows.iter().all(|r| r.2 == format!("body of {}", r.0)),
        "every body must survive: {rows:?}"
    );

    let dup = conn.execute(
        "INSERT INTO docs (id, source, title, body, created, modified) \
         VALUES ('late', 'deploy.md', 't', 'b', 't', 't')",
        [],
    );
    assert!(dup.is_err(), "the index must refuse a second holder");
    conn.execute(
        "INSERT INTO docs (id, source, title, body, created, modified) \
         VALUES ('loose2', NULL, 't', 'b', 't', 't')",
        [],
    )
    .expect("the index is partial: many docs may have no source");
    conn.execute(
        "INSERT INTO docs (id, source, title, body, created, modified) \
         VALUES ('empty3', '', 't', 'b', 't', 't')",
        [],
    )
    .expect("nor is an empty source an identity");

    migrate_in_tx(&conn).expect("the migration is idempotent");
}

/// A YAML list item or a folded block scalar's continuation line has no
/// `:` — the exact case a review finding caught the first cut of this fix
/// dropping entirely, silently un-finding a doc by any word that lived
/// only in one. `migrate()`'s backfill must carry those words into
/// `search_body` too.
#[test]
fn migration_backfill_keeps_a_frontmatter_list_items_words_searchable() {
    let conn = Connection::open_in_memory().unwrap();
    configure(&conn).unwrap();
    migrate_in_tx(&conn).unwrap();
    // A direct INSERT that omits `search_body`, landing it at its `''`
    // default — the same shape an old binary's write (or a hand-restored
    // row) takes against a store this code has already upgraded once.
    conn.execute(
        "INSERT INTO docs (id, source, title, body, created, modified) \
         VALUES ('d1', NULL, 'runbook', \
         '---\ntags:\n  - deploy\n  - kubernetes\n---\nRoll out the change.', 't', 't')",
        [],
    )
    .unwrap();

    migrate_in_tx(&conn).unwrap();

    let body: String = conn
        .query_row("SELECT body FROM docs WHERE id = 'd1'", [], |r| r.get(0))
        .unwrap();
    assert!(body.contains("---"), "the stored body must stay untouched");

    let hit: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM docs_fts WHERE docs_fts MATCH 'kubernetes'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        hit, 1,
        "a word that lived only inside a frontmatter list must still be found"
    );
}

/// A store opened by a build whose `docs_fts` declared its text column
/// `search_body` straight over `docs` must be moved onto the `body`
/// column that reads it through `docs_search`, or a raw `body:` filter
/// stays broken on exactly the stores that ran that build.
#[test]
fn migration_moves_a_search_body_column_index_back_to_body() {
    let conn = Connection::open_in_memory().unwrap();
    configure(&conn).unwrap();
    migrate_in_tx(&conn).unwrap();
    conn.execute_batch(
        r#"
            DROP TRIGGER docs_fts_ai; DROP TRIGGER docs_fts_ad; DROP TRIGGER docs_fts_au;
            DROP TABLE docs_fts;
            CREATE VIRTUAL TABLE docs_fts USING fts5(
                title, search_body, content='docs', content_rowid='rowid',
                tokenize='porter unicode61'
            );
            CREATE TRIGGER docs_fts_ai AFTER INSERT ON docs BEGIN
                INSERT INTO docs_fts(rowid, title, search_body)
                    VALUES (new.rowid, new.title, new.search_body);
            END;
            "#,
    )
    .unwrap();
    conn.execute(
        "INSERT INTO docs (id, source, title, body, search_body, created, modified) \
         VALUES ('d1', NULL, 'runbook', 'Cut the release.', 'Cut the release.', 't', 't')",
        [],
    )
    .unwrap();

    migrate_in_tx(&conn).unwrap();

    let hit: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM docs_fts WHERE docs_fts MATCH 'body:release'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(hit, 1);
    // And a write after the upgrade goes through the recreated triggers.
    conn.execute(
        "UPDATE docs SET search_body = 'Tag it.' WHERE id = 'd1'",
        [],
    )
    .unwrap();
    let tagged: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM docs_fts WHERE docs_fts MATCH 'body:tag'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tagged, 1);
}
