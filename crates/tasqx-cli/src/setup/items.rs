//! What setup can install, with the skills compiled in.

use super::agent_tools::{Tool, CLAUDE, CODEX, GEMINI};

/// One thing setup can install.
pub struct Item {
    /// What `--only` takes: bare for Claude Code, `codex:mcp` for the rest.
    pub name: &'static str,
    /// `mcp`, `tasqx-workflow` or `retro`: the skill's directory name.
    pub base: &'static str,
    pub tool: &'static Tool,
    /// A few words on what it is.
    pub what: &'static str,
    /// The bundled `SKILL.md`, or `None` for the MCP registration.
    pub skill: Option<&'static str>,
}

const WORKFLOW: &str = include_str!("../../../../.claude/skills/tasqx-workflow/SKILL.md");

const RETRO: &str = include_str!("../../../../.claude/skills/retro/SKILL.md");

/// The two items every tool gets: the MCP registration and the workflow skill.
macro_rules! common {
    ($tool:expr, $p:literal) => {
        [
            Item {
                name: concat!($p, "mcp"),
                base: "mcp",
                tool: &$tool,
                what: "MCP server, write access",
                skill: None,
            },
            Item {
                name: concat!($p, "tasqx-workflow"),
                base: "tasqx-workflow",
                tool: &$tool,
                what: "search, track, annotate",
                skill: Some(WORKFLOW),
            },
        ]
    };
}

/// Retro is installed for Claude Code only (D310): it delegates to the `Agent`
/// tool, drafts with `skill-creator` and names hookify, none of which Codex or
/// Gemini has, so a copy there would be instructions its agent cannot follow.
pub const ITEMS: [Item; 7] = {
    let [cm, cw] = common!(CLAUDE, "");
    let [xm, xw] = common!(CODEX, "codex:");
    let [gm, gw] = common!(GEMINI, "gemini:");
    [
        cm,
        cw,
        Item {
            name: "retro",
            base: "retro",
            tool: &CLAUDE,
            what: "end-of-session lessons",
            skill: Some(RETRO),
        },
        xm,
        xw,
        gm,
        gw,
    ]
};
