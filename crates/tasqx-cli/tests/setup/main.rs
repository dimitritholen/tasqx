//! `tasqx setup` through the real binary (D159).
//!
//! Every case points `--home` at a scratch directory, so nothing here reads or
//! writes the developer's own `~/.claude`, `~/.codex` or `~/.gemini`, and `PATH`
//! at a directory holding at most fake CLIs, and `TASQX_DB` at a path that must
//! still not exist afterwards: setup is gated ahead of the store open.

#[path = "../common/mod.rs"]
mod common;

mod client_lookup;
mod home_flag;
mod mcp_registration;
#[cfg(windows)]
mod npm_shims;
mod registration_outcome;
mod skills;
mod support;
mod tool_list;
