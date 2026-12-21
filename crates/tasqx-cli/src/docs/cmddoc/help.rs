//! Looking a verb up, and the block clap appends to its help.

use super::{CmdDoc, COMMAND_REF};

/// Resolve a verb or alias to its record.
pub fn find(verb: &str) -> Option<&'static CmdDoc> {
    COMMAND_REF
        .iter()
        .find(|d| d.verb == verb || d.aliases.contains(&verb))
}

/// The plain-text block clap appends to a command's help (both `-h` and
/// `--help`). Empty string for an unknown verb, so `after_help("nope")`
/// harmlessly contributes nothing.
pub fn after_help(verb: &str) -> String {
    let Some(d) = find(verb) else {
        return String::new();
    };
    let mut s = String::new();
    s.push_str("EXAMPLES\n");
    for e in d.examples {
        s.push_str("  ");
        s.push_str(e.cmd);
        // #229 item 14: `ex_norun(cmd, "")` sets `note: Some("")`, so a
        // bare `if let Some` printed the `#` marker with nothing after it —
        // guarded here so an empty note can never render a dangling comment,
        // on top of fixing the four call sites that produced one.
        if let Some(n) = e.note.filter(|n| !n.is_empty()) {
            s.push_str("    # ");
            s.push_str(n);
        }
        s.push('\n');
    }
    if !d.notes.is_empty() {
        s.push('\n');
        for (i, n) in d.notes.iter().enumerate() {
            s.push_str(if i == 0 { "NOTE  " } else { "      " });
            s.push_str(n);
            s.push('\n');
        }
    }
    if !d.see_also.is_empty() {
        s.push_str("\nSee also: ");
        s.push_str(&d.see_also.join(" · "));
        s.push_str("        Full manual: tasqx manual\n");
    }
    s
}

#[cfg(test)]
pub(super) fn verbs() -> Vec<&'static str> {
    COMMAND_REF.iter().map(|d| d.verb).collect()
}
