//! The tools `tools/list` publishes (D291): sixteen, grouped by object and by
//! effect, each a thin router over the per-action rows of
//! [`super::TOOL_SPECS`].
//!
//! An action names the earlier tool it replaces and how its arguments map
//! onto that tool's. The call then runs through that tool's own
//! `prepare_args` / `present` rows and dispatches its method with the same
//! params, so its events, rev pins, claims, budgets and views are the earlier
//! tool's by construction, not by a copy kept in step.
//!
//! Grouped by effect because MCP hints and host permissions are per tool: a
//! tool holding a read beside a write loses `readOnlyHint`, and a host may
//! then prompt on plain reads. So the reads are read-only tools, the permanent
//! deletes sit together behind `tasqx_remove` (D64's gate), and every other
//! tool holds additive or updating writes. The hints are derived from the
//! actions, never typed beside them.

use super::{listing::tool_specs, spec::ToolSpec};

mod reads;
mod resolve;
mod schema;
mod store_writes;
mod task_writes;

pub(super) use resolve::CLEARABLE;
pub(super) use schema::schema_of;

/// How one of the new tool's arguments reaches the earlier tool.
pub(super) enum Arg {
    /// The new tool's `.0` is the earlier tool's `.1`.
    Rename(&'static str, &'static str),
    /// `.0` names a check by id or by its 1-based position: the earlier
    /// tool's `check_id` or `position`.
    Check(&'static str),
    /// The object `.0` carries the earlier args `.1`, spread back out before
    /// dispatch. A caller that sends them flat is still understood.
    Group(&'static str, &'static [&'static str]),
    /// The earlier arg `.0` is pinned to `.1` and not listed.
    Fixed(&'static str, &'static str),
    /// `.0` is the earlier `.1`, a stable id only: a number, a digit string
    /// shorter than an id prefix, or any of the earlier args `.2` (positions)
    /// is refused, because a position shifts once a row is removed and a
    /// retried call would then remove a different row.
    StableId(&'static str, &'static str, &'static [&'static str]),
    /// D292: `.0` sent as `""` is forwarded as `null`, which clears it. It
    /// is the only clear here: a `null` is dropped as not sent (D325). The
    /// new tool's reading only; the earlier tool refuses `""` as it did.
    EmptyClears(&'static str),
    /// D292: the array `.0` names fields of the object `.1` to clear, each
    /// forwarded as `null`: `set: {due: null}` as the schema allows it.
    /// Only the names in [`CLEARABLE`]; one also set is refused.
    Clear(&'static str, &'static str),
    /// Earlier args the new tool does not list, still forwarded when sent:
    /// `client` is filled from the handshake, `replace_body` is named by the
    /// refusal that asks for it.
    Unlisted(&'static [&'static str]),
}

/// One action: the earlier tool it runs, and how its arguments map.
pub(super) struct Route {
    pub(super) action: &'static str,
    pub(super) tool: &'static str,
    pub(super) args: &'static [Arg],
}

/// How a call picks its action.
pub(super) enum Select {
    /// One action, named "".
    One,
    /// A string argument names the action; `default` answers its absence.
    Key {
        key: &'static str,
        default: Option<&'static str>,
    },
    /// A boolean argument: true runs the action named after it, absent or
    /// false runs the action named "".
    Flag(&'static str),
}

pub(super) struct Facade {
    pub(super) name: &'static str,
    pub(super) description: &'static str,
    pub(super) select: Select,
    pub(super) routes: &'static [Route],
    /// Shorter descriptions for properties the earlier tools describe at
    /// length, or describe differently per tool.
    pub(super) props: &'static [(&'static str, &'static str)],
    /// Properties of the new tool alone, consumed by the router: name, JSON
    /// type, description.
    pub(super) extra: &'static [(&'static str, &'static str, &'static str)],
    /// `tasqx_start_task`: `claim: true` claims the task, in the start's own
    /// transaction (D291), so its hints count `task.claim` as well.
    pub(super) claim: bool,
    /// Listed by `--tools core`.
    pub(super) core: bool,
}

const fn one(tool: &'static str, args: &'static [Arg]) -> Route {
    Route {
        action: "",
        tool,
        args,
    }
}

const fn act(action: &'static str, tool: &'static str, args: &'static [Arg]) -> Route {
    Route { action, tool, args }
}

const fn action(default: Option<&'static str>) -> Select {
    Select::Key {
        key: "action",
        default,
    }
}

/// D332: the refusal that needs it names it, so no prompt pays for listing it.
const UNLISTED_REPLACE: Arg = Arg::Unlisted(&["replace_body"]);

/// The roster, in `tools/list` order: reads first.
pub(super) static FACADES: &[Facade] = &[
    reads::NEXT,
    reads::LIST_TASKS,
    reads::GET_TASK,
    reads::SEARCH_MEMORY,
    reads::REPORT,
    reads::BROWSE,
    task_writes::ADD_TASK,
    task_writes::START_TASK,
    task_writes::COMPLETE_TASK,
    task_writes::MODIFY_TASK,
    task_writes::ANNOTATE_TASK,
    task_writes::WORK,
    store_writes::MEMORY,
    store_writes::NOTE,
    store_writes::PROJECT,
    store_writes::REMOVE,
];

pub(super) fn find(name: &str) -> Option<&'static Facade> {
    FACADES.iter().find(|f| f.name == name)
}

pub(super) fn legacy(name: &str) -> &'static ToolSpec {
    tool_specs()
        .iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("the roster routes to `{name}`, which has no spec"))
}

impl Facade {
    pub(super) fn specs(&self) -> impl Iterator<Item = &'static ToolSpec> + '_ {
        self.routes.iter().map(|r| legacy(r.tool))
    }

    /// Every spec a call can run, the claim step included.
    fn effects(&self) -> Vec<&'static ToolSpec> {
        let mut all: Vec<&ToolSpec> = self.specs().collect();
        if self.claim {
            all.push(legacy("tasqx_claim_task"));
        }
        all
    }

    pub(super) fn write(&self) -> bool {
        self.effects().iter().any(|s| s.write)
    }

    pub(super) fn destructive(&self) -> bool {
        self.effects().iter().any(|s| s.destructive)
    }

    pub(super) fn idempotent(&self) -> bool {
        self.effects().iter().all(|s| s.idempotent)
    }

    fn select_key(&self) -> Option<&'static str> {
        match self.select {
            Select::Key { key, .. } | Select::Flag(key) => Some(key),
            Select::One => None,
        }
    }

    fn action_names(&self) -> String {
        self.routes
            .iter()
            .map(|r| r.action)
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// How an earlier tool's name is reached now: the new tool and the words
/// that pick its action, for the deprecation note.
pub(super) fn replacement(legacy_name: &str) -> Option<(&'static str, String)> {
    for f in FACADES {
        let actions: Vec<&str> = f
            .routes
            .iter()
            .filter(|r| r.tool == legacy_name)
            .map(|r| r.action)
            .collect();
        let Some(first) = actions.first() else {
            continue;
        };
        let how = match f.select {
            Select::One => String::new(),
            Select::Flag(key) if !first.is_empty() => format!(" with `{key}: true`"),
            Select::Flag(_) => String::new(),
            Select::Key { key, .. } => {
                let quoted: Vec<String> = actions.iter().map(|a| format!("\"{a}\"")).collect();
                format!(" with `{key}: {}`", quoted.join(" | "))
            }
        };
        return Some((f.name, how));
    }
    None
}
