//! The single source of command documentation (DESIGN spec 2026-07-17).
//!
//! One `CmdDoc` per CLI subcommand. Three surfaces render from it: clap's
//! `after_help` (both `-h` and `--help`), `tasqx manual`, and the HTML `docs`
//! verb table. The guards in `tests` assert it stays in lockstep with the
//! real clap surface, so an undocumented verb — or a broken example — fails the
//! build rather than shipping.

mod help;
mod record;
mod table;
#[cfg(test)]
mod tests;
mod topic;

#[cfg(test)]
use help::verbs;
pub use help::{after_help, find};
pub use record::{CmdDoc, Example, RunKind};
pub use table::CommandRef;
pub use topic::Topic;

/// Every command record, in the order the pages and help texts list them.
pub const COMMAND_REF: CommandRef = CommandRef;
