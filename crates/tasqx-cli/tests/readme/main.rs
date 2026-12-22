//! Drift guards for the workspace README, and for the claims that left it.
//!
//! The README is the one surface with no generator behind it: every figure in
//! it is a restated copy of something the code owns, which is exactly the
//! state the in-crate doc guards exist to forbid. These tests read the file a
//! visitor reads and bind each restated claim to its source — the measured
//! `rust-version`, the theme table, the files the links name.
//! Parsing is deliberately minimal (anchored phrases and backtick spans, no
//! markdown model), and every scan pins a floor so an empty iteration cannot
//! pass as a clean one.
//!
//! D162 made the README a pitch and moved the reference detail into the wiki.
//! A guard follows its claim to its new home rather than leaving with it: the
//! MCP roster is read out of `Connect-Your-Agent.md`, the activation
//! lines out of `Settings-and-Themes.md`, the bare-`tasqx` condition out of
//! `Dashboard-and-Live-View.md`. The exit-code and retired-panel guards had a
//! wiki twin already, and that twin now scans the README too (`tests/wiki`).

#[path = "../common/mod.rs"]
mod common;

mod links;
mod readme_claims;
mod release_targets;
mod support;
mod version_sites;
mod wiki_claims;
