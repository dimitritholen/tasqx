//! Transfer domain methods for Engine: `store.export` writes the store as one
//! document, `store.import` loads one.
//!
//! No module below may carry the name of a module of the engine: the code calls
//! those as `super::notes`, `super::git` and so on, through the glob import, and
//! a module of the same name here would stand in its place.

use super::*;

mod document_file;
mod export;
mod import;
#[cfg(test)]
mod tests;
