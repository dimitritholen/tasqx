//! The state an item is found in, and the file that says so.

use std::path::{Path, PathBuf};

use super::items::Item;
use super::mcp_config::{config_path, is_ours, mcp_entry};
use super::Home;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Status {
    NotInstalled,
    /// The MCP registration runs `tasqx mcp serve --scope write`.
    Installed,
    /// A skill byte-equal to the bundled one.
    Current,
    /// A skill that is not the bundled one, or a registration that runs
    /// something other than the write-scope server.
    Differs,
    /// The tool's config is there and cannot be read, so what it holds is not
    /// known. Setup leaves it alone, `--force` or not (D326). It holds why, from
    /// the read that failed: a second read may find nothing wrong (task #211).
    Unreadable(String),
}

impl Status {
    pub fn label(&self) -> &'static str {
        match self {
            Status::NotInstalled => "not installed",
            Status::Installed => "installed",
            Status::Current => "current",
            Status::Differs => "differs",
            Status::Unreadable(_) => "unreadable",
        }
    }

    /// Whether the reader has something to act on in this state.
    pub fn wants_attention(&self) -> bool {
        matches!(
            self,
            Status::NotInstalled | Status::Differs | Status::Unreadable(_)
        )
    }
}

pub(super) fn skill_path(home: &Path, item: &Item) -> PathBuf {
    home.join(item.tool.dir)
        .join("skills")
        .join(item.base)
        .join("SKILL.md")
}

/// The file an item is written to, or that its tool registers it in.
pub(super) fn target(item: &Item, home: &Home) -> PathBuf {
    match item.skill {
        None => config_path(item.tool, home),
        Some(_) => skill_path(&home.dir, item),
    }
}

pub fn status(item: &Item, home: &Home) -> Status {
    match item.skill {
        None => {
            match mcp_entry(item.tool, home) {
                Err(why) => Status::Unreadable(why),
                Ok(None) => Status::NotInstalled,
                Ok(Some(e)) if is_ours(&e) => Status::Installed,
                // A read-only or hand-made registration is kept, not trusted.
                Ok(Some(_)) => Status::Differs,
            }
        }
        Some(body) => match std::fs::read(skill_path(&home.dir, item)) {
            Ok(bytes) if bytes == body.as_bytes() => Status::Current,
            Ok(_) => Status::Differs,
            // A dangling symlink is the user's own link, not an absent file.
            Err(e)
                if e.kind() == std::io::ErrorKind::NotFound
                    && !std::fs::symlink_metadata(skill_path(&home.dir, item))
                        .is_ok_and(|m| m.file_type().is_symlink()) =>
            {
                Status::NotInstalled
            }
            // Unreadable is not absent: never overwrite what cannot be compared.
            Err(_) => Status::Differs,
        },
    }
}
