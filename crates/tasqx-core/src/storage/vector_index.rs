//! The semantic index's tables and triggers (D196).

use rusqlite::{params, OptionalExtension, Transaction};

use super::stale_models::sweep_stale_models;
use crate::error::ApiError;

/// D196: the semantic index's tables and the triggers that keep it honest.
///
/// `memory_vectors`: a row is one chunk's vector for one doc or annotation
/// under one model (`vec` is [`crate::embed::BLOB_LEN`] bytes), or a single
/// sentinel row, `chunk` -1 and `vec` NULL, for an entry with no token the
/// model knows, so it is not re-embedded on every search. No text is stored.
///
/// The vector triggers only ever DELETE, and only in pure SQL: a trigger
/// cannot embed, and one calling a function registered on the connection
/// would make every older binary's write to `docs` or `annotations` fail. An
/// owner's rows go, under every model, when the text they were built from
/// changes or the row is deleted; `IS NOT` so an upsert that rewrites the
/// same text keeps them. An annotation's rows are keyed by the OLD id, so a
/// rekey (the D191 fold) drops them rather than leaving them under an id
/// nothing holds. Inserts do nothing: the search embeds what has no row
/// (`engine/vectors.rs`).
///
/// `memory_generation` is one counter the generation triggers bump on every
/// change a semantic list can see: a doc's or a note's text, id or scope, a
/// note's task, a task's project or id, a delete. A process keys its copy of
/// the vectors on it, so a timer, a token count or a tag leaves the copy warm
/// where `PRAGMA data_version` would have thrown it away, and a writer that
/// has never heard of vectors still bumps it. A task INSERT does not: a note
/// cannot exist before its task.
///
/// `memory_vector_models` records when each model last searched, in unix
/// seconds. Another model's rows are never deleted just for being another
/// model's — a CLI and an MCP server on different builds would delete each
/// other's work on every open — only once that model has not searched this
/// store for [`STALE_MODEL_SECS`]; a model with no record is never swept.
///
/// All of it runs inside [`prepare`]'s one `BEGIN IMMEDIATE` (D308), so two
/// processes opening one store at once cannot interleave the checks and the
/// DDL.
pub(super) fn migrate_vectors(tx: &Transaction) -> Result<(), ApiError> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS memory_vectors (
            kind     TEXT NOT NULL CHECK (kind IN ('doc', 'annotation')),
            owner_id TEXT NOT NULL,
            model    TEXT NOT NULL,
            chunk    INTEGER NOT NULL,
            vec      BLOB,
            PRIMARY KEY (kind, owner_id, model, chunk)
        ) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS memory_vector_models (
            model     TEXT PRIMARY KEY,
            last_used INTEGER NOT NULL,
            last_used_generation INTEGER NOT NULL DEFAULT 0
        ) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS memory_generation (
            id  INTEGER PRIMARY KEY CHECK (id = 1),
            gen INTEGER NOT NULL
        );
        INSERT OR IGNORE INTO memory_generation (id, gen) VALUES (1, 0);

        CREATE TRIGGER IF NOT EXISTS memory_vectors_docs_au AFTER UPDATE ON docs
        WHEN old.title IS NOT new.title OR old.search_body IS NOT new.search_body
            OR old.id IS NOT new.id BEGIN
            DELETE FROM memory_vectors WHERE kind = 'doc' AND owner_id = old.id;
        END;
        CREATE TRIGGER IF NOT EXISTS memory_vectors_docs_ad AFTER DELETE ON docs BEGIN
            DELETE FROM memory_vectors WHERE kind = 'doc' AND owner_id = old.id;
        END;
        CREATE TRIGGER IF NOT EXISTS memory_vectors_annotations_au AFTER UPDATE ON annotations
        WHEN old.body IS NOT new.body OR old.id IS NOT new.id
            OR old.removed IS NOT new.removed BEGIN
            DELETE FROM memory_vectors WHERE kind = 'annotation' AND owner_id = old.id;
        END;
        CREATE TRIGGER IF NOT EXISTS memory_vectors_annotations_ad AFTER DELETE ON annotations
        BEGIN
            DELETE FROM memory_vectors WHERE kind = 'annotation' AND owner_id = old.id;
        END;

        CREATE TRIGGER IF NOT EXISTS memory_generation_docs_ai AFTER INSERT ON docs BEGIN
            UPDATE memory_generation SET gen = gen + 1 WHERE id = 1;
        END;
        CREATE TRIGGER IF NOT EXISTS memory_generation_docs_au AFTER UPDATE ON docs
        WHEN old.id IS NOT new.id OR old.title IS NOT new.title
            OR old.search_body IS NOT new.search_body OR old.project IS NOT new.project BEGIN
            UPDATE memory_generation SET gen = gen + 1 WHERE id = 1;
        END;
        CREATE TRIGGER IF NOT EXISTS memory_generation_docs_ad AFTER DELETE ON docs BEGIN
            UPDATE memory_generation SET gen = gen + 1 WHERE id = 1;
        END;
        CREATE TRIGGER IF NOT EXISTS memory_generation_annotations_ai
        AFTER INSERT ON annotations BEGIN
            UPDATE memory_generation SET gen = gen + 1 WHERE id = 1;
        END;
        CREATE TRIGGER IF NOT EXISTS memory_generation_annotations_au
        AFTER UPDATE ON annotations
        WHEN old.id IS NOT new.id OR old.task_id IS NOT new.task_id
            OR old.body IS NOT new.body OR old.removed IS NOT new.removed BEGIN
            UPDATE memory_generation SET gen = gen + 1 WHERE id = 1;
        END;
        CREATE TRIGGER IF NOT EXISTS memory_generation_annotations_ad
        AFTER DELETE ON annotations BEGIN
            UPDATE memory_generation SET gen = gen + 1 WHERE id = 1;
        END;
        CREATE TRIGGER IF NOT EXISTS memory_generation_tasks_au AFTER UPDATE ON tasks
        WHEN old.id IS NOT new.id OR old.project IS NOT new.project BEGIN
            UPDATE memory_generation SET gen = gen + 1 WHERE id = 1;
        END;
        CREATE TRIGGER IF NOT EXISTS memory_generation_tasks_ad AFTER DELETE ON tasks BEGIN
            UPDATE memory_generation SET gen = gen + 1 WHERE id = 1;
        END;",
    )?;
    // #838 review: the first cut of `memory_vectors_docs_au` did not fire on
    // an id change, and `IF NOT EXISTS` keeps that one on a store it made.
    // Replaced only when it is that old text, so an open rewrites no schema.
    let docs_au: Option<String> = tx
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'trigger' AND name = 'memory_vectors_docs_au'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    if docs_au.is_some_and(|sql| !sql.contains("old.id IS NOT new.id")) {
        tx.execute_batch(
            "DROP TRIGGER memory_vectors_docs_au;
             CREATE TRIGGER memory_vectors_docs_au AFTER UPDATE ON docs
             WHEN old.title IS NOT new.title OR old.search_body IS NOT new.search_body
                 OR old.id IS NOT new.id BEGIN
                 DELETE FROM memory_vectors WHERE kind = 'doc' AND owner_id = old.id;
             END;",
        )?;
    }
    let now = crate::clock::now().as_second();
    // Another model's row is never rewritten here: a `last_used` ahead of
    // this clock may be the other process's correct clock against a wrong
    // one here, and rewriting it would let the next open with a sane clock
    // sweep a model still in use. Ahead of now counts as fresh — only a
    // `last_used` older than the cutoff is stale (#838).
    // An earlier build of #837 left this partial index and wrote vectors
    // without recording their model. Its presence marks such a store: the
    // one scan of `memory_vectors` records every model found there as used
    // now, so the seven-day rule sweeps it later rather than never.
    let obsolete_index: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master \
         WHERE type = 'index' AND name = 'memory_vectors_foreign_model')",
        [],
        |r| r.get(0),
    )?;
    // #838: a store from before `last_used_generation` gains it at the
    // current generation, so the upgrade itself sweeps no model.
    let generation: i64 =
        tx.query_row("SELECT gen FROM memory_generation WHERE id = 1", [], |r| {
            r.get(0)
        })?;
    let has_generation: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info('memory_vector_models') \
         WHERE name = 'last_used_generation')",
        [],
        |r| r.get(0),
    )?;
    if !has_generation {
        tx.execute_batch(
            "ALTER TABLE memory_vector_models \
             ADD COLUMN last_used_generation INTEGER NOT NULL DEFAULT 0;",
        )?;
        tx.execute(
            "UPDATE memory_vector_models SET last_used_generation = ?1",
            params![generation],
        )?;
    }
    if obsolete_index {
        tx.execute(
            "INSERT OR IGNORE INTO memory_vector_models (model, last_used, last_used_generation) \
             SELECT DISTINCT model, ?1, ?2 FROM memory_vectors",
            params![now, generation],
        )?;
        tx.execute_batch("DROP INDEX memory_vectors_foreign_model;")?;
    }
    sweep_stale_models(tx, now)?;
    Ok(())
}
