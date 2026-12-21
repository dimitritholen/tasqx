//! Which agent CLI a launch uses: the flag, the remembered one, the ones on
//! PATH, or the answer to one question.

use std::io::Write;
use std::path::PathBuf;

use tasqx_core::ApiError;

use crate::config;

/// The agent CLIs `tasqx work` can launch, in the order a prompt offers them;
/// the first one found on PATH is the default under Enter.
pub const AGENTS: &[&str] = &["claude", "codex"];

/// How the agent is decided before anything is asked.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Choice {
    Use(&'static str),
    /// More than one is installed and none is remembered: ask among these.
    Ask(Vec<&'static str>),
}

/// `--agent`, else the remembered `work.agent` when it is still installed,
/// else the one agent on PATH, else a question among the installed ones.
pub(super) fn choose_agent(
    flag: Option<&str>,
    remembered: Option<&str>,
    installed: &[&'static str],
) -> Result<Choice, ApiError> {
    if let Some(f) = flag {
        return installed
            .iter()
            .find(|a| **a == f)
            .map(|a| Choice::Use(a))
            .ok_or_else(|| ApiError::not_found(format!("`{f}` is not on PATH"), None));
    }
    if let Some(a) = remembered.and_then(|r| installed.iter().find(|a| **a == r)) {
        return Ok(Choice::Use(a));
    }
    match installed {
        [] => Err(ApiError::not_found(
            "neither `claude` nor `codex` is on PATH — install one of them to use `tasqx work`",
            None,
        )),
        [one] => Ok(Choice::Use(one)),
        many => Ok(Choice::Ask(many.to_vec())),
    }
}

/// The agents found on PATH, in [`AGENTS`] order.
pub(super) fn installed() -> Vec<&'static str> {
    AGENTS
        .iter()
        .copied()
        .filter(|a| on_path(a).is_some())
        .collect()
}

/// Where `name` is on PATH.
///
/// shortcut: on Windows only `name.exe` and `name.cmd` are tried, not the
/// whole PATHEXT list; widen it if an agent ships another wrapper.
pub(super) fn on_path(name: &str) -> Option<PathBuf> {
    let names: Vec<String> = if cfg!(windows) {
        vec![format!("{name}.exe"), format!("{name}.cmd")]
    } else {
        vec![name.to_string()]
    };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
        .find(|p| p.is_file())
}

pub(super) fn setting() -> &'static config::Setting {
    config::find("work.agent").expect("work.agent is a setting")
}

/// The answer to the one agent question: Enter is the first option, a name
/// or its number picks it, anything else (`q`, EOF) cancels.
pub(super) fn parse_answer(line: &str, options: &[&'static str]) -> Option<&'static str> {
    let a = line.trim();
    if a.is_empty() {
        return options.first().copied();
    }
    if let Ok(n) = a.parse::<usize>() {
        return n.checked_sub(1).and_then(|i| options.get(i).copied());
    }
    options.iter().copied().find(|o| *o == a)
}

/// One line on stderr, one line read: the single pre-launch question.
pub(super) fn ask_agent(options: &[&'static str]) -> Option<&'static str> {
    let listed: Vec<String> = options
        .iter()
        .enumerate()
        .map(|(i, o)| format!("{}) {o}", i + 1))
        .collect();
    eprint!(
        "Launch which agent? {}  [Enter: {}, q: cancel] ",
        listed.join("  "),
        options[0]
    );
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    match std::io::stdin().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => parse_answer(&line, options),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agent_comes_from_the_flag_then_memory_then_path_then_one_question() {
        let both = &["claude", "codex"][..];
        assert_eq!(
            choose_agent(Some("codex"), Some("claude"), both).unwrap(),
            Choice::Use("codex")
        );
        assert!(
            choose_agent(Some("codex"), None, &["claude"]).is_err(),
            "a flag naming a missing agent"
        );
        assert_eq!(
            choose_agent(None, Some("codex"), both).unwrap(),
            Choice::Use("codex")
        );
        // A remembered agent that is gone no longer counts.
        assert_eq!(
            choose_agent(None, Some("codex"), &["claude"]).unwrap(),
            Choice::Use("claude")
        );
        assert_eq!(
            choose_agent(None, None, &["codex"]).unwrap(),
            Choice::Use("codex")
        );
        assert_eq!(
            choose_agent(None, None, both).unwrap(),
            Choice::Ask(both.to_vec())
        );
        let none = choose_agent(None, None, &[]).unwrap_err().message;
        assert!(none.contains("claude") && none.contains("codex"), "{none}");
    }

    #[test]
    fn enter_takes_the_default_and_anything_unknown_cancels() {
        let o = &["claude", "codex"][..];
        assert_eq!(parse_answer("\n", o), Some("claude"));
        assert_eq!(parse_answer(" codex \n", o), Some("codex"));
        assert_eq!(parse_answer("2", o), Some("codex"));
        assert_eq!(parse_answer("0", o), None);
        assert_eq!(parse_answer("3", o), None);
        assert_eq!(parse_answer("q", o), None);
    }
}
