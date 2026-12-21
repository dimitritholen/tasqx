//! What an MCP session reads at `initialize`: the project's rulings.

use super::*;

/// What [`Engine::session_rulings`] reads for an MCP session's `initialize`
/// (#96, D157).
pub struct SessionRulings {
    /// The inferred project and how it was inferred (`working directory` or
    /// `default project`); `None` when neither names one.
    pub project: Option<(String, &'static str)>,
    /// Standing docs: the project's first, then the unscoped ones, each
    /// newest-modified first.
    pub standing: Vec<SessionDoc>,
    /// The project's own non-standing docs, newest-modified first, capped at
    /// 256 rows (PR #48 review) — the section's own budget can never render
    /// that many anyway.
    pub topical: Vec<SessionDoc>,
    /// How many non-standing docs the project actually has, independent of
    /// the `topical` cap — the footer's "N more docs" count over `topical`
    /// alone would undercount once a project passes 256 (PR #48 review).
    pub topical_total: usize,
}

/// One doc as [`SessionRulings`] carries it.
pub struct SessionDoc {
    /// The doc's title.
    pub title: String,
    /// The doc's whole body, frontmatter included.
    pub body: String,
}

impl Engine {
    /// The docs an MCP session is handed at `initialize` (#96, D157): the
    /// inferred project, its standing docs plus the unscoped standing ones,
    /// and the project's own non-standing docs as topical fill.
    ///
    /// Inside a git repo the project is the first of the git toplevel's name
    /// and the main checkout's name (`repo_dir`, for a linked task worktree
    /// whose basename is `<id>-<slug>`) that is a non-archived project; the
    /// workdir's own name is not consulted, so `<repo>/src` is not claimed by
    /// a project called `src`. Outside any repo it is the workdir's own name.
    /// Else the store's default project, else none. Never a bare ancestor
    /// (D218, #810): `/home/runner/work/<repo>` must not be claimed by a
    /// project called `home` or `work`.
    /// The docs behind `memory.rulings` (D332), which is what a client calls.
    /// The project alone is `Engine::session_project`.
    pub fn session_rulings(
        &self,
        workdir: Option<&std::path::Path>,
    ) -> Result<SessionRulings, ApiError> {
        Ok(self.session_rulings_with_refs(workdir, None)?.0)
    }

    /// [`Engine::session_rulings`] plus, per standing doc in order, the refs
    /// it cites that are gone from the session's working tree (D235). Kept
    /// beside the public type rather than on it, so `SessionDoc` gains no
    /// field until a minor release (#815).
    ///
    /// D246: with `task` (a task ref), the docs that task pins (a `pins`
    /// link) lead the standing list, then the rest ranked by relevance to
    /// the task, D157's order breaking ties; the third value counts the pins.
    pub(crate) fn session_rulings_with_refs(
        &self,
        workdir: Option<&std::path::Path>,
        task: Option<&Value>,
    ) -> Result<(SessionRulings, Vec<Vec<String>>, usize), ApiError> {
        // D235: the toplevel is resolved once; the project is read off it.
        let top = workdir.and_then(crate::memory_doc::RefRoot::at);
        let project = self.project_for(workdir, top.as_ref())?;
        let name = project.as_ref().map(|(n, _)| n.as_str());

        // D235: a standing ruling citing code that is gone from the
        // session's working tree says so; topical fill is not checked. A
        // standing body is read whole only when there is a toplevel to
        // check it against (a ref can sit anywhere in it; D156's soft cap
        // keeps them few). PR #48 review: otherwise `substr(body, 1, 4096)`
        // — the gist this feeds is the first paragraph, cut at 240 bytes,
        // and 4 KB comfortably covers a frontmatter block ahead of it
        // without loading a doc whole.
        type Row = (String, SessionDoc, Vec<String>);
        let docs =
            |sql: &str, check: bool, args: &[&dyn rusqlite::ToSql]| -> Result<Vec<Row>, ApiError> {
                let mut stmt = self.conn.prepare(sql)?;
                let rows = stmt.query_map(args, |r| {
                    let body: String = r.get(2)?;
                    let stale_refs = match (check, &top) {
                        (true, Some(top)) => {
                            crate::memory_doc::verify_refs(
                                r.get::<_, Option<String>>(3)?.as_deref(),
                                &body,
                                r.get::<_, Option<String>>(4)?.as_deref(),
                                Some(top),
                            )
                            .stale_refs
                        }
                        _ => Vec::new(),
                    };
                    Ok((
                        r.get(0)?,
                        SessionDoc {
                            title: r.get(1)?,
                            body,
                        },
                        stale_refs,
                    ))
                })?;
                Ok(rows.collect::<Result<_, _>>()?)
            };
        let check = top.is_some();
        let cols = if check {
            "d.id, d.title, d.body, d.source, d.project"
        } else {
            "d.id, d.title, substr(d.body, 1, 4096)"
        };
        // D144's newest-modified key. `project = NULL` matches nothing, so
        // with no project inferred only the unscoped standing docs remain.
        let mut standing = docs(
            &format!(
                "SELECT {cols} FROM docs d \
                 WHERE d.standing = 1 AND (d.project = ?1 OR d.project IS NULL) \
                 ORDER BY d.project IS NULL, rtrim(d.modified, 'Z') DESC, d.id DESC"
            ),
            check,
            &[&name],
        )?;
        let mut pinned = 0;
        let mut task_id = None;
        if let Some(task) = task {
            let (id, relevant) = self.task_relevant_doc_ids(task)?;
            let pins = docs(
                &format!(
                    "SELECT {cols} FROM links l JOIN docs d ON d.id = l.to_id \
                     WHERE l.from_type = 'task' AND l.from_id = ?1 \
                       AND l.to_type = 'memory' AND l.relation = 'pins' \
                     ORDER BY rtrim(d.modified, 'Z') DESC, d.id DESC"
                ),
                check,
                &[&id],
            )?;
            standing.retain(|(id, ..)| !pins.iter().any(|(pin, ..)| pin == id));
            // A stable sort, so D157's order stands among equally relevant docs.
            standing.sort_by_key(|(id, ..)| {
                relevant.iter().position(|r| r == id).unwrap_or(usize::MAX)
            });
            pinned = pins.len();
            standing.splice(0..0, pins);
            task_id = Some(id);
        }
        // D246: a doc the task pins is already listed above, so topical fill
        // neither repeats it nor counts it as left out. `?2` NULL pins nothing.
        const UNPINNED: &str = "id NOT IN (SELECT to_id FROM links \
             WHERE from_type = 'task' AND from_id = ?2 AND to_type = 'memory' \
               AND relation = 'pins')";
        // Never unscoped: `memory import` stores every ADR unscoped, so the
        // newest unscoped docs are an arbitrary slice (D157).
        // PR #48 review: `LIMIT 256` bounds what session start ever reads —
        // 256 is well above the most entries a 3,072-byte section could ever
        // render, since every rendered entry is at least 4 bytes ("\n- " plus
        // a title).
        let (standing, stale): (Vec<SessionDoc>, Vec<Vec<String>>) =
            standing.into_iter().map(|(_, d, s)| (d, s)).unzip();
        let topical = docs(
            &format!(
                "SELECT d.id, d.title, substr(d.body, 1, 4096) FROM docs d \
                 WHERE d.standing = 0 AND d.project = ?1 AND d.{UNPINNED} \
                 ORDER BY rtrim(d.modified, 'Z') DESC, d.id DESC \
                 LIMIT 256"
            ),
            false,
            &[&name, &task_id],
        )?
        .into_iter()
        .map(|(_, d, _)| d)
        .collect();
        let topical_total: i64 = self.conn.query_row(
            &format!(
                "SELECT COUNT(*) FROM docs WHERE standing = 0 AND project = ?1 AND {UNPINNED}"
            ),
            params![name, task_id],
            |r| r.get(0),
        )?;
        Ok((
            SessionRulings {
                project,
                standing,
                topical,
                topical_total: topical_total as usize,
            },
            stale,
            pinned,
        ))
    }

    /// The session's project and how it was inferred (D157, D218), with no
    /// doc read: the cheap half of [`Engine::session_rulings`], for a reader
    /// that needs only the name.
    pub(crate) fn session_project(
        &self,
        workdir: Option<&std::path::Path>,
    ) -> Result<Option<(String, &'static str)>, ApiError> {
        let top = workdir.and_then(crate::memory_doc::RefRoot::at);
        self.project_for(workdir, top.as_ref())
    }

    /// [`Engine::session_project`] given `workdir`'s toplevel, already
    /// resolved: inside a repo its names (the toplevel's, then the main
    /// checkout's), outside one the workdir's own name.
    fn project_for(
        &self,
        workdir: Option<&std::path::Path>,
        top: Option<&crate::memory_doc::RefRoot>,
    ) -> Result<Option<(String, &'static str)>, ApiError> {
        let mut stmt = self
            .conn
            .prepare("SELECT name FROM projects WHERE archived = 0")?;
        let names: HashSet<String> = stmt
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        let own = workdir
            .and_then(|d| d.file_name()?.to_str())
            .map(String::from);
        let candidates: Vec<String> = match top {
            Some(top) => top.names().to_vec(),
            None => own.into_iter().collect(),
        };
        let from_dir = candidates
            .into_iter()
            .find(|n| names.contains(n))
            .map(|n| (n, "working directory"));
        // PR #48 review: a default naming a project this same query just
        // proved archived (or gone) must not be trusted any further than
        // `from_dir` is — checked against the same non-archived `names` set
        // rather than taking `default_project` at its word.
        let project = match from_dir {
            Some(p) => Some(p),
            None => self
                .default_project()?
                .filter(|n| names.contains(n))
                .map(|n| (n, "default project")),
        };
        Ok(project)
    }
}
