//! The task browser: `tasqx pick` (DESIGN.md §10, D55, D124).
//!
//! The memory browser's shape (D121) over the working set. `j`/`k` move, `/`
//! opens a fuzzy search on the header line, Enter opens the task's `show` card
//! (D122), and `s` starts the task — the one key here with an effect on the
//! store. The key bar on the bottom row is generated from the table for the
//! mode the screen is in, so it cannot advertise a key the screen ignores.
//!
//! Every row is the dashboard's task row ([`tui::task_row`](super::task_row), D312): ID, title
//! and a right edge for the running clock, a blocker or the deadline, with the
//! selected task's whole title and a context line under it. The card is
//! `show`'s: the printed renderer paints, and [`tui::painted_line`](super::painted_line) carries
//! what it painted into the frame. There is no second layout of a task here
//! to drift from the first.
//!
//! Same split as every screen on the `tui` foundation (D26): [`App`] folds one
//! key into state and answers with an [`Action`] the caller performs, and
//! [`render`] draws `&App` into a `Frame` and decides nothing. The one thing
//! the screen cannot do for itself is read a task from the store, so it asks:
//! [`App::wanted`] names the task whose card it needs and the caller answers
//! with [`App::set_detail`].
//!
//! # Why `s` starts, and why that ends the session
//!
//! D55's reasoning for starting rather than printing a ref stands: the screen
//! refuses a pipe, so a printed ref could only be retyped by hand. What moved
//! (D124) is the key. Enter used to start; it now reads, because on a browser
//! Enter is the key a reader presses to look, and a look that started a timer
//! is the most expensive mis-aimed keystroke this screen could have. `s` is
//! `tasqx start`'s word, and the one D80 plans for the dashboard's row actions
//! (the shipped dashboard still spends `s` on its sort order, D124 "Left
//! standing"). Starting still ends the session:
//! `pick` answers "which of these am I doing now", and beginning it is that
//! answer.

mod app;
mod choose_keys;
mod detail_keys;
mod draw;
mod keys;
mod list_keys;
mod measure;
mod on_key;
mod row;
mod search_keys;

pub use app::{Action, App};
pub use detail_keys::DETAIL_KEYS;
pub use draw::render;
pub use list_keys::{LIST_FILTERED_KEYS, LIST_KEYS};
pub(crate) use row::gone;
pub use row::Row;
pub use search_keys::SEARCH_KEYS;

#[cfg(test)]
mod tests;
