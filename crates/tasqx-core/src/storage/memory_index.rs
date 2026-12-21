//! The `docs` table and the full-text indexes over docs and annotations (D41).

use rusqlite::{OptionalExtension, Transaction};

use super::migrations::add_column_if_missing;
use super::search_body::backfill_search_body;
use crate::error::ApiError;

/// D41 memory subsystem: the `docs` table plus FTS5 indexes over `docs` and
/// `annotations`, kept in sync by triggers so no writer can forget the index.
///
/// The rebuild step matters for upgrades: a store that predates this migration
/// already holds annotation rows the brand-new index has never seen, and
/// external-content FTS5 reads its content table only when told to. Rebuilding
/// unconditionally would rescan every body on every open, so it runs only when
/// this call actually created the index — or, since #128, actually changed the
/// tokenizer.
///
/// Task #12/D135: `docs_fts`'s text column, still named `body`, reads
/// `docs.search_body` through the `docs_search` view rather than `docs.body`
/// itself — a derived, frontmatter-flattened copy ([`crate::frontmatter::flatten`])
/// that `memory.add`/`memory.update`/`memory.import`/`store.import` all keep
/// in step with `body` at write time. `body` stays exactly what was written
/// (`memory.get`, `memory show` and `store.export` all read it unchanged; a
/// `store.export`/`store.import` round-trip stays byte-for-byte), while the
/// INDEX reads text with a leading fence's `---` delimiters and raw
/// `key: value` lines turned into D121(e)'s `key  value` prose, so
/// `memory.search`'s FTS5 `snippet()` — which, being external-content, reads
/// its named column straight from the content table — never surfaces either.
/// A store written before this existed can hold a `docs.search_body` that is
/// stale or, on first open under this code, entirely absent; see the
/// backfill below.
pub(super) fn migrate_memory(tx: &Transaction) -> Result<(), ApiError> {
    // Inside `prepare`'s one transaction, with the gate, the DDL and the
    // rebuild (review finding): the gate below is "annotations_fts exists",
    // and the CREATE that makes it exist used to commit separately from the
    // rebuild it vouches for — a crash (or disk-full) between the two left
    // every pre-upgrade annotation silently unsearchable forever, because
    // every later open saw the table and skipped the backfill. SQLite DDL is
    // transactional, so rolling back the CREATEs makes the next open retry
    // from scratch.
    let fts_existed: bool = tx
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='annotations_fts'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .map(|n| n > 0)?;

    // #128: stemming, via SQLite FTS5's built-in porter tokenizer layered on
    // the default unicode61 one, so "review"/"reviewing"/"reviewed" match
    // each other without needing `raw:true`. A virtual table's module
    // arguments (its `tokenize=` clause) cannot be ALTERed — the only route
    // is dropping and recreating it, the same move
    // `add_dependency_foreign_keys_if_missing` makes for a constraint SQLite
    // has no ALTER for either. Checked against `sqlite_master.sql` rather
    // than assumed, so a store already on porter (including every fresh one
    // created by the CREATE below) is left alone.
    let docs_fts_sql: Option<String> = tx
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type='table' AND name='docs_fts'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let annotations_fts_sql: Option<String> = tx
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type='table' AND name='annotations_fts'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let docs_needs_porter = docs_fts_sql
        .as_deref()
        .is_some_and(|sql| !sql.contains("porter"));
    // D135: a store whose `docs_fts` still reads `docs` directly predates
    // the derived-column fix — it must be recreated onto the `docs_search`
    // view exactly as a tokenizer change forces a recreate, since a virtual
    // table's `content=` is no more ALTERable than its `tokenize=`. Keyed on
    // the content table, not a column name: the text column stays `body`
    // either way, because raw `body:` filters are part of the API (D41).
    let docs_needs_search_view = docs_fts_sql
        .as_deref()
        .is_some_and(|sql| sql.contains("content='docs'"));
    let docs_needs_recreate = docs_needs_porter || docs_needs_search_view;
    let annotations_needs_porter = annotations_fts_sql
        .as_deref()
        .is_some_and(|sql| !sql.contains("porter"));
    if docs_needs_recreate {
        // The TABLE and its TRIGGERs both name the old column: `DROP TABLE`
        // alone would leave `docs_fts_ai`/`ad`/`au` referencing a dropped
        // table (the next write to `docs` would fail with "no such table:
        // docs_fts"), and `CREATE TRIGGER IF NOT EXISTS` below would not
        // replace a same-named trigger that already exists, old body and
        // all — so the triggers must go too, unconditionally, not
        // conditionally on porter alone as before D135.
        tx.execute_batch(
            "DROP TABLE docs_fts; \
             DROP TRIGGER IF EXISTS docs_fts_ai; \
             DROP TRIGGER IF EXISTS docs_fts_ad; \
             DROP TRIGGER IF EXISTS docs_fts_au;",
        )?;
    }
    if annotations_needs_porter {
        tx.execute_batch("DROP TABLE annotations_fts;")?;
    }

    // The `docs` TABLE first, alone — deliberately split from the
    // `docs_fts`/trigger DDL below. `docs.search_body` must already hold
    // correct values (the backfill just after this) before ANY trigger that
    // reads `new.search_body`/`old.search_body` exists, or the very first
    // write through such a trigger fires a 'delete' for a rowid the
    // freshly-(re)created, still-empty `docs_fts` never held — confirmed as
    // an FTS5 "database disk image is malformed" error, not a graceful
    // no-op. Doing the column ALTERs and the backfill UPDATE here, before
    // `docs_fts`/its triggers exist at all in this transaction, means that
    // UPDATE fires no trigger and raises no such question.
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS docs (
            id       TEXT PRIMARY KEY,
            source   TEXT,
            title    TEXT NOT NULL,
            body     TEXT NOT NULL,
            created  TEXT NOT NULL,
            modified TEXT NOT NULL
        );",
    )?;

    // #134: optional project scoping, additive and nullable — a doc with no
    // project stays global rather than being forced onto a default.
    // #135: `rev` for `memory.update`'s optimistic-concurrency guard, the
    // exact shape `task.modify`'s `expected_rev` already uses. Both are
    // additive columns, so existing rows read back as unscoped/rev-0 rather
    // than breaking.
    add_column_if_missing(tx, "docs", "project", "TEXT")?;
    add_column_if_missing(tx, "docs", "rev", "INTEGER NOT NULL DEFAULT 0")?;
    // D135: `search_body` itself — additive, default `''`, same shape as
    // `project`/`rev` above.
    add_column_if_missing(tx, "docs", "search_body", "TEXT NOT NULL DEFAULT ''")?;
    // #101/D156: `standing` — a doc that belongs in every session of its
    // project (or of every project, when it has none) until it is retracted.
    // Additive and defaulted to 0, like the three above, so every doc on a
    // store written before this reads back as ordinary memory rather than
    // being promoted by a migration nobody asked for.
    add_column_if_missing(tx, "docs", "standing", "INTEGER NOT NULL DEFAULT 0")?;
    // #788: where an imported doc came from and what that file looked like
    // when it was read — the absolute path, its mtime in unix seconds and its
    // size in bytes. Nullable with NO default, unlike the four above: "this
    // doc has no origin file" is the truth for every doc `memory.add` ever
    // wrote and for every row a store already holds, and the freshness check
    // this feeds (#789) has to tell an unknown origin from a stale one. Only
    // `memory.import` sets them; `source` remains the identity (D174, D180).
    add_column_if_missing(tx, "docs", "origin_path", "TEXT")?;
    add_column_if_missing(tx, "docs", "origin_mtime", "INTEGER")?;
    add_column_if_missing(tx, "docs", "origin_size", "INTEGER")?;

    backfill_search_body(tx)?;

    tx.execute_batch(
        r#"
        -- External-content FTS: the index stores no second copy of the text;
        -- rows are joined back by rowid. Triggers are the only writers.
        -- `tokenize='porter unicode61'` (#128) stems each term through the
        -- unicode61 tokenizer before matching, so a plain AND-of-terms query
        -- still requires every word — just its STEM, not its exact spelling.
        -- D135: the index's text column keeps the name `body` (raw `body:`
        -- column filters are part of the API, D41) but reads
        -- `docs.search_body` — the derived, frontmatter-flattened text —
        -- through the `docs_search` view. External-content FTS5 resolves a
        -- content column by NAME, so the view's `search_body AS body` is
        -- what makes `snippet()` read the flattened copy while `docs.body`
        -- itself stays exactly what was written. By the time this table
        -- (and the triggers below) exist, `docs.search_body` is already
        -- correct for every row (see the backfill above) — the ordering
        -- that keeps a trigger's own 'delete' honest.
        CREATE VIEW IF NOT EXISTS docs_search AS
            SELECT rowid, title, search_body AS body FROM docs;
        CREATE VIRTUAL TABLE IF NOT EXISTS docs_fts USING fts5(
            title, body, content='docs_search', content_rowid='rowid',
            tokenize='porter unicode61'
        );
        CREATE TRIGGER IF NOT EXISTS docs_fts_ai AFTER INSERT ON docs BEGIN
            INSERT INTO docs_fts(rowid, title, body)
                VALUES (new.rowid, new.title, new.search_body);
        END;
        CREATE TRIGGER IF NOT EXISTS docs_fts_ad AFTER DELETE ON docs BEGIN
            INSERT INTO docs_fts(docs_fts, rowid, title, body)
                VALUES ('delete', old.rowid, old.title, old.search_body);
        END;
        CREATE TRIGGER IF NOT EXISTS docs_fts_au AFTER UPDATE ON docs BEGIN
            INSERT INTO docs_fts(docs_fts, rowid, title, body)
                VALUES ('delete', old.rowid, old.title, old.search_body);
            INSERT INTO docs_fts(rowid, title, body)
                VALUES (new.rowid, new.title, new.search_body);
        END;

        CREATE VIRTUAL TABLE IF NOT EXISTS annotations_fts USING fts5(
            body, content='annotations', content_rowid='rowid', tokenize='porter unicode61'
        );
        CREATE TRIGGER IF NOT EXISTS annotations_fts_ai AFTER INSERT ON annotations BEGIN
            INSERT INTO annotations_fts(rowid, body) VALUES (new.rowid, new.body);
        END;
        CREATE TRIGGER IF NOT EXISTS annotations_fts_ad AFTER DELETE ON annotations BEGIN
            INSERT INTO annotations_fts(annotations_fts, rowid, body)
                VALUES ('delete', old.rowid, old.body);
        END;
        CREATE TRIGGER IF NOT EXISTS annotations_fts_au AFTER UPDATE ON annotations BEGIN
            INSERT INTO annotations_fts(annotations_fts, rowid, body)
                VALUES ('delete', old.rowid, old.body);
            INSERT INTO annotations_fts(rowid, body) VALUES (new.rowid, new.body);
        END;
        "#,
    )?;

    if !fts_existed || docs_needs_recreate {
        tx.execute_batch("INSERT INTO docs_fts(docs_fts) VALUES('rebuild');")?;
    }
    if !fts_existed || annotations_needs_porter {
        tx.execute_batch("INSERT INTO annotations_fts(annotations_fts) VALUES('rebuild');")?;
    }

    // D174: `source` is a doc's identity, held by at most one row. A store
    // written before this may already have two on one source, so they are
    // resolved first — once, gated on the index being absent — without
    // deleting anything: the most recently modified row keeps the source and
    // the older ones keep their title and body with the source cleared. An
    // empty source is no identity, exactly like NULL: left out of both the
    // resolution and the index, and left stored as it is (#81 owns that).
    // `rtrim(modified, 'Z')` is `memory.list`'s own normalisation of a
    // trimmed-fraction stamp (D142's trap), `id` the tie-break. The UPDATE
    // runs after `docs_fts` and its triggers exist, so `docs_fts_au`
    // re-indexes each touched row with the same text it already had.
    let has_source_index: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master \
         WHERE type = 'index' AND name = 'idx_docs_source')",
        [],
        |r| r.get(0),
    )?;
    if !has_source_index {
        tx.execute_batch(
            "UPDATE docs SET source = NULL \
             WHERE source IS NOT NULL AND source <> '' AND id <> ( \
                 SELECT d.id FROM docs d WHERE d.source = docs.source \
                 ORDER BY rtrim(d.modified, 'Z') DESC, d.id DESC LIMIT 1); \
             CREATE UNIQUE INDEX idx_docs_source ON docs(source) \
                 WHERE source IS NOT NULL AND source <> '';",
        )?;
    }
    Ok(())
}
