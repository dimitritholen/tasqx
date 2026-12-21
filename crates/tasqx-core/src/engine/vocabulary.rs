//! The closed lists and limits the engine validates against and publishes.

/// The config key holding the default project name (inherited by `task.add`).
pub(crate) const DEFAULT_PROJECT_KEY: &str = "default_project";

/// The axes `report.summary` can group by. **First entry is the default** when
/// the caller omits `group_by`.
///
/// This is the source of truth:
/// [`Engine::report_summary`](super::Engine::report_summary) validates against it
/// and builds its rejection message from it, and the MCP tool schema
/// renders its JSON-Schema `enum` from it. Those two lists used
/// to be typed out separately, and the MCP one is what an agent reads to decide
/// what it may send — so a drifted schema either forbids a valid axis forever
/// or produces calls the engine rejects, with no test anywhere going red.
pub const SUMMARY_GROUP_BY: [&str; 3] = ["project", "status", "priority"];

/// The metrics `report.summary` can emit per group. `count` is always present;
/// the rest are opt-in via the `metrics` param.
///
/// Source of truth for the same reason as [`SUMMARY_GROUP_BY`]: the MCP schema's
/// `enum` is built from this, and a test drives every entry through the engine
/// to prove the name still produces a field.
///
/// The `tokens_*` metrics roll up the per-task token measurements (#11) and are
/// emitted as JSON integers, never ISO durations: a token count is a cardinal
/// number, and the JSON type of a metric is frozen from its first release.
/// There are exactly four buckets: the blended `tokens_total` left the
/// vocabulary with D50, so a downstream sum is an explicit choice, never an
/// ambient default. `tokens_unsplit` (D167) is not a fifth bucket but the sum
/// of counts a reporter could not split at all, kept apart from the four.
pub const SUMMARY_METRICS: [&str; 9] = [
    "count",
    "est_total",
    "overdue",
    "tracked_total",
    "tokens_in",
    "tokens_out",
    "tokens_cache_read",
    "tokens_cache_creation",
    "tokens_unsplit",
];

/// The metrics `report.outcomes` can emit per group (D137). Unlike
/// [`SUMMARY_METRICS`] there is no always-present one and no default subset:
/// omitting `metrics` emits all of them, because the point of the report is the
/// set read together — a rework rate without the cost beside it invites the
/// wrong fix.
///
/// Source of truth for the same reason as [`SUMMARY_GROUP_BY`]: the engine
/// validates against it, its rejection message is built from it, and the MCP
/// tool schema renders its `enum` from it.
///
/// Each name is what the metric MEASURES, never a verdict about it: `silent` is
/// completions carrying no annotation, not "bad completions". D137 refuses a
/// composite score for the same reason these stay five names — the blend
/// destroys the split that makes a figure actionable.
pub(crate) const OUTCOME_METRICS: [&str; 9] = [
    "rework",
    "calibration",
    "cost",
    "silent",
    "abandonment",
    // D139. Its denominator is completions that HAD a budget, not every
    // completion: a rate over all of them would shrink as unbudgeted work
    // landed, which would read as improvement and be nothing of the kind.
    "overrun",
    // D138. Its denominator is completions that HAD criteria, for the same
    // reason `overrun`'s is completions that had a budget: a rate over every
    // completion would shrink as uncriteriaed work landed.
    "unproven",
    // D150. Completions that overrode open blockers with `force`. Its
    // denominator IS completions, like `rework`'s and unlike the two above:
    // every completion could have been a forced one, so there is no smaller
    // population to measure it against.
    "forced",
    // D227. Completions of a task nobody briefed and whose start carried no
    // memory. Its denominator is completions, like `silent`'s: the read side
    // is measured as the write side is.
    "unbriefed",
];

/// `memory.search`'s default page when the caller names no `limit`.
///
/// A named constant because three places need the same number and one of them
/// is a different crate's concern: the engine applies it, and the MCP
/// transport's D136 brief-fitting uses it as the ceiling it bisects down from.
/// A transport bisecting from a hardcoded 10 while the engine served 20 would
/// silently cap every brief at half the hits.
pub(crate) const MEMORY_SEARCH_LIMIT: u64 = 10;

/// The most hits one MCP `tasqx_search_memory` page asks for (D292), the
/// schema's `limit` maximum: past it a caller pages with `offset`. The
/// engine takes any limit; the transport cuts every page to its byte budget.
pub(crate) const MEMORY_SEARCH_MAX_LIMIT: u64 = 100;

/// How many #101 standing docs one scope holds before `memory.add` says so.
///
/// A standing doc is re-read every session by design (D156), so the cost of
/// one is paid on every turn forever — which makes an unbounded pile of them
/// the failure mode, not a missing doc. The cap is a HINT on the add that
/// crosses it, never a refusal: the engine cannot know which of sixteen
/// rulings is the redundant one, and losing a correction to a hard limit is
/// worse than reading one line too many. Fifteen because the rules a project
/// actually re-states fit in that many and a longer list is a document, not a
/// set of standing orders.
pub const STANDING_SOFT_CAP: usize = 15;

/// D249: the longest standing-doc title, in BYTES, that is not warned about.
/// A session whose MCP handshake overflows its budget sees only the titles
/// (D157), so a title has to carry the rule on its own. A warning on the write
/// that makes a title longer, never a refusal: a legacy doc keeps its title
/// and stays editable.
pub const STANDING_TITLE_MAX: usize = 120;

/// `task.brief`'s own default memory page, and deliberately smaller than
/// [`MEMORY_SEARCH_LIMIT`] (D154).
///
/// A caller's `memory.search` query is a QUESTION — someone typed those words
/// and wants what they turn up — while the brief's is a derived bag of words
/// taken from the task's title, tags and project. A derived query earns a
/// shorter page: measured 2026-09-16 on the real store, the brief's ten hits
/// were ~4 KB of a 6.8 KB response, and the agent reading it opened at most two
/// of them. Five keeps D147's reservation intact — `ceil(5 / 2)` is three doc
/// slots, so a ruling still cannot be buried under a sibling task's notes — and
/// an explicit `memory_limit` is answered exactly as asked, at any size.
pub(crate) const BRIEF_MEMORY_LIMIT: u64 = 5;
