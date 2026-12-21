//! The `tasqx setup` checklist (D159, D326).
//!
//! Rows are grouped by client. The focused one opens a context band under it,
//! as the task row does (D312), that says what Enter does with it, which
//! access it grants and where it goes; the line above the strip counts what is
//! checked. No state rests on colour: the cursor is a glyph, a check is `[x]`,
//! and an item that differs says `! differs`.
//!
//! Same split as every screen on the `tui` foundation (D26): [`App`] folds a
//! key into state and answers with an [`Action`]; [`render`] draws it and
//! decides nothing. Installing is the caller's, after the screen has closed,
//! so its result lines land on the normal screen where they can be read.

mod app;
mod body;
mod context;
mod draw;

pub use app::{Action, App};
pub use draw::render;

#[cfg(test)]
mod tests;
