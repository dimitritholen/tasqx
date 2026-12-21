//! Code fences as the site's terminal blocks.

use crate::docs::parts::pre_plain;
use crate::docs::term::{snippet, term_screen, term_screen_bare};

/// A fence. `console` is a terminal; anything else is a plain block.
pub(super) fn fence(lang: &str, text: &str) -> String {
    let text = text.trim_end_matches('\n');
    if lang == "console" {
        session(text)
    } else {
        pre_plain(text)
    }
}

/// A fence whose output is the captured screen `name`. Its `$ ` lines are the
/// command; a fence without one shows the screen alone.
pub(super) fn fixture(name: &str, text: &str) -> String {
    let cmd: Vec<&str> = text.lines().filter_map(|l| l.strip_prefix("$ ")).collect();
    if cmd.is_empty() {
        term_screen_bare(name)
    } else {
        term_screen(&cmd.join("\n"), name)
    }
}

/// A terminal session as one block per command that printed something.
///
/// The files write a fence two ways. Most are commands to run, one per line and
/// with no prompt. A few show a session: a `$ ` line is the command and the
/// lines under it are what it printed.
fn session(text: &str) -> String {
    if !text.lines().any(|l| l.starts_with("$ ")) {
        return snippet(text, "");
    }
    let mut blocks: Vec<(Vec<&str>, Vec<&str>)> = Vec::new();
    for line in text.lines() {
        match (line.strip_prefix("$ "), blocks.last_mut()) {
            (Some(cmd), Some((cmds, printed))) if printed.is_empty() => cmds.push(cmd),
            (Some(cmd), _) => blocks.push((vec![cmd], Vec::new())),
            (None, Some((_, printed))) => printed.push(line),
            (None, None) => blocks.push((Vec::new(), vec![line])),
        }
    }
    blocks
        .iter()
        .map(|(cmds, printed)| {
            let printed = printed.join("\n");
            match cmds.is_empty() {
                true => pre_plain(&printed),
                false => snippet(&cmds.join("\n"), printed.trim_matches('\n')),
            }
        })
        .collect()
}
