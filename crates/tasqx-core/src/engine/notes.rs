//! D241: quick-capture notes — an idea, a URL to read later, a line of
//! brainstorm — kept apart from the work and the knowledge.
//!
//! Not a task, so nothing here scores urgency or shows in `@working` or a
//! report; not a D238 proposal, which is a task awaiting acceptance; not a
//! memory doc, so `memory.search` never hands an agent a throwaway line as
//! knowledge. `note.promote` is the one door from here into either of those.

use serde::Serialize;

use super::memory::{insert_new_doc, NewDoc};
use super::*;
use crate::storage::alloc_note_short_id;

/// The statuses a note can hold.
pub const NOTE_STATUSES: [&str; 2] = ["open", "archived"];

/// `note.list`'s `status` vocabulary. **First entry is the default.**
pub const NOTE_LIST_STATUSES: [&str; 3] = ["open", "archived", "all"];

/// What `note.promote` can turn a note into.
pub const NOTE_PROMOTE_TARGETS: [&str; 2] = ["task", "memory"];

/// The longest title `note.promote` derives from a body, in characters,
/// before the `…` that says it was cut.
const NOTE_TITLE_CHARS: usize = 80;

/// The stored columns, then the derived short id of the task `promoted_to`
/// names, read in this store so a merge that renumbered it reads right.
const NOTE_COLS: &str =
    "id, short_id, body, project, status, promoted_to, created, modified, rev, \
     (SELECT t.short_id FROM tasks t WHERE substr(notes.promoted_to, 1, 5) = 'task:' \
     AND t.id = substr(notes.promoted_to, 6))";

/// Whether a body carries a web link. Derived on every read and never
/// stored; `note.list {links: true}` asks SQL the same question.
fn note_has_links(body: &str) -> bool {
    body.contains("http://") || body.contains("https://")
}

/// One note as every `note.*` method answers it.
#[derive(Debug, Serialize)]
pub struct Note {
    /// The note's uuid.
    pub id: String,
    /// The note's own short id, counted apart from tasks.
    pub short_id: i64,
    /// Whether the whole body holds an `http://` or `https://` link.
    pub has_links: bool,
    /// The body, or its first `max_body_bytes` when cut (D148).
    pub body: String,
    /// The whole body's length in bytes; present only when `body` was cut.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_bytes: Option<usize>,
    /// `true`, present only when `body` was cut.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub body_truncated: bool,
    /// The project the note is filed under, if any.
    pub project: Option<String>,
    /// `open` or `archived`.
    pub status: String,
    /// `task:<uuid>` or `memory:<uuid>` once promoted.
    pub promoted_to: Option<String>,
    /// When the note was taken.
    pub created: String,
    /// When the note last changed.
    pub modified: String,
    /// The note's revision, for `expected_rev`.
    #[serde(rename = "_rev")]
    pub rev: i64,
    /// The short id of the task `promoted_to` names, read in this store.
    pub promoted_task_short_id: Option<i64>,
}

impl Note {
    /// One `SELECT {NOTE_COLS}` row.
    fn from_row(r: &rusqlite::Row) -> rusqlite::Result<Note> {
        let body: String = r.get(2)?;
        Ok(Note {
            id: r.get(0)?,
            short_id: r.get(1)?,
            has_links: note_has_links(&body),
            body,
            body_bytes: None,
            body_truncated: false,
            project: r.get(3)?,
            status: r.get(4)?,
            promoted_to: r.get(5)?,
            created: r.get(6)?,
            modified: r.get(7)?,
            rev: r.get(8)?,
            promoted_task_short_id: r.get(9)?,
        })
    }

    /// D148's cut on a read's body (D241 addendum), or the note whole on `None`.
    fn capped(mut self, cap: Option<u64>) -> Note {
        let (body, cut_from) = super::task::cut_body(self.body, cap);
        self.body = body;
        self.body_bytes = cut_from;
        self.body_truncated = cut_from.is_some();
        self
    }
}

/// `note.list`'s answer: a D70 page.
#[derive(Debug, Serialize)]
pub struct NotePage {
    /// How many notes this page holds.
    pub count: usize,
    /// How many notes match, across every page.
    pub total: i64,
    /// The `offset` of the next page; `null` on the last.
    pub next_offset: Option<i64>,
    /// The page, newest first.
    pub notes: Vec<Note>,
}

/// `note.remove`'s answer.
#[derive(Debug, Serialize)]
pub struct NoteRemoved {
    /// The removed note's uuid.
    pub id: String,
    /// The short id it held.
    pub short_id: i64,
    /// Always `true`.
    pub removed: bool,
}

/// `note.promote`'s answer: the archived note, and the task or the doc it
/// became.
#[derive(Debug, Serialize)]
pub struct NotePromoted {
    /// The task, when promoted `to: task`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<PromotedTask>,
    /// The memory doc, when promoted `to: memory`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc: Option<PromotedDoc>,
    /// The note, now archived and naming where it went.
    pub note: Note,
}

/// Who the promoted task is; `task.get` reads the rest.
#[derive(Debug, Serialize)]
pub struct PromotedTask {
    /// The task's uuid.
    pub id: String,
    /// The task's short id.
    pub short_id: i64,
    /// The task's title.
    pub title: String,
    /// The task's status.
    pub status: String,
    /// The task's project, if any.
    pub project: Option<String>,
}

/// The memory doc a note was promoted to.
#[derive(Debug, Serialize)]
pub struct PromotedDoc {
    /// The doc's uuid.
    pub id: String,
    /// The doc's title.
    pub title: String,
    /// The doc's project, if any.
    pub project: Option<String>,
    /// Always `false`: a promoted note is not a standing doc.
    pub standing: bool,
    /// When the doc was written.
    pub created: String,
}

/// `note.add`'s params.
#[derive(Debug)]
pub struct NoteAdd {
    /// The note's text.
    pub body: String,
    /// A live project to file it under.
    pub project: Option<String>,
}

/// `note.list`'s params, validated.
#[derive(Debug)]
pub struct NoteList {
    /// D148's per-body cut in bytes; `None` is whole.
    pub max_body_bytes: Option<u64>,
    /// One of [`NOTE_LIST_STATUSES`].
    pub status: String,
    /// Only bodies holding a web link.
    pub links: bool,
    /// A case-insensitive substring of the body.
    pub query: Option<String>,
    /// Only notes filed under this project.
    pub project: Option<String>,
    /// Rows to skip.
    pub offset: i64,
    /// Rows to return; `None` is every row.
    pub limit: Option<i64>,
}

/// `note.get`'s params.
#[derive(Debug)]
pub struct NoteGet {
    /// D148's per-body cut in bytes; `None` is whole.
    pub max_body_bytes: Option<u64>,
    /// The note's uuid or short id, as the caller sent it: a lookup error
    /// quotes it back verbatim.
    pub id: Value,
}

/// `note.update`'s params, validated: at least one of the three is set.
#[derive(Debug)]
pub struct NoteUpdate {
    /// The note's uuid or short id, as sent.
    pub id: Value,
    /// A new, non-blank body.
    pub body: Option<String>,
    /// A live project to move it to.
    pub project: Option<String>,
    /// One of [`NOTE_STATUSES`].
    pub status: Option<String>,
    /// The rev the caller last read.
    pub expected_rev: Option<i64>,
}

/// `note.remove`'s params.
#[derive(Debug)]
pub struct NoteRemove {
    /// The note's uuid or short id, as sent.
    pub id: Value,
}

/// What `note.promote` turns a note into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromoteTo {
    /// A task, through `task.add`'s write.
    Task,
    /// A memory doc, through `memory.add`'s write.
    Memory,
}

/// `note.promote`'s params.
#[derive(Debug)]
pub struct NotePromote {
    /// The note's uuid or short id, as sent.
    pub id: Value,
    /// A task or a memory doc.
    pub to: PromoteTo,
    /// The title to give it; derived from the body when `None`.
    pub title: Option<String>,
    /// The rev the caller last read.
    pub expected_rev: Option<i64>,
}

/// The `id` param: a note's uuid or its short id, as a number or a string.
fn note_ref(p: &Value) -> Result<Value, ApiError> {
    p.get("id")
        .filter(|v| !v.is_null())
        .cloned()
        .ok_or_else(|| ApiError::bad_request("missing required field: id"))
}

/// Decode `note.add`'s params.
pub(crate) fn note_add_params(p: &Value) -> Result<NoteAdd, ApiError> {
    Ok(NoteAdd {
        body: req_str(p, "body")?,
        project: opt_str_nonempty(p, "project")?,
    })
}

/// Decode `note.list`'s params.
pub(crate) fn note_list_params(p: &Value) -> Result<NoteList, ApiError> {
    let max_body_bytes = opt_u64(p, "max_body_bytes")?;
    let status = opt_str(p, "status")?.unwrap_or_else(|| NOTE_LIST_STATUSES[0].to_string());
    if !NOTE_LIST_STATUSES.contains(&status.as_str()) {
        return Err(ApiError::bad_request(format!(
            "unknown note status `{status}` — accepted: {}",
            NOTE_LIST_STATUSES.join(", ")
        )));
    }
    let links = opt_bool(p, "links")?.unwrap_or(false);
    let query = opt_str_nonempty(p, "query")?;
    let project = opt_str_nonempty(p, "project")?;
    let offset = i64::try_from(opt_u64(p, "offset")?.unwrap_or(0))
        .map_err(|_| ApiError::bad_request(format!("`offset` must be at most {}", i64::MAX)))?;
    let limit = opt_u64(p, "limit")?
        .map(i64::try_from)
        .transpose()
        .map_err(|_| ApiError::bad_request(format!("`limit` must be at most {}", i64::MAX)))?;
    Ok(NoteList {
        max_body_bytes,
        status,
        links,
        query,
        project,
        offset,
        limit,
    })
}

/// Decode `note.get`'s params.
pub(crate) fn note_get_params(p: &Value) -> Result<NoteGet, ApiError> {
    let max_body_bytes = opt_u64(p, "max_body_bytes")?;
    Ok(NoteGet {
        max_body_bytes,
        id: note_ref(p)?,
    })
}

/// Decode `note.update`'s params.
pub(crate) fn note_update_params(p: &Value) -> Result<NoteUpdate, ApiError> {
    let id = note_ref(p)?;
    let body = opt_str_nonempty(p, "body")?;
    if body.as_deref().is_some_and(|b| b.trim().is_empty()) {
        return Err(ApiError::bad_request("a note's `body` cannot be blank"));
    }
    let project = opt_str_nonempty(p, "project")?;
    let status = opt_str_nonempty(p, "status")?;
    if let Some(s) = &status {
        if !NOTE_STATUSES.contains(&s.as_str()) {
            return Err(ApiError::bad_request(format!(
                "unknown note status `{s}` — accepted: {}",
                NOTE_STATUSES.join(", ")
            )));
        }
    }
    if body.is_none() && project.is_none() && status.is_none() {
        return Err(ApiError::bad_request(
            "note.update requires at least one of `body`, `project`, `status`",
        ));
    }
    Ok(NoteUpdate {
        id,
        body,
        project,
        status,
        expected_rev: opt_i64(p, "expected_rev")?,
    })
}

/// Decode `note.remove`'s params.
pub(crate) fn note_remove_params(p: &Value) -> Result<NoteRemove, ApiError> {
    Ok(NoteRemove { id: note_ref(p)? })
}

/// Decode `note.promote`'s params.
pub(crate) fn note_promote_params(p: &Value) -> Result<NotePromote, ApiError> {
    let id = note_ref(p)?;
    let to = match req_str(p, "to")?.as_str() {
        "task" => PromoteTo::Task,
        "memory" => PromoteTo::Memory,
        other => {
            return Err(ApiError::bad_request(format!(
                "note.promote cannot make a `{other}` — accepted: {}",
                NOTE_PROMOTE_TARGETS.join(", ")
            )))
        }
    };
    Ok(NotePromote {
        id,
        to,
        title: opt_str_nonempty(p, "title")?,
        expected_rev: opt_i64(p, "expected_rev")?,
    })
}

/// The note whose uuid is `id`, read through `conn`.
fn note_by_id(conn: &Connection, id: &str) -> Result<Note, ApiError> {
    Ok(conn.query_row(
        &format!("SELECT {NOTE_COLS} FROM notes WHERE id = ?1"),
        params![id],
        Note::from_row,
    )?)
}

/// The note `r` names, read through `conn` — a mutation passes its own
/// transaction, so the check and the write see one snapshot.
fn note_lookup(conn: &Connection, r: &Value) -> Result<Note, ApiError> {
    let by_short = |n: i64| {
        conn.query_row(
            &format!("SELECT {NOTE_COLS} FROM notes WHERE short_id = ?1"),
            params![n],
            Note::from_row,
        )
        .optional()
    };
    let found = match r {
        Value::Number(_) => match r.as_i64() {
            Some(n) => by_short(n)?,
            None => return Err(ApiError::bad_request("note id must be an integer short id")),
        },
        Value::String(s) => match s.parse::<i64>() {
            Ok(n) => by_short(n)?,
            Err(_) if Uuid::parse_str(s).is_ok() => conn
                .query_row(
                    &format!("SELECT {NOTE_COLS} FROM notes WHERE id = ?1"),
                    params![s],
                    Note::from_row,
                )
                .optional()?,
            Err(_) => {
                return Err(ApiError::bad_request(format!(
                    "note id is neither a short id nor a UUID: {s}"
                )))
            }
        },
        _ => {
            return Err(ApiError::bad_request(
                "note id must be an integer or a string",
            ))
        }
    };
    found.ok_or_else(|| ApiError::not_found(format!("no note {r}"), Some(json!({ "id": r }))))
}

/// The title `note.promote` derives: the body's first non-blank line,
/// trimmed, cut at the last word break inside [`NOTE_TITLE_CHARS`] (or at
/// the limit when there is none in its second half) and marked with `…`.
fn note_title(body: &str) -> String {
    let line = body
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    if line.chars().count() <= NOTE_TITLE_CHARS {
        return line.to_string();
    }
    let cut: String = line.chars().take(NOTE_TITLE_CHARS).collect();
    let at = match cut.rfind(char::is_whitespace) {
        Some(i) if cut[..i].chars().count() >= NOTE_TITLE_CHARS / 2 => i,
        _ => cut.len(),
    };
    format!("{}…", cut[..at].trim_end())
}

/// A `conflict` when `expected_rev` names a revision the note is not at.
fn note_rev_guard(note: &Note, expected: Option<i64>) -> Result<(), ApiError> {
    let current = note.rev;
    match expected {
        Some(exp) if exp != current => Err(ApiError::new(
            crate::ErrorCode::Conflict,
            format!(
                "expected_rev {exp} but note #{} is at rev {current}: re-read it and retry \
                 with expected_rev {current}",
                note.short_id
            ),
            Some(json!({ "expected": exp, "current": current, "id": note.id })),
        )),
        _ => Ok(()),
    }
}

impl Engine {
    /// `note.add` — capture one note, filed under a live project when one is
    /// named (checked like `task.add`'s). The event names the note, never
    /// its body, the way `memory.add`'s names a title.
    pub fn note_add(&self, req: NoteAdd) -> Result<Note, ApiError> {
        let tx = self.begin_mutation()?;
        if let Some(name) = &req.project {
            require_live_project(&tx, name)?;
        }
        let id = crate::clock::uuid_v7().to_string();
        let short_id = alloc_note_short_id(&tx)?;
        let ts = now();
        tx.execute(
            "INSERT INTO notes (id, short_id, body, project, status, created, modified, rev) \
             VALUES (?1, ?2, ?3, ?4, 'open', ?5, ?5, 0)",
            params![id, short_id, req.body, req.project, ts],
        )?;
        insert_event(
            &tx,
            Entity::Note,
            &id,
            "note.add",
            &json!({ "short_id": short_id, "project": req.project }),
        )?;
        let note = note_by_id(&tx, &id)?;
        tx.commit()?;
        Ok(note)
    }

    /// `note.list` — a D70 page of notes, newest first: by `status`, only
    /// bodies with a link, a case-insensitive substring of the body (matched
    /// with `instr`, so `%` and `_` are characters, and SQLite's `lower()`
    /// folds ASCII only), a project, and D148's per-body cut.
    pub fn note_list(&self, req: NoteList) -> Result<NotePage, ApiError> {
        let mut conds: Vec<&str> = Vec::new();
        let mut named: Vec<(&str, &dyn rusqlite::ToSql)> = Vec::new();
        if req.status != "all" {
            conds.push("status = :status");
            named.push((":status", &req.status));
        }
        if req.links {
            conds.push("(instr(body, 'http://') > 0 OR instr(body, 'https://') > 0)");
        }
        if let Some(q) = &req.query {
            conds.push("instr(lower(body), lower(:query)) > 0");
            named.push((":query", q));
        }
        if let Some(proj) = &req.project {
            conds.push("project = :project");
            named.push((":project", proj));
        }
        let where_clause = if conds.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", conds.join(" AND "))
        };
        let total: i64 = self.conn.query_row(
            &format!("SELECT COUNT(*) FROM notes {where_clause}"),
            named.as_slice(),
            |r| r.get(0),
        )?;
        let limit_bound = req.limit.unwrap_or(-1);
        let mut row_params = named.clone();
        row_params.push((":limit", &limit_bound));
        row_params.push((":offset", &req.offset));
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {NOTE_COLS} FROM notes {where_clause} \
             ORDER BY short_id DESC LIMIT :limit OFFSET :offset"
        ))?;
        let notes: Vec<Note> = stmt
            .query_map(row_params.as_slice(), |r| {
                Note::from_row(r).map(|n| n.capped(req.max_body_bytes))
            })?
            .collect::<Result<_, _>>()?;
        let reached = req.offset + notes.len() as i64;
        let next_offset = (req.limit != Some(0) && reached < total).then_some(reached);
        Ok(NotePage {
            count: notes.len(),
            total,
            next_offset,
            notes,
        })
    }

    /// `note.get` — one note, by uuid or short id, cut as on `note.list`.
    pub fn note_get(&self, req: NoteGet) -> Result<Note, ApiError> {
        Ok(note_lookup(&self.conn, &req.id)?.capped(req.max_body_bytes))
    }

    /// `note.update` — change a note's `body`, `project` or `status`
    /// (`archived` archives, `open` brings it back), guarded by
    /// `expected_rev` when given. Promotion is terminal (D241): a promoted
    /// note stays archived as the record of what it became.
    pub fn note_update(&self, req: NoteUpdate) -> Result<Note, ApiError> {
        let tx = self.begin_mutation()?;
        let note = note_lookup(&tx, &req.id)?;
        note_rev_guard(&note, req.expected_rev)?;
        if let Some(name) = &req.project {
            require_live_project(&tx, name)?;
        }
        if let (Some("open"), Some(target)) = (req.status.as_deref(), &note.promoted_to) {
            return Err(ApiError::conflict(format!(
                "note #{} was promoted to {target}: promotion is final and the note stays \
                 archived as its record. If that task or doc is unwanted, cancel or remove it, \
                 and add a new note to capture the idea again",
                note.short_id
            )));
        }
        let rev = note.rev + 1;
        let new_project = req.project.or(note.project);
        let new_status = req.status.unwrap_or(note.status);
        tx.execute(
            "UPDATE notes SET body = COALESCE(?1, body), project = ?2, status = ?3, rev = ?4, \
             modified = ?5 WHERE id = ?6",
            params![req.body, new_project, new_status, rev, now(), note.id],
        )?;
        insert_event(
            &tx,
            Entity::Note,
            &note.id,
            "note.update",
            &json!({
                "short_id": note.short_id,
                "project": new_project,
                "status": new_status,
                "rev": rev,
            }),
        )?;
        let out = note_by_id(&tx, &note.id)?;
        tx.commit()?;
        Ok(out)
    }

    /// `note.remove` — delete a note for good. Outside `undo`: the event
    /// records that it went, not what it said.
    pub fn note_remove(&self, req: NoteRemove) -> Result<NoteRemoved, ApiError> {
        let tx = self.begin_mutation()?;
        let note = note_lookup(&tx, &req.id)?;
        tx.execute("DELETE FROM notes WHERE id = ?1", params![note.id])?;
        insert_event(
            &tx,
            Entity::Note,
            &note.id,
            "note.remove",
            &json!({ "id": note.id, "short_id": note.short_id, "project": note.project }),
        )?;
        tx.commit()?;
        Ok(NoteRemoved {
            id: note.id,
            short_id: note.short_id,
            removed: true,
        })
    }

    /// `note.promote` — file a note as a task or a memory doc, and archive it
    /// naming where it went, in ONE transaction: the task (through
    /// `task.add`'s own write, so its refusals are the same) or the doc
    /// (through `memory.add`'s), the full body as the task's first
    /// annotation when the title does not already say all of it, and the
    /// note's `promoted_to`, which names the task by uuid because a merge can
    /// renumber it but never re-id it. A refusal anywhere leaves all three
    /// untouched.
    pub fn note_promote(&self, req: NotePromote) -> Result<NotePromoted, ApiError> {
        let tx = self.begin_mutation()?;
        let note = note_lookup(&tx, &req.id)?;
        note_rev_guard(&note, req.expected_rev)?;
        if let Some(already) = &note.promoted_to {
            return Err(ApiError::new(
                crate::ErrorCode::Conflict,
                format!("note #{} was already promoted to {already}", note.short_id),
                Some(json!({ "id": note.id, "promoted_to": already })),
            ));
        }
        let title = req.title.unwrap_or_else(|| note_title(&note.body));
        let ts = now();
        let (mut task, mut doc) = (None, None);
        let promoted_to = match req.to {
            PromoteTo::Task => {
                let mut add = json!({ "title": title });
                if let Some(proj) = &note.project {
                    add["project"] = json!(proj);
                }
                let added = self.task_add_within(&add, Some(&tx))?;
                let short = added["short_id"].as_i64().unwrap_or_default();
                if note.body.trim() != title {
                    let held = self.task_by_short_on(&tx, short)?;
                    let aid = crate::clock::uuid_v7().to_string();
                    write_note(&tx, &held, &aid, &note.body, &ts)?;
                }
                let made = PromotedTask {
                    id: added["id"].as_str().unwrap_or_default().to_string(),
                    short_id: short,
                    title: added["title"].as_str().unwrap_or_default().to_string(),
                    status: added["status"].as_str().unwrap_or_default().to_string(),
                    project: added["project"].as_str().map(str::to_string),
                };
                let target = format!("task:{}", made.id);
                task = Some(made);
                target
            }
            PromoteTo::Memory => {
                let doc_id = crate::clock::uuid_v7().to_string();
                insert_new_doc(
                    &tx,
                    &NewDoc {
                        id: &doc_id,
                        title: &title,
                        body: &note.body,
                        source: None,
                        project: note.project.as_deref(),
                        standing: false,
                        ts: &ts,
                    },
                )?;
                let target = format!("memory:{doc_id}");
                doc = Some(PromotedDoc {
                    id: doc_id,
                    title,
                    project: note.project.clone(),
                    standing: false,
                    created: ts.clone(),
                });
                target
            }
        };
        let rev = note.rev + 1;
        tx.execute(
            "UPDATE notes SET status = 'archived', promoted_to = ?1, rev = ?2, modified = ?3 \
             WHERE id = ?4",
            params![promoted_to, rev, ts, note.id],
        )?;
        insert_event(
            &tx,
            Entity::Note,
            &note.id,
            "note.promote",
            &json!({
                "short_id": note.short_id,
                "project": note.project,
                "promoted_to": promoted_to,
                "rev": rev,
            }),
        )?;
        let note = note_by_id(&tx, &note.id)?;
        tx.commit()?;
        Ok(NotePromoted { task, doc, note })
    }
}

/// Every key an exported note carries (D241): the stored row. `has_links`
/// is derived on read and never travels.
pub const IMPORT_NOTE_KEYS: &[&str] = &[
    "id",
    "short_id",
    "body",
    "project",
    "status",
    "promoted_to",
    "created",
    "modified",
    "_rev",
];

/// D241: every note row for `store.export`, short-id ordered, kept when
/// `in_scope` admits its project — the D171 rule docs follow. Returns the
/// kept rows and how many were dropped.
pub(super) fn export_notes(
    conn: &Connection,
    in_scope: &dyn Fn(Option<&str>) -> bool,
) -> Result<(Vec<Value>, i64), ApiError> {
    let mut stmt = conn.prepare(&format!("SELECT {NOTE_COLS} FROM notes ORDER BY short_id"))?;
    let rows = stmt.query_map([], Note::from_row)?;
    let (mut out, mut dropped) = (Vec::new(), 0i64);
    for r in rows {
        let note = r?;
        if in_scope(note.project.as_deref()) {
            let mut v = serde_json::to_value(note)?;
            if let Some(o) = v.as_object_mut() {
                o.remove("has_links");
                o.remove("promoted_task_short_id");
            }
            out.push(v);
        } else {
            dropped += 1;
        }
    }
    Ok((out, dropped))
}

/// D241: the payload's `notes`, in `store.import`'s transaction. A note this
/// store does not hold lands whole, keeping its short id unless another note
/// here holds that number, when it takes one above the whole payload (D177)
/// and is listed in the answer's `notes_renumbered`. One it holds is replaced
/// on a restore, refused when the payload's `_rev` is older; on a `merge` the
/// later `modified` wins, a tie keeping the store's copy, except that a
/// promotion on either side is terminal and survives; and a note whose
/// removal in either log is the latest word on it (D197) is not written
/// back. A payload repeating a note id (#180) or giving two notes one short
/// id (#796) is refused before anything lands. Answers how many rows were
/// written, and the renumbered notes as `{id, from, to}`.
pub(super) fn import_notes(
    tx: &Transaction,
    rows: &[Value],
    merge: bool,
    removals: &super::merge_removals::Ledger,
) -> Result<(i64, Vec<Value>), ApiError> {
    // The whole-document questions first, as the task pass asks them: an id
    // twice, one short id claimed by two notes, and the floor every minted
    // number must clear so a renumber never lands on a later row's number.
    let mut ids: HashSet<String> = HashSet::new();
    let mut claims: HashMap<i64, String> = HashMap::new();
    let mut floor: Option<i64> = None;
    for nv in rows {
        // Unreadable values are skipped here and refused by name below.
        let Ok(Some(id)) = opt_str(nv, "id") else {
            continue;
        };
        if !ids.insert(id.clone()) {
            return Err(ApiError::conflict(format!(
                "store.import: note {id} appears more than once in this document's `notes` \
                 array — one id addresses exactly one note"
            )));
        }
        let Ok(Some(n)) = opt_i64(nv, "short_id") else {
            continue;
        };
        floor = floor.max(Some(n));
        let claimed = claims.entry(n).or_insert_with(|| id.clone());
        if *claimed != id {
            return Err(ApiError::conflict(format!(
                "store.import: note {id} carries short_id {n}, which note {claimed} in the same \
                 payload already claims — one short_id addresses exactly one note"
            )));
        }
    }
    if let Some(n) = floor {
        let above = n.checked_add(1).ok_or_else(|| {
            ApiError::bad_request(format!("store.import: note short_id {n} is out of range"))
        })?;
        crate::storage::bump_note_short_id_floor(tx, above)?;
    }

    let mut imported = 0i64;
    let mut renumbered: Vec<Value> = Vec::new();
    for nv in rows {
        let nv = import_shape("", "note", nv)?;
        import_keys("", "note", nv, IMPORT_NOTE_KEYS)?;
        let nid = req_str(nv, "id").map_err(|e| {
            ApiError::bad_request(format!(
                "{} — each imported note requires an `id`",
                e.message
            ))
        })?;
        let field = |name: &str, e: ApiError| {
            ApiError::bad_request(format!("store.import: note {nid}, {name}: {}", e.message))
        };
        let body = req_str(nv, "body").map_err(|e| field("body", e))?;
        let project = opt_str_nonempty(nv, "project")?;
        let status = opt_str_nonempty(nv, "status")?.unwrap_or_else(|| "open".into());
        if !NOTE_STATUSES.contains(&status.as_str()) {
            return Err(field(
                "status",
                ApiError::bad_request(format!(
                    "`{status}` — accepted: {}",
                    NOTE_STATUSES.join(", ")
                )),
            ));
        }
        let promoted_to = opt_str_nonempty(nv, "promoted_to")?;
        // The trust boundary: a promotion names its target by its canonical
        // hyphenated lowercase uuid, the only spelling a read resolves, and a
        // promoted note is never open (D241). A target this store lacks is
        // legal; reads answer null for it.
        if let Some(target) = &promoted_to {
            let well_formed = target
                .strip_prefix("task:")
                .or_else(|| target.strip_prefix("memory:"))
                .is_some_and(|id| {
                    Uuid::parse_str(id).is_ok_and(|u| u.hyphenated().to_string() == id)
                });
            if !well_formed {
                return Err(field(
                    "promoted_to",
                    ApiError::bad_request(format!(
                        "{target:?} is not `task:<uuid>` or `memory:<uuid>`"
                    )),
                ));
            }
            if status == "open" {
                return Err(field(
                    "status",
                    ApiError::bad_request(format!(
                        "`open` with promoted_to {target:?}: a promoted note is archived"
                    )),
                ));
            }
        }
        let now_ts = crate::clock::now();
        let created = opt_when(nv, "created", now_ts)
            .map_err(|e| field("created", e))?
            .unwrap_or_else(now);
        let modified = opt_when(nv, "modified", now_ts)
            .map_err(|e| field("modified", e))?
            .unwrap_or_else(now);
        let rev = opt_i64(nv, "_rev")?.unwrap_or(0);
        let short_id = opt_i64(nv, "short_id")?;
        if merge
            && removals
                .removal(&[super::merge_removals::note_key(&nid)])
                .is_some()
        {
            continue;
        }
        let stored: Option<(i64, String, Option<String>)> = tx
            .query_row(
                "SELECT rev, modified, promoted_to FROM notes WHERE id = ?1",
                params![nid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let held_promoted = stored.as_ref().and_then(|(_, _, p)| p.clone());
        let adopts = held_promoted.is_none() && promoted_to.is_some();
        // Every write below lands this pair, whichever path it takes.
        let (status, promoted_to) = settle_promotion(held_promoted, promoted_to, status);
        match stored {
            Some((held_rev, held_modified, _)) if merge => {
                // The task rule (D185): the kept row's rev clears both sides'.
                let merged_rev = held_rev.max(rev).saturating_add(1);
                if parse_ts(&modified) > parse_ts(&held_modified) {
                    tx.execute(
                        "UPDATE notes SET body = ?2, project = ?3, status = ?4, \
                         promoted_to = ?5, modified = ?6, rev = ?7 WHERE id = ?1",
                        params![
                            nid,
                            body,
                            project,
                            status,
                            promoted_to,
                            modified,
                            merged_rev
                        ],
                    )?;
                } else if adopts {
                    tx.execute(
                        "UPDATE notes SET status = ?2, promoted_to = ?3, rev = ?4 WHERE id = ?1",
                        params![nid, status, promoted_to, merged_rev],
                    )?;
                } else {
                    continue;
                }
            }
            Some((held_rev, _, _)) if held_rev > rev => {
                return Err(ApiError::conflict(format!(
                    "store.import: note {nid} carries _rev {rev}, but the store already holds \
                     it at _rev {held_rev} — importing it would roll the note back"
                )));
            }
            Some(_) => {
                tx.execute(
                    "UPDATE notes SET body = ?2, project = ?3, status = ?4, promoted_to = ?5, \
                     created = ?6, modified = ?7, rev = ?8 WHERE id = ?1",
                    params![
                        nid,
                        body,
                        project,
                        status,
                        promoted_to,
                        created,
                        modified,
                        rev
                    ],
                )?;
            }
            None => {
                let held = match short_id {
                    Some(n) => tx
                        .query_row(
                            "SELECT 1 FROM notes WHERE short_id = ?1",
                            params![n],
                            |_| Ok(()),
                        )
                        .optional()?
                        .is_some(),
                    None => true,
                };
                // The counter already sits above the whole payload, so a
                // minted number cannot be one a later row still claims.
                let number = match short_id.filter(|_| !held) {
                    Some(n) => n,
                    None => {
                        let minted = alloc_note_short_id(tx)?;
                        if let Some(from) = short_id {
                            renumbered.push(json!({ "id": nid, "from": from, "to": minted }));
                        }
                        minted
                    }
                };
                tx.execute(
                    "INSERT INTO notes (id, short_id, body, project, status, promoted_to, \
                     created, modified, rev) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        nid,
                        number,
                        body,
                        project,
                        status,
                        promoted_to,
                        created,
                        modified,
                        rev
                    ],
                )?;
            }
        }
        // Bookkeeping, like a task's: `store.export` never carries an
        // `import`. It names the row as written, not as the payload had it.
        insert_event(
            tx,
            Entity::Note,
            &nid,
            "import",
            &json!({ "status": status, "promoted_to": promoted_to }),
        )?;
        imported += 1;
    }
    Ok((imported, renumbered))
}

/// D241's one invariant for every `store.import` write of a note — insert,
/// restore and merge alike: a note with `promoted_to` is archived, and a
/// promotion this store already holds is never dropped by an import. Answers
/// the `(status, promoted_to)` the write lands.
fn settle_promotion(
    held: Option<String>,
    payload: Option<String>,
    status: String,
) -> (String, Option<String>) {
    let promoted = held.or(payload);
    match promoted {
        Some(_) => ("archived".to_string(), promoted),
        None => (status, None),
    }
}

/// D197 for notes: delete every stored note whose removal is the latest word
/// on it in `ledger`.
pub(super) fn delete_removed_notes(
    tx: &Transaction,
    ledger: &super::merge_removals::Ledger,
) -> Result<(), ApiError> {
    let ids: Vec<String> = ledger.removed_under("note:").map(str::to_string).collect();
    for id in ids {
        if ledger
            .removal(&[super::merge_removals::note_key(&id)])
            .is_some()
        {
            tx.execute("DELETE FROM notes WHERE id = ?1", params![id])?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::note_title;

    #[test]
    fn a_title_is_the_first_non_blank_line_cut_at_a_word() {
        assert_eq!(note_title("\n  hello  \nworld"), "hello");
        let long = format!("{} tail", "word ".repeat(20));
        let t = note_title(&long);
        assert!(t.ends_with("word…"), "{t}");
        assert!(t.chars().count() <= 81, "{t}");
        let unbroken = "x".repeat(100);
        assert_eq!(note_title(&unbroken), format!("{}…", "x".repeat(80)));
    }

    /// Review round 2, item 4: the promoted task's short id is a key lookup
    /// on `tasks.id`, never a scan of every task per note.
    #[test]
    fn the_promoted_task_lookup_searches_the_tasks_key() {
        let e = crate::Engine::open_in_memory().unwrap();
        let mut stmt = e
            .conn
            .prepare(&format!(
                "EXPLAIN QUERY PLAN SELECT {} FROM notes",
                super::NOTE_COLS
            ))
            .unwrap();
        let plan: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(
            plan.iter().any(|d| d.starts_with("SEARCH t USING")),
            "{plan:?}"
        );
        assert!(!plan.iter().any(|d| d.starts_with("SCAN t")), "{plan:?}");
    }
}
