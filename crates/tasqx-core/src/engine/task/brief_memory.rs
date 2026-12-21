//! The memory a brief brings along.

use super::brief_query::{derive_match_expr, meaning_query};
use super::*;

impl Engine {
    /// The same memory half [`Self::task_brief`] computes, for a caller that
    /// only holds a `ref` (D186) — `tasqx_start_timer`'s MCP envelope, so a
    /// session that never calls `task.brief` still sees the rulings that
    /// apply. `pub(crate)`, not a JSON-API method of its own: the MCP
    /// transport is `mcp.rs`'s to reach and `task.start`'s frozen dispatch
    /// result (D56) is untouched by it, exactly as `derived_memory` is not
    /// itself exposed.
    pub(crate) fn task_start_memory(
        &self,
        p: &Value,
        limit: Option<u64>,
    ) -> Result<Value, ApiError> {
        let task = self.resolve_ref(p)?;
        let tags = task_tags(&self.conn, &task.id)?;
        let memory = self.derived_memory(&task, &tags, limit)?;
        // D227: a start that returned memory counts as a brief.
        self.record_brief(&task.id);
        Ok(memory)
    }

    /// D246: the task `r` names, by uuid, and the ids of the docs relevant to
    /// it, most relevant first: `derived_memory`'s own search (D136's derived
    /// expression fused with D196's meaning query), docs only. Ranks the
    /// standing rulings a task-aware session is handed; adds no ranking.
    pub(crate) fn task_relevant_doc_ids(
        &self,
        r: &Value,
    ) -> Result<(String, Vec<String>), ApiError> {
        let task = self.resolve_ref_value(r)?;
        let tags = task_tags(&self.conn, &task.id)?;
        let project = task.project.as_deref();
        let Some(expr) = derive_match_expr(&task.title, &tags, project) else {
            return Ok((task.id, Vec::new()));
        };
        // shortcut: a standing doc ranked below 256 other docs counts as
        // irrelevant; read the standing ids into the search if that bites.
        let mut p = json!({ "query": expr, "raw": true, "limit": 256, "scope": "docs" });
        if let Some(project) = project {
            p["project"] = json!(project);
            p["include_unscoped"] = json!(true);
        }
        let meaning = meaning_query(&task.title, &tags, project);
        let out = self.memory_search_excluding(&p, Some(&task.id), Some(&meaning))?;
        let ids = opt_array(&out, "hits")?
            .into_iter()
            .flatten()
            .filter_map(|h| h["id"].as_str().map(str::to_string))
            .collect();
        Ok((task.id, ids))
    }

    /// The memory half: `memory.search` run under an expression derived from
    /// the task, scoped to the task's project, beside a meaning query made
    /// of the same words (D196).
    ///
    /// **Why this goes through `memory.search` in raw mode rather than beside
    /// it.** There is one FTS path and one ranking in this store, and D136 says
    /// so; `raw` is the existing, documented way for a caller to supply the
    /// MATCH expression itself, which is exactly what is happening. So the
    /// hits, their `rank`, the `snippet`, `total`/`has_more` and the `matched`
    /// echo all come back the way every other search answers, and a change to
    /// retrieval reaches the brief without anyone remembering to update it.
    ///
    /// **Why the expression is a disjunction.** A caller's query is a statement
    /// of what they want, so `phrase_escape`'s implicit AND is right for it. A
    /// DERIVED query is a bag of the task's own words, and ANDing five words of
    /// a title answers `count: 0` on a store holding exactly the document the
    /// agent needed — silently, because empty reads the same as a store with
    /// nothing in it. The two are different questions and take different
    /// operators.
    ///
    /// **Scope.** The task's project (D115) plus unscoped docs — the same
    /// `include_unscoped` shape `memory.search` already has (#134) — reported
    /// back so it is never inferred, and excluding this task's OWN annotations
    /// (#607): the card already prints them in full, so a hit that is just
    /// that same note echoed back wastes a slot and answers nothing a reader
    /// has not read. The exclusion runs through `memory_search_excluding`
    /// — the engine's own path into the same query, widened with an
    /// `exclude_task_id` no public param exposes — so it applies INSIDE the
    /// MATCH, ahead of `LIMIT` and `COUNT(*)` both, rather than as a filter
    /// over the page this method gets back (D69: a filter run afterward
    /// would undercount `total` and could hand back fewer than `limit` hits
    /// whenever the task's own notes filled the slots a sibling's ruling
    /// needed). There is no fallback to a WIDER search when the scoped one
    /// is empty: that would make the result depend on a branch the caller
    /// cannot see, and D69's rule is that a result says what it answered
    /// about. A caller who wants wider still has `memory.search`, unchanged.
    /// A task with no project runs no project filter at all — store-wide,
    /// mirroring `memory.search`'s own behaviour when no `project` is given
    /// (D168): there is no scope here to widen FROM, so "unscoped only" would
    /// be a second, narrower answer to a question the caller never asked.
    ///
    /// **Why half the page is held for docs (D147).** bm25 alone decided this
    /// wrong, and decided it silently. The derived expression is the task's own
    /// title words, tags and project leaf; every sibling task in one project
    /// shares exactly that vocabulary, and their annotations are many and long,
    /// so a ruling written ONCE, in its own words, loses every slot to them.
    /// Briefing two tasks in this repo returned ten hits out of a hundred and
    /// twenty-nine, every one a sibling's test-audit note, and none of the
    /// three rulings that actually applied. A ruling that cannot be retrieved
    /// makes the store write-only, so `ceil(limit/2)` slots are RESERVED for
    /// `kind: doc` — reserved, not capped: annotations take the doc slots no
    /// doc claims, and docs take the rest when there are more docs than that.
    /// Docs are listed first, and `reserved_docs`/`docs_total`/
    /// `annotations_total` say what was done (D69) rather than leaving a reader
    /// to infer it from the mix.
    ///
    /// The two searches are one expression run under two `scope`s, not a second
    /// ranking: D136's one-FTS-path rule holds, because each kind is still
    /// ordered by the same `memory.search` under the same `matched`. The
    /// alternative — a kind-aware boost inside one query — is an opaque
    /// reweighting that the `matched` echo cannot explain, and it would change
    /// `memory.search` for every caller to fix a problem only the derived query
    /// has.
    ///
    /// The composition is monotone in `limit`: a smaller limit never yields
    /// more hits of either kind. D66's byte-budget bisection over
    /// `memory_limit` (`fit_brief_to_budget`) depends on that.
    pub(super) fn derived_memory(
        &self,
        task: &Task,
        tags: &[String],
        limit: Option<u64>,
    ) -> Result<Value, ApiError> {
        let project = task.project.clone();
        let Some(expr) = derive_match_expr(&task.title, tags, project.as_deref()) else {
            // Nothing searchable: a title of function words, no tags, no
            // project. An empty MATCH expression is an FTS5 syntax error, so
            // this is recognised here rather than reported as one — and
            // `matched` is null, which says no expression ran. That is a
            // different answer from "an expression ran and matched nothing",
            // and the two must not print the same.
            //
            // The D147 counters are present and zero here, not omitted: a field
            // that exists on one branch and not on another is a field every
            // reader has to test for, on the branch reached least often.
            return Ok(json!({
                "count": 0,
                "total": 0,
                "has_more": false,
                "hits": [],
                "matched": Value::Null,
                "project": project,
                "reserved_docs": 0,
                "docs_total": 0,
                "annotations_total": 0,
                "semantic": Value::Null,
            }));
        };
        let limit = usize::try_from(limit.unwrap_or(crate::engine::BRIEF_MEMORY_LIMIT))
            .unwrap_or(usize::MAX);
        let mut params = json!({ "query": expr.clone(), "raw": true, "limit": limit });
        if let Some(p) = &project {
            params["project"] = json!(p);
            // A doc with no project is knowledge belonging to no ONE project —
            // which is what `memory import` produces — so a brief that hid it
            // would hide the ADRs its reader fed the store. This is not the
            // fallback D136 refuses: that one is a second search whose
            // existence depends on the first being empty and which the caller
            // cannot see. This is ONE scope, applied always, meaning "this
            // project's knowledge, and the knowledge belonging to no project".
            params["include_unscoped"] = json!(true);
        }
        // Each kind asked for a WHOLE page of its own, so either can fill the
        // other's unused slots without a second query to widen it.
        //
        // #607: the annotation arm additionally excludes THIS task's own
        // notes — the card `task.get`'s own half already prints them in
        // full, so a hit that is just that same note echoed back costs a
        // slot a sibling's ruling could have used and adds nothing a reader
        // has not already read. `memory_search_excluding` runs the exclusion
        // INSIDE the query, ahead of `LIMIT` and the `COUNT(*)` both, rather
        // than as a filter over the page this closure gets back — filtering
        // the page afterward undercounted `total` and could hand back fewer
        // than `limit` hits whenever the task's own notes were dense enough
        // to fill the slots a sibling's ruling needed, exactly the D69
        // problem D147 itself exists to prevent. It is a no-op for
        // `scope: "docs"`, where no annotation arm runs at all.
        //
        // D196: beside the lexical expression, a meaning query from the same
        // title, tags and project, through the engine's own path — the task's
        // own notes are kept off the semantic list inside that same call, so
        // both lists are cut and counted without them.
        let meaning = meaning_query(&task.title, tags, project.as_deref());
        let scoped = |scope: &str| -> Result<(Vec<Value>, i64, Value), ApiError> {
            let mut p = params.clone();
            p["scope"] = json!(scope);
            let out = self.memory_search_excluding(&p, Some(&task.id), Some(&meaning))?;
            // Through util's typed layer, like every other JSON read in the
            // engine: a raw accessor here would read a `hits` that came back
            // the wrong shape as an empty page, which is the silent-drop this
            // whole method is about.
            let hits = opt_array(&out, "hits")?.cloned().unwrap_or_default();
            let total = opt_i64(&out, "total")?.unwrap_or(0);
            Ok((hits, total, out["semantic"].clone()))
        };
        let (docs, docs_total, docs_semantic) = scoped("docs")?;
        let (annotations, annotations_total, annotations_semantic) = scoped("annotations")?;
        // D196 (#838 review): what the meaning side ran, with what — or null
        // when neither search compared anything. The query is the brief's own
        // text, which no caller typed and so none could otherwise see.
        let semantic = match [docs_semantic, annotations_semantic]
            .into_iter()
            .find(Value::is_object)
        {
            Some(mut s) => {
                s["query"] = json!(meaning);
                s
            }
            None => Value::Null,
        };

        // Saturating throughout: `limit` is caller input and may be zero or
        // enormous, and a page that underflowed to `usize::MAX` would hand back
        // the whole store.
        let reserved = limit.div_ceil(2);
        let docs_take = docs
            .len()
            .min(reserved.max(limit.saturating_sub(annotations.len())));
        let ann_take = annotations.len().min(limit.saturating_sub(docs_take));
        let hits: Vec<Value> = docs
            .into_iter()
            .take(docs_take)
            .chain(annotations.into_iter().take(ann_take))
            .collect();

        let total = docs_total.saturating_add(annotations_total);
        Ok(json!({
            "count": hits.len(),
            "total": total,
            "has_more": (hits.len() as i64) < total,
            "hits": hits,
            "matched": expr,
            // Additive to `memory.search`'s own shape: which project the hits
            // were scoped to. The search echoes the expression it ran; the
            // brief chose the scope as well, so it echoes that too.
            "project": project,
            "reserved_docs": reserved,
            "docs_total": docs_total,
            "annotations_total": annotations_total,
            "semantic": semantic,
        }))
    }
}
