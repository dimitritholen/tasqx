//! `tasqx setup` (DESIGN.md D159, amended by D158's successor for #696): the
//! Claude Code, Codex CLI and Gemini CLI integrations, installed from what
//! this binary carries.
//!
//! Two items per tool, three for Claude Code (D310). `mcp` is the user-level MCP registration, read out of
//! the tool's own config file and written only through that tool's
//! `mcp add` — each tool rewrites its config while it runs, so a second writer
//! would race it. The skills are the repository's own `SKILL.md` files,
//! compiled in, so the skills a user installs are the ones that match the
//! tasqx they run. A tool is listed only when its binary (`claude`, `codex`,
//! `gemini`) is on `PATH`.
//!
//! A skill's state is a byte comparison and nothing more: absent, equal, or
//! different. A different file is either an older bundled copy or the user's
//! own edit, and without a record of what was installed those two cannot be
//! told apart, so both are kept unless `--force` (or a tick on the screen)
//! says to replace them.

// ponytail: no install manifest, so an outdated copy reads as `differs`; a
// hash of each shipped version would tell "old" from "edited" if that matters.

use std::path::{Path, PathBuf};

use serde_json::json;
use tasqx_core::ApiError;

use crate::theme::Ctx;
use crate::tui;

mod agent_tools;
mod child_process;
mod install;
mod items;
mod mcp_config;
mod on_path;
mod register;
mod screen;
mod status;
mod tables;
#[cfg(test)]
mod tests;

pub use items::{Item, ITEMS};
pub use status::Status;

use install::{install, Consent};
use screen::screen;
use status::status;
use tables::{list, rows};

/// What `run` prints when none of the supported tools is on `PATH` (D224).
const NO_TOOL_HINT: &str = "no supported agent tool found on PATH: install Claude Code \
    (npm install -g @anthropic-ai/claude-code), Codex (npm install -g @openai/codex) or \
    Gemini CLI (npm install -g @google/gemini-cli), then run `tasqx setup` again.";

/// The nudge `run` prints when `ripwire` is not on `PATH`, and the same words
/// `tasqx setup --help` shows for the same case (D178, `cmddoc.rs`), so the
/// two cannot drift apart. Names the upstream repository — ripwire ships no
/// Homebrew formula and no Scoop manifest tasqx could depend on — but never a
/// package name tasqx would have to keep current, and runs no download.
pub(crate) const RIPWIRE_INSTALL_HINT: &str =
    "ripwire not found on PATH: install it from https://github.com/redhat-et/ripwire and put \
     it on PATH.";

/// The home setup reads and writes, and whether `--home` named it.
pub struct Home {
    pub dir: PathBuf,
    /// `--home` was given: user config is written under `dir` only (D316).
    pub given: bool,
}

/// The items `--only` names (`claude:` is optional), in `ITEMS` order, among
/// the tools on offer; all of those when it names none.
fn select(only: &[String]) -> Result<Vec<&'static Item>, ApiError> {
    let offered: Vec<&'static Item> = ITEMS.iter().filter(|i| i.tool.offered()).collect();
    let bare = |n: &str| n.strip_prefix("claude:").unwrap_or(n).to_string();
    for n in only {
        let n = bare(n);
        match ITEMS.iter().find(|i| i.name == n) {
            None => {
                let valid: Vec<&str> = offered.iter().map(|i| i.name).collect();
                return Err(ApiError::bad_request(format!(
                    "unknown setup item {n:?}; the items are {}",
                    valid.join(", ")
                )));
            }
            Some(i) if !i.tool.offered() => {
                return Err(ApiError::bad_request(format!(
                    "{n:?} needs `{}` on PATH, and it is not",
                    i.tool.bin
                )));
            }
            Some(_) => {}
        }
    }
    Ok(offered
        .into_iter()
        .filter(|i| only.is_empty() || only.iter().any(|n| bare(n) == i.name))
        .collect())
}

fn home_dir(flag: Option<&Path>) -> Result<Home, ApiError> {
    match flag {
        Some(p) => Ok(Home {
            dir: p.to_path_buf(),
            given: true,
        }),
        None => directories::BaseDirs::new()
            .map(|d| Home {
                dir: d.home_dir().to_path_buf(),
                given: false,
            })
            .ok_or_else(|| {
                ApiError::bad_request("cannot determine your home directory; pass --home <DIR>")
            }),
    }
}

fn apply(ctx: &Ctx, home: &Home, chosen: Vec<(&Item, Consent)>) -> crate::CmdOutcome {
    let mut cells = Vec::new();
    let mut doc = Vec::new();
    let mut failed = false;
    for (item, consent) in chosen {
        let o = install(item, home, consent);
        failed |= o.failed;
        doc.push(
            json!({ "name": item.name, "outcome": o.said, "status": status(item, home).label() }),
        );
        cells.push((item.name, o.said, o.failed));
    }
    let text = rows(ctx, &cells);
    if failed {
        return Err(ApiError::internal(format!("setup did not finish:\n{text}")));
    }
    Ok((
        json!({ "home": home.dir.display().to_string(), "items": doc }),
        text,
    ))
}

/// The flags, as `execute` hands them over.
pub struct Args<'a> {
    pub list: bool,
    pub yes: bool,
    pub force: bool,
    pub only: &'a [String],
    pub home: Option<&'a Path>,
    pub json: bool,
}

pub fn run(ctx: &Ctx, a: Args) -> crate::CmdOutcome {
    let items = select(a.only)?;
    let home = home_dir(a.home)?;
    let (json, mut text) = if a.yes {
        let consent = if a.force {
            Consent::Replace
        } else {
            Consent::Missing
        };
        let chosen: Vec<(&Item, Consent)> = items.iter().map(|i| (*i, consent.clone())).collect();
        apply(ctx, &home, chosen)?
    } else if a.list || a.json || items.is_empty() || !tui::is_interactive(&ctx.caps) {
        list(ctx, &home, &items)
    } else {
        screen(ctx, &home, &items)?
    };
    if !ITEMS.iter().any(|i| i.tool.offered()) {
        text.push_str(&ctx.paint("muted", NO_TOOL_HINT));
        text.push('\n');
    }
    // D178: tasqx never fetches ripwire, only says once whether it is there;
    // silent when found, so this never grows into a nag on every run.
    if !tasqx_core::mcp::ripwire_on_path() {
        text.push('\n');
        text.push_str(&ctx.paint("muted", RIPWIRE_INSTALL_HINT));
        text.push('\n');
    }
    Ok((json, text))
}
