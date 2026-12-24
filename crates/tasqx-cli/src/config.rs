//! The settings registry and the one D9 precedence resolver.
//!
//! Before this module, `config.toml` was read by four hand-written functions
//! that each hard-coded one key, and D9's precedence chain (defaults →
//! config.toml → `TASQX_*` → CLI flags) existed in exactly one place —
//! `theme::resolve_name`. Every other setting re-invented a shorter chain at
//! its own call site, so `--socket` and `--theme` obeyed different rules and
//! nothing said so. One registry plus one resolver means a new setting is a
//! table row, not four edits in three files.

mod file;
mod location;
mod many;
mod registry;
mod resolve;
mod setting;
mod turn;
mod value;
mod write;

#[cfg(test)]
pub(crate) use file::reads;
pub use file::{read_table_strict, toml_value, toml_value_strict, ConfigFile};
pub use location::{config_dir, config_path};
pub use many::{canonical_many, parse_many, ManyError};
pub use registry::{find, SETTINGS};
pub use resolve::{resolve, resolve_with, Source};
pub use setting::{Choices, Home, Kind, Setting, MAX_TIMEOUT_MINUTES};
pub(crate) use value::parse_span;
pub use value::{FileValue, Mismatch};
pub use write::{clear_value, store_home_message, write_value};

#[cfg(test)]
mod tests;
