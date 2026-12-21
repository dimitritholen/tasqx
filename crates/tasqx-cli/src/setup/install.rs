//! Installing one item: what the user agreed to, held against the state it is
//! in now.

use super::child_process::startable;
use super::items::Item;
use super::register::register_mcp;
use super::status::{skill_path, status, Status};
use super::Home;
use crate::agent_cli::find;

/// What installing one item did, as the word a result line prints.
pub(super) struct Outcome {
    pub(super) said: String,
    pub(super) failed: bool,
}

impl Outcome {
    fn done(said: &str) -> Self {
        Outcome {
            said: said.to_string(),
            failed: false,
        }
    }

    fn failed(said: String) -> Self {
        Outcome { said, failed: true }
    }
}

/// What the user agreed to have done with an item.
#[derive(Clone)]
pub(super) enum Consent {
    /// `--yes`: whatever is not there yet.
    Missing,
    /// `--force`: what differs too.
    Replace,
    /// A check on the screen, which showed this state: what it announced for
    /// that state and nothing else.
    Shown(Status),
}

pub(super) fn install(item: &Item, home: &Home, consent: Consent) -> Outcome {
    // Before the config is read: what Windows says of a file on a network is not
    // the same every time, and one it cannot read would hide this (task #211).
    let client = find(item.tool.bin).filter(|_| item.skill.is_none());
    if let Some(Err(said)) = client.map(|found| startable(item.tool, home, &found)) {
        return Outcome::failed(said);
    }
    let st = status(item, home);
    let force = match consent {
        Consent::Missing => false,
        Consent::Replace => true,
        Consent::Shown(shown) => {
            let there = matches!(st, Status::Current | Status::Installed);
            if st != shown && !there {
                return Outcome::failed(format!(
                    "failed: left alone, it changed from `{}` to `{}` while setup ran; \
                     run setup again",
                    shown.label(),
                    st.label()
                ));
            }
            true
        }
    };
    act(item, home, st, force)
}

/// Brings `item` from the state `st` it was found in to the one setup installs.
/// `force` replaces what differs.
pub(super) fn act(item: &Item, home: &Home, st: Status, force: bool) -> Outcome {
    let ok = Outcome::done;
    let differs = st == Status::Differs;
    match (item.skill, st) {
        (_, Status::Current) => ok("already current"),
        (None, Status::Installed) => ok("already installed"),
        (_, Status::Unreadable(why)) => Outcome::failed(format!(
            "failed: {why}; fix that file, then run setup again"
        )),
        (Some(_), Status::Differs) if !force => {
            ok("kept, differs from the bundled copy — rerun with --force to replace it")
        }
        (None, Status::Differs) if !force => ok(
            "kept, does not run `tasqx mcp serve --scope write` — rerun with --force to replace it",
        ),
        (Some(body), _) => {
            let path = skill_path(&home.dir, item);
            match crate::verbs::write_atomically(&path, body) {
                Ok(()) if differs => ok("updated"),
                Ok(()) => ok("installed"),
                Err(e) => Outcome::failed(format!("failed: {}", e.message)),
            }
        }
        (None, _) => register_mcp(item.tool, home, differs),
    }
}
