//! What an answer carries beside the method's own result: the retrospective,
//! the titles of the standing rulings, and the hint about ignored nulls.

use serde_json::{json, Value};

use super::{prepare::PreparedCall, roster, spec::ToolSpec, McpServer};
use crate::dispatch::dispatch;

/// `tasqx_start_timer`'s own memory page (D186), smaller than
/// [`crate::engine::BRIEF_MEMORY_LIMIT`]'s five: a caller who only starts the
/// clock reads no task half beside it, so the whole answer has to be small
/// enough to arrive as a bonus on top of `task.start`'s own tiny result rather
/// than as its own read. Lives here, not beside `BRIEF_MEMORY_LIMIT`, because
/// unlike that constant this one has no `tasqx api`/CLI caller to share it
/// with — it is spent only inside this transport's own envelope.
pub(super) const START_MEMORY_LIMIT: u64 = 3;

/// The retrospective `tasqx_complete_task` answers with (D222): the procedure a
/// model follows without any hook or skill file. Under about 1 KB because it
/// is paid on every completion; a straight-through task spends one line of it.
pub(super) const RETRO: &str =
    "Retro, answer in one line if nothing applies (\"straight through, nothing \
to record\" is valid; then stop). 1 Did the user correct or redirect you? Each correction is \
tasqx_memory add with standing:true, unscoped if it holds in every repo, project-scoped if about \
this codebase; search first: a standing doc that already says it stays, one that contradicts it is \
retracted. 2 Goal vs delivered? 3 Rework? 4 A discovery written down nowhere? 5 Would you redo \
anything? 6 A procedure others will repeat? Route: a fact to tasqx_memory add after \
tasqx_search_memory; a prohibition named to the user as a hook candidate; a procedure to a task \
titled `skill candidate:` on its second sighting. Keep anything worth it as a `retro:` \
tasqx_annotate_task on this task. Retract: search memory for the same subject; if your new ruling \
supersedes a doc, read it with tasqx_browse get_memory, then tasqx_remove it (permanent), so two \
never contradict.";

/// How many standing-rulings titles the tiny addendum on `tasqx_list_tasks`'s
/// `@working` page and on `tasqx_add_task` carries (D186).
///
/// Titles only, not the gist [`McpServer::rulings_section`] renders at
/// `initialize`: a call that already returns a task or a page of them has no
/// room left in its own byte budget for a paragraph per doc, only for the
/// short list of what to go read.
const TASK_RULINGS_TITLES: u64 = 3;

impl McpServer<'_> {
    /// D186: the standing-rulings addendum on an `@working` task page.
    pub(super) fn add_working_rulings(
        &self,
        spec: &ToolSpec,
        prepared: &PreparedCall,
        result: &mut Value,
    ) {
        // D186: the tiny standing-rulings addendum, on the one page
        // `tasqx_list_tasks` returns for picking work — the filter's
        // own `@working` keyword, not a second argument, is what asks
        // for it, so an agent gets it from the call `TRACK` already
        // tells it to make. Scoped to the SESSION's own project
        // (workdir or default, `session_rulings`'s own inference,
        // D157) rather than the union of whatever projects the page
        // happens to list — the same project `initialize`'s own
        // rulings section already answers for. Before the budget,
        // like the two narrowings in `narrow_rows`, so an oversized page
        // spends this addendum's bytes on the same bisection.
        if spec.present.working_rulings
            && prepared
                .args
                .get("filter")
                .and_then(Value::as_str)
                .is_some_and(|f| f.contains("@working"))
        {
            // D235: the project alone — no standing doc is read
            // or verified for a task list.
            let project = self
                .engine
                .session_project(self.workdir().as_deref())
                .ok()
                .flatten()
                .map(|(name, _)| name);
            let titles = self.rulings_titles(project.as_deref());
            if !titles.is_empty() {
                result["rulings"] = json!(titles);
            }
        }
    }

    /// Up to [`TASK_RULINGS_TITLES`] titles for `project` (D186): its standing
    /// docs if it has any, else its newest — the same "standing if there is
    /// one, else newest" `session_rulings` (#96/D157) already answers, run
    /// here through `memory.list` rather than a second SQL statement because
    /// the project this addendum scopes to is data a CALLER supplied
    /// (`task.add`'s own resolved `project`), not the workdir `session_rulings`
    /// infers. `None` skips the call rather than reading every project's
    /// standing docs: an unscoped result here would answer a wider question
    /// than the tiny one this addendum exists to answer.
    pub(super) fn rulings_titles(&self, project: Option<&str>) -> Vec<String> {
        let Some(project) = project else {
            return Vec::new();
        };
        let read = |standing: Option<bool>| -> Vec<Value> {
            let mut params = json!({ "project": project, "limit": TASK_RULINGS_TITLES });
            if let Some(flag) = standing {
                params["standing"] = json!(flag);
            }
            dispatch(self.engine, "memory.list", &params)
                .ok()
                .and_then(|r| r["docs"].as_array().cloned())
                .unwrap_or_default()
        };
        let mut docs = read(Some(true));
        if docs.is_empty() {
            docs = read(None);
        }
        docs.iter()
            .filter_map(|d| d["title"].as_str())
            .map(str::to_string)
            .collect()
    }

    /// Say which fields a padded `set` did not clear (D325): the clearable
    /// ones sent as `null` that hold a value now. Padding and a clear look the
    /// same on the wire, so a caller who meant the second has to be told.
    pub(super) fn nulls_hint(&self, prepared: &PreparedCall) -> Option<String> {
        if prepared.padding.is_empty() {
            return None;
        }
        let read = json!({ "ref": prepared.args["ref"], "annotations_limit": 0 });
        let now = dispatch(self.engine, "task.get", &read).ok()?;
        let holds = |f: &str| !now[f].is_null() && !(f == "tracked" && now[f] == "PT0S");
        let kept: Vec<String> = prepared
            .padding
            .iter()
            .filter(|f| roster::CLEARABLE.contains(&f.as_str()) && holds(f))
            .map(|f| format!("`{f}`"))
            .collect();
        (!kept.is_empty()).then(|| {
            format!(
                "not cleared: {}. `set` named every field, so its nulls were read as not \
                 sent. To clear a field, name it in `clear`.",
                kept.join(", ")
            )
        })
    }
}
