//! What the store holds for the current model, and which entries it lacks.

use std::collections::HashMap;
use std::sync::Arc;

use rusqlite::{params, Connection};

use super::cache::{Entry, Shared};
use super::rank::Kind;
use crate::embed::{StoredVector, MODEL_ID};

/// An entry that could hold vectors, as [`Owners::read`] scans it.
struct Owner {
    /// Its place in the scan, so what is missing is embedded in the order
    /// the table reads.
    seq: usize,
    /// Its row in its table, where a missing entry's text is read.
    rowid: i64,
    /// An annotation's task, as an index into [`Owners::tasks`].
    task: Option<usize>,
    /// Docs always; a note only when its body is not empty.
    embeddable: bool,
    /// Whether the current model has a row for it, a sentinel included.
    stored: bool,
}

/// Every doc, every live note whose task exists, and those tasks, each read
/// by one plain scan and joined here. A join in SQL reads a row of the
/// joined table at random per vector, which on a store larger than the page
/// cache costs ten times the scans (task #14).
struct Owners {
    /// `(id, project)` of every task.
    tasks: Vec<(Shared, Option<Shared>)>,
    /// id → `(project, owner)`.
    docs: HashMap<String, (Option<Shared>, Owner)>,
    notes: HashMap<String, Owner>,
}

impl Owners {
    fn read(conn: &Connection) -> rusqlite::Result<Owners> {
        let mut docs = HashMap::new();
        let mut stmt = conn.prepare("SELECT id, project, rowid FROM docs")?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let owner = Owner {
                seq: docs.len(),
                rowid: r.get(2)?,
                task: None,
                embeddable: true,
                stored: false,
            };
            let project: Option<String> = r.get(1)?;
            docs.insert(r.get(0)?, (project.map(Shared::from), owner));
        }
        let mut tasks = Vec::new();
        let mut task_ix: HashMap<Shared, usize> = HashMap::new();
        let mut stmt = conn.prepare("SELECT id, project FROM tasks")?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let id = Shared::from(r.get_ref(0)?.as_str()?);
            let project: Option<String> = r.get(1)?;
            task_ix.insert(Arc::clone(&id), tasks.len());
            tasks.push((id, project.map(Shared::from)));
        }
        let mut notes = HashMap::new();
        let mut stmt = conn.prepare(
            "SELECT id, task_id, body <> '', rowid FROM annotations WHERE removed IS NULL",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            // A note whose task row is gone is no entry: nothing joins it.
            let Some(&task) = task_ix.get(r.get_ref(1)?.as_str()?) else {
                continue;
            };
            let owner = Owner {
                seq: notes.len(),
                rowid: r.get(3)?,
                task: Some(task),
                embeddable: r.get(2)?,
                stored: false,
            };
            notes.insert(r.get(0)?, owner);
        }
        Ok(Owners { tasks, docs, notes })
    }

    /// The entries with no row under the current model, docs first, each
    /// kind in scan order.
    fn missing(&self) -> Vec<Missing> {
        let mut docs: Vec<(&String, &Option<Shared>, &Owner)> = self
            .docs
            .iter()
            .filter(|(_, (_, o))| !o.stored)
            .map(|(id, (p, o))| (id, p, o))
            .collect();
        docs.sort_by_key(|(_, _, o)| o.seq);
        let mut notes: Vec<(&String, &Owner)> = self
            .notes
            .iter()
            .filter(|(_, o)| !o.stored && o.embeddable)
            .collect();
        notes.sort_by_key(|(_, o)| o.seq);
        let docs = docs.into_iter().map(|(id, p, o)| {
            let (project, task_id) = scope(&self.tasks, o, p.as_ref());
            Missing {
                kind: Kind::Doc,
                owner_id: id.clone(),
                rowid: o.rowid,
                project,
                task_id,
            }
        });
        let notes = notes.into_iter().map(|(id, o)| {
            let (project, task_id) = scope(&self.tasks, o, None);
            Missing {
                kind: Kind::Annotation,
                owner_id: id.clone(),
                rowid: o.rowid,
                project,
                task_id,
            }
        });
        docs.chain(notes).collect()
    }
}

/// An entry's project and, for an annotation, its task: a doc's own
/// project, or the project of the note's task.
fn scope(
    tasks: &[(Shared, Option<Shared>)],
    owner: &Owner,
    doc_project: Option<&Shared>,
) -> (Option<Shared>, Option<Shared>) {
    match owner.task {
        Some(t) => {
            let (id, project) = &tasks[t];
            (project.clone(), Some(Arc::clone(id)))
        }
        None => (doc_project.cloned(), None),
    }
}

/// An entry with no row under the current model, before its text is read.
pub(super) struct Missing {
    pub(super) kind: Kind,
    pub(super) owner_id: String,
    pub(super) rowid: i64,
    pub(super) project: Option<Shared>,
    pub(super) task_id: Option<Shared>,
}

/// What the store holds for the current model, read in one pass: every
/// vector whose owner still exists, grouped by owner, and every entry that
/// has no row at all. Without the index's tables, every entry is missing.
pub(super) struct Stored {
    pub(super) entries: Vec<Entry>,
    pub(super) missing: Vec<Missing>,
}

pub(super) fn read_stored(conn: &Connection, indexed: bool) -> rusqlite::Result<Stored> {
    let mut owners = Owners::read(conn)?;
    let mut entries: Vec<Entry> = Vec::with_capacity(owners.docs.len() + owners.notes.len());
    if indexed {
        // The primary key's order, so an owner's rows are adjacent without a
        // sort; adding `chunk` sorted every blob, and [`best`] does not read
        // the order of an entry's chunks.
        let mut stmt = conn.prepare(
            "SELECT kind, owner_id, chunk, vec FROM memory_vectors WHERE model = ?1 \
             ORDER BY kind, owner_id",
        )?;
        let mut rows = stmt.query(params![MODEL_ID])?;
        while let Some(r) = rows.next()? {
            let kind = match r.get_ref(0)?.as_str()? {
                "doc" => Kind::Doc,
                _ => Kind::Annotation,
            };
            let id = r.get_ref(1)?.as_str()?;
            let (owner, doc_project) = match kind {
                Kind::Doc => match owners.docs.get_mut(id) {
                    Some((p, o)) => (o, p.as_ref()),
                    None => continue,
                },
                Kind::Annotation => match owners.notes.get_mut(id) {
                    Some(o) => (o, None),
                    None => continue,
                },
            };
            owner.stored = true;
            let Some(blob) = r.get_ref(3)?.as_blob_or_null()? else {
                continue;
            };
            let Some(stored) = StoredVector::from_blob(blob) else {
                continue;
            };
            let chunk: i64 = r.get(2)?;
            match entries.last_mut() {
                Some(e) if e.kind == kind && e.owner_id == id => e.chunks.push((chunk, stored)),
                _ => {
                    let (project, task_id) = scope(&owners.tasks, owner, doc_project);
                    entries.push(Entry {
                        kind,
                        owner_id: id.to_string(),
                        project,
                        task_id,
                        chunks: vec![(chunk, stored)],
                    });
                }
            }
        }
    }
    let missing = owners.missing();
    Ok(Stored { entries, missing })
}

/// Every current-model vector whose owner still exists, grouped by owner.
pub(super) fn load(conn: &Connection, indexed: bool) -> rusqlite::Result<Vec<Entry>> {
    if !indexed {
        return Ok(Vec::new());
    }
    read_stored(conn, indexed).map(|s| s.entries)
}
