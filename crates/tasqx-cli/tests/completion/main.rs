//! Guards for the shell-completion surface.
//!
//! Two halves, and they break for different reasons.
//!
//! The registration half is the pin's guard. `clap_complete`'s
//! `unstable-dynamic` feature is semver-exempt, so the version in Cargo.toml is
//! pinned with `=` and these tests are what makes moving that pin an act with
//! consequences: they run the REAL binary with `$TASQX_COMPLETE` set, for every
//! shell clap claims to support, and read what comes back. An upstream template
//! or engine change shows up here as a red build instead of as a shell that
//! quietly stops completing.
//!
//! The behaviour half is the promise that this feature is invisible when it is
//! not wanted. `complete::intercept()` is the first statement of `run()`, ahead
//! of the argv pre-pass, so it sits in front of every command tasqx has. Without
//! `$TASQX_COMPLETE` it must be a single environment lookup and a return, which
//! is only provable by driving ordinary commands through the same entry point
//! and finding them unchanged.
//!
//! There is a third half, and calling it one is not sloppiness about halves: it
//! belongs with neither of the above because its assertions are on the
//! FILESYSTEM rather than on anything the process printed. A Tab press must not
//! create a database, migrate a schema or write user data, and both cases have
//! to be reached — the store that does not exist
//! ([`a_callback_against_an_absent_store_creates_nothing`], in two layouts) and
//! the store that does
//! ([`a_callback_against_a_live_store_leaves_it_byte_identical_and_unmigrated`]).
//! Each of those tests documents which mutation it was watched to fail for,
//! because on this feature a guard nobody has seen redden has twice turned out
//! to be guarding nothing.

#[path = "../common/mod.rs"]
mod common;

mod activation;
mod command_tree;
mod filter_candidates;
mod filter_spelling;
mod lookup_limits;
mod registration;
mod store_untouched;
mod store_values;
mod support;
