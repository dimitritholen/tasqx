//! The dashboard screen (D58) — what a bare, interactive `tasqx` opens.
//!
//! Split the way `pick` and `settings` are: [`model`] holds the data and the
//! geometry, both pure, and everything here draws or reacts to a key. The
//! terminal stays owned by the parent [`crate::tui`] module — no second
//! lifecycle, which is the invariant that keeps the existing panic hook and
//! `Restore` guard sufficient.
//!
//! **Chrome is composited at screen level, not by the panels.** Each panel
//! writes body text into its own rectangle and nothing else; every rule,
//! corner, tee and vertical is drawn in one pass before any panel runs. That is
//! not an aesthetic preference — it is forced. [`model::layout`] partitions the
//! width with no cells left over, so a column boundary has to be *stolen* from
//! the column on its left, and the glyph at a boundary is a function of BOTH
//! neighbours: the same cell must be `┬` where two panels start, `┤` where only
//! the left column starts one, and `┼` where all three do. A panel holding only
//! its own rectangle cannot know that. Panels drawing their own borders is also
//! what the ladder cannot afford — `Borders::ALL` costs two rows each, where
//! this costs three for the whole screen.

mod app;
mod charts;
mod chrome;
mod cues;
mod detail;
mod draw;
mod focus;
pub mod json;
mod keys;
pub mod model;
mod on_key;
pub mod panels;

pub use app::{Action, App, WINDOW_CHOICES};
pub use draw::render;
pub use keys::KEYS;

#[cfg(test)]
mod tests;
