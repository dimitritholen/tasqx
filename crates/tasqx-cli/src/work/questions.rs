//! What `work` settles before anything is written: the task, the agent, and
//! what it refuses to ask.

use tasqx_core::ApiError;

use crate::backend::Backend;
use crate::config;
use crate::tui::pick_screen::Chosen;

use super::agent_choice::{choose_agent, installed, setting, Choice};

/// A ref is a short id or a UUID. Anything else is words, which `work` does
/// not search yet.
pub(super) fn is_ref(r: &str) -> bool {
    let r = r.trim();
    (!r.is_empty() && r.chars().all(|c| c.is_ascii_digit()))
        || (r.len() == 36 && r.chars().all(|c| c.is_ascii_hexdigit() || c == '-'))
}

pub(super) fn ask_refusal(options: &[&str]) -> ApiError {
    ApiError::bad_request(format!(
        "`tasqx work` would ask which agent to launch, and this is not a terminal: \
         pass `--agent {}` (or one of {}), or set `work.agent` once",
        options[0],
        options.join(", ")
    ))
}

/// Everything `work` refuses without a store and without asking, so it runs
/// above the store-open (a refusal creates no database, as `pick`'s does
/// not). Off a terminal, every question is a refusal naming what to pass.
pub(crate) fn refusal(r: Option<&str>, flag: Option<&str>, interactive: bool) -> Option<ApiError> {
    if let Some(r) = r.filter(|r| !is_ref(r)) {
        return Some(ApiError::bad_request(format!(
            "`tasqx work` takes a task id, and {r:?} is not one — add the work with \
             `tasqx add` first, then `tasqx work <id>`"
        )));
    }
    let remembered = config::toml_value(None, setting());
    match choose_agent(flag, remembered.as_deref(), &installed()) {
        Err(e) => return Some(e),
        Ok(Choice::Ask(options)) if !interactive => return Some(ask_refusal(&options)),
        Ok(_) => {}
    }
    if r.is_none() && !interactive {
        return Some(ApiError::bad_request(
            "`tasqx work` would open the task browser, and this is not a terminal: \
             name the task with `tasqx work <ref>`",
        ));
    }
    None
}

/// The task a launch is for.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Target {
    /// The ref on the command line, as it was typed.
    Ref(String),
    /// The task on the marked row of the chooser.
    Shown(Chosen),
}

/// What settles the agent [`decide`] launches: the `--agent` flag, the
/// remembered choice, the agents on PATH, and whether the reader can be asked.
pub(super) struct AgentQuestion<'a> {
    pub(crate) flag: Option<&'a str>,
    pub(crate) remembered: Option<&'a str>,
    pub(crate) installed: &'a [&'static str],
    pub(crate) interactive: bool,
}

/// Every question `work` asks, before anything is written: the task (the
/// browser, when no ref was given) and the agent. `None` when the reader
/// left one; otherwise the task, the agent, and whether the agent was the
/// answer to the question (and so is to be remembered).
pub(super) fn decide(
    be: &mut Backend,
    r: Option<String>,
    agent: AgentQuestion<'_>,
    pick: impl FnOnce(&mut Backend) -> Result<Option<Chosen>, ApiError>,
    ask: impl FnOnce(&[&'static str]) -> Option<&'static str>,
) -> Result<Option<(Target, &'static str, bool)>, ApiError> {
    let target = match r {
        Some(r) => Target::Ref(r.trim().to_string()),
        None => match pick(be)? {
            Some(chosen) => Target::Shown(chosen),
            None => return Ok(None),
        },
    };
    Ok(
        match choose_agent(agent.flag, agent.remembered, agent.installed)? {
            Choice::Use(a) => Some((target, a, false)),
            Choice::Ask(options) if !agent.interactive => return Err(ask_refusal(&options)),
            Choice::Ask(options) => ask(&options).map(|a| (target, a, true)),
        },
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tasqx_core::Engine;

    use super::*;

    #[test]
    fn a_ref_is_digits_or_a_uuid_and_nothing_else() {
        assert!(is_ref("12"));
        assert!(is_ref("01a17cf7-4b13-7377-9a63-a24cd4582286"));
        assert!(!is_ref("login bug"));
        assert!(!is_ref(""));
        assert!(!is_ref("12a"));
    }

    /// Cancel at any question writes nothing: leaving the browser, or the
    /// agent question, ends `decide` with the store exactly as it was.
    #[test]
    fn leaving_a_question_writes_nothing() {
        let mut be = Backend::Local(Engine::open_in_memory().unwrap());
        be.call("task.add", &json!({ "title": "t" })).unwrap();
        let count = |be: &mut Backend| {
            be.call("event.list", &json!({ "limit": 500 })).unwrap()["events"]
                .as_array()
                .map_or(0, Vec::len)
        };
        let before = count(&mut be);
        let both = &["claude", "codex"][..];

        // The browser, left.
        let left = decide(
            &mut be,
            None,
            AgentQuestion {
                flag: None,
                remembered: None,
                installed: both,
                interactive: true,
            },
            |_| Ok(None),
            |_| panic!("asked about the agent after the browser was left"),
        );
        assert_eq!(left.unwrap(), None);
        // The agent question, left.
        let left = decide(
            &mut be,
            Some("1".into()),
            AgentQuestion {
                flag: None,
                remembered: None,
                installed: both,
                interactive: true,
            },
            |_| unreachable!(),
            |_| None,
        );
        assert_eq!(left.unwrap(), None);
        let shown = Chosen {
            short_id: 1,
            id: "0197f000-0000-7000-8000-000000000001".into(),
        };
        // Answered: the answer is to be remembered, a flag is not.
        let answered = decide(
            &mut be,
            None,
            AgentQuestion {
                flag: None,
                remembered: None,
                installed: both,
                interactive: true,
            },
            |_| Ok(Some(shown.clone())),
            |o| Some(o[1]),
        );
        assert_eq!(
            answered.unwrap(),
            Some((Target::Shown(shown), "codex", true))
        );
        let flagged = decide(
            &mut be,
            Some("1".into()),
            AgentQuestion {
                flag: Some("claude"),
                remembered: None,
                installed: both,
                interactive: true,
            },
            |_| unreachable!(),
            |_| unreachable!(),
        );
        assert_eq!(
            flagged.unwrap(),
            Some((Target::Ref("1".into()), "claude", false))
        );
        // Off a terminal the question is a refusal, never asked.
        let refused = decide(
            &mut be,
            Some("1".into()),
            AgentQuestion {
                flag: None,
                remembered: None,
                installed: both,
                interactive: false,
            },
            |_| unreachable!(),
            |_| unreachable!(),
        );
        assert!(refused.unwrap_err().message.contains("--agent claude"));

        assert_eq!(count(&mut be), before, "a question wrote to the store");
        let t = be.call("task.get", &json!({ "ref": "1" })).unwrap();
        assert!(
            t["claimed_by"].is_null() && t["active_since"].is_null(),
            "{t}"
        );
    }
}
