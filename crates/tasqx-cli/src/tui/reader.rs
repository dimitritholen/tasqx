//! A task read in place: what `enter` opens under the selected row, on the
//! dashboard and in `pick` (D341).
//!
//! The list stays: the selected task keeps its row, its title and its context
//! line, and what the store knows beyond them is laid out below, in the title's
//! own column. Its neighbours give way for it, and closing puts them back,
//! because nothing about the list was changed to make the room: the closed
//! list is still a function of the cursor alone.
//!
//! [`Card`] holds one `task.get` answer and its lines, [`place`] says where
//! they go, and [`keys`] is what the reader answers to. What a detail names
//! comes from [`render::detail_rows`](crate::render::detail_rows), the walk
//! `tasqx show` prints from, so there is no second list of a task's facts.

mod body;
mod card;
mod facts;
pub(crate) mod keys;
mod notes;
mod place;

pub(crate) use card::{Card, Paper, Sheet};
pub(crate) use keys::{goes_back, scroll_key};
pub(crate) use place::{place, Origin, Place};

#[cfg(test)]
mod tests;
