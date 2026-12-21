//! What a session may reach: the read or write [`Scope`], and the
//! [`Profile`] of tools it lists.

/// Which tools `tools/list` names (D291). A profile is a listing, not a
/// fence: every tool stays callable under either.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Profile {
    /// Every tool of the roster.
    #[default]
    Full,
    /// The tools an agent's task loop uses, for a host that pays for
    /// `tools/list` on every prompt.
    Core,
}

impl Profile {
    /// Parse an operator's `--tools` value.
    pub fn parse(s: &str) -> Option<Profile> {
        match s {
            "full" => Some(Profile::Full),
            "core" => Some(Profile::Core),
            _ => None,
        }
    }
}

/// The capability scope an operator selects for one local stdio server process.
/// This is process configuration, not authentication: `Read` rejects write
/// tools and `Write` permits them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Read-only: the five read tools (`tasqx_list_*`, `get_task`, `summary`,
    /// `search_memory`). Write tools are refused with an `isError` result.
    Read,
    /// Full access: every tool.
    Write,
}

impl Scope {
    /// The scope name as an operator writes it on the command line and as
    /// `initialize` reports it back.
    pub fn as_str(self) -> &'static str {
        match self {
            Scope::Read => "read",
            Scope::Write => "write",
        }
    }

    /// Whether this scope may invoke a write (destructive) tool.
    pub fn allows_write(self) -> bool {
        matches!(self, Scope::Write)
    }
}
