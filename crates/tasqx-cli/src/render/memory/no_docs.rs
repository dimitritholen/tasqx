//! `tasqx memory list` with no doc to show: which docs are missing, and how to
//! get one (task #217).

use jiff::Timestamp;
use serde_json::Value;

use super::memory_table;
use crate::render::san;
use crate::theme::Ctx;

/// `tasqx memory list` off a terminal, for the `params` that were sent to
/// `memory.list`: the table, or one line that says why there is none.
pub fn memory_list(ctx: &Ctx, result: &Value, params: &Value, now: Timestamp) -> String {
    let filter = DocFilter::from_params(params);
    let has_rows = result["docs"].as_array().is_some_and(|d| !d.is_empty());
    match result["total"].as_u64().unwrap_or(0) {
        _ if has_rows => memory_table(ctx, result, now),
        0 => format!("{}\n", filter.nothing_found()),
        n if filter == DocFilter::default() => {
            format!("No docs on this page; the store holds {n}.\n")
        }
        n => format!("No docs on this page; the filter keeps {n}.\n"),
    }
}

/// The projects a list of docs was narrowed to (D250).
#[derive(Debug, Default, PartialEq, Eq)]
enum Scope<'a> {
    #[default]
    All,
    Project(&'a str),
    ProjectAndUnscoped(&'a str),
    Unscoped,
}

/// What a list of docs was narrowed to.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct DocFilter<'a> {
    scope: Scope<'a>,
    standing: bool,
}

impl<'a> DocFilter<'a> {
    /// The filter of the memory browser, which narrows by project only.
    pub(crate) fn of_project(project: Option<&'a str>) -> Self {
        Self {
            scope: project.map_or(Scope::All, Scope::Project),
            standing: false,
        }
    }

    fn from_params(params: &'a Value) -> Self {
        let on = |key: &str| params[key].as_bool() == Some(true);
        let scope = match params["project"].as_str() {
            Some(p) if on("include_unscoped") => Scope::ProjectAndUnscoped(p),
            Some(p) => Scope::Project(p),
            None if on("unscoped_only") => Scope::Unscoped,
            None => Scope::All,
        };
        Self {
            scope,
            standing: on("standing"),
        }
    }

    /// Which docs there are none of, and the commands that make one.
    pub(crate) fn nothing_found(&self) -> String {
        let (within, project_flag) = match self.scope {
            Scope::All => (String::new(), ""),
            Scope::Project(p) => (format!(" in project {}", san(p)), " --project <name>"),
            Scope::ProjectAndUnscoped(p) => (
                format!(" in project {} or without a project", san(p)),
                " --project <name>",
            ),
            Scope::Unscoped => (" without a project".to_string(), ""),
        };
        let add = format!("`tasqx memory add <title> <body>{project_flag}");
        if self.standing {
            return format!(
                "No memory doc{within} is standing. {add} --standing` stores one, and \
                 `tasqx memory update <id> --standing true` makes a stored one standing."
            );
        }
        let yet = if self.scope == Scope::All { " yet" } else { "" };
        format!("No memory docs{within}{yet}. {add}` stores one.")
    }
}
