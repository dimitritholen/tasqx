//! The commands, by what a reader is trying to do.

/// `(heading, commands)`, in reading order. Every command is in exactly one
/// group ([`super::tests::every_command_is_in_one_group`]).
pub(super) const COMMAND_GROUPS: [(&str, &[&str]); 7] = [
    (
        "Set up and organise",
        &["init", "use", "projects", "archive", "unarchive"],
    ),
    (
        "Write things down",
        &[
            "add",
            "modify",
            "tag",
            "untag",
            "annotate",
            "unannotate",
            "check",
            "note",
            "notes",
        ],
    ),
    (
        "Decide what to do",
        &["list", "next", "agenda", "show", "why"],
    ),
    (
        "Do the work",
        &[
            "brief",
            "start",
            "stop",
            "claim",
            "release",
            "adjust",
            "done",
            "cancel",
            "reopen",
            "triage",
            "accept",
            "decline",
            "duplicate",
            "pick",
            "undo",
            "redo",
            "history",
            "git",
            "dep",
            "undep",
        ],
    ),
    (
        "See the bigger picture",
        &["dashboard", "watch", "board", "report", "chart"],
    ),
    (
        "Remember and automate",
        &[
            "memory", "setup", "mcp", "work", "api", "hook", "daemon", "tokens",
        ],
    ),
    (
        "Housekeeping",
        &[
            "export",
            "import",
            "sync",
            "config",
            "theme",
            "completions",
            "manual",
            "docs",
            "about",
        ],
    ),
];

/// The id of a group's heading on the Commands page.
pub(super) fn group_id(title: &str) -> String {
    format!("commands-{}", crate::docs::parts::slug(title))
}
