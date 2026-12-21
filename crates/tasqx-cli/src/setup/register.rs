//! Registering the MCP server through a tool's own `mcp add`, and reading back
//! that it is there.

use std::time::Duration;

use serde_json::Value;

use super::agent_tools::Tool;
use super::child_process::cli;
use super::install::Outcome;
use super::mcp_config::{config_path, is_ours, mcp_entry};
use super::Home;

/// How long a registration may take to appear once the client has exited, and
/// how often setup looks.
pub(super) const SETTLES: Duration = Duration::from_secs(2);

pub(super) const LOOKS: Duration = Duration::from_millis(50);

/// What `read` finds once `tasqx`'s own registration is there, or at the end of
/// `SETTLES`: a client may hand the write to a process that outlives it. It
/// looks before it pauses, so one that is there at once is not waited for.
pub(super) fn settled(
    mut read: impl FnMut() -> Result<Option<Value>, String>,
    mut pause: impl FnMut(Duration),
) -> Result<Option<Value>, String> {
    let mut waited = Duration::ZERO;
    loop {
        let there = read();
        if matches!(&there, Ok(Some(e)) if is_ours(e)) || waited >= SETTLES {
            return there;
        }
        pause(LOOKS);
        waited += LOOKS;
    }
}

/// `<tool> mcp add`, after `<tool> mcp remove` when `replace`; a failed remove
/// adds nothing. The exit code is not the proof: Gemini logs a config it could
/// not write and exits 0, so the registration is read back (D326).
pub(super) fn register_mcp(tool: &Tool, home: &Home, replace: bool) -> Outcome {
    let steps: &[&[&str]] = if replace {
        &[tool.mcp_remove, tool.mcp_add]
    } else {
        &[tool.mcp_add]
    };
    let read = || mcp_entry(tool, home);
    let before = read();
    let ran = steps.iter().try_for_each(|argv| cli(tool, home, argv));
    let there = match ran {
        Ok(()) => settled(read, std::thread::sleep),
        Err(_) => read(),
    };
    let done = ran.and_then(|()| {
        let file = config_path(tool, home);
        let but = match &there {
            Ok(Some(e)) if is_ours(e) => return Ok(()),
            Ok(Some(_)) => format!(
                "{} has a tasqx server that runs something else",
                file.display()
            ),
            Ok(None) => format!("{} has no tasqx server", file.display()),
            Err(why) => why.clone(),
        };
        Err(format!(
            "failed: `{} mcp add` exited 0, but {but}",
            tool.bin
        ))
    });
    match done {
        Ok(()) => Outcome {
            said: if replace { "updated" } else { "installed" }.to_string(),
            failed: false,
        },
        Err(mut said) => {
            if replace {
                said.push_str(match &there {
                    Ok(None) => "; your old registration was removed and nothing is in its place",
                    Ok(Some(_)) if there == before => "; your old registration is still there",
                    Ok(Some(_)) => {
                        "; your old registration is gone and another tasqx entry is there now"
                    }
                    Err(_) => "",
                });
            }
            Outcome { said, failed: true }
        }
    }
}
