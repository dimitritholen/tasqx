//! Full task detail (`task.get`), `brief`'s prerequisite summaries and the
//! interactive `show` card (task #727 split of `render.rs`).

mod brief;
mod card;
mod card_blocks;
mod facts;
mod plain;
mod rows;
mod status;
#[cfg(test)]
mod test_support;
mod values;
mod wrap;

pub use brief::task_brief;
pub(crate) use facts::blocker_names;
pub use plain::task_detail;
pub(crate) use rows::{detail_rows, DetailField, DetailRow};
pub(crate) use status::{rail_role, status_is_unrecognized};
pub(crate) use values::{instant_value, InstantKind};
pub(crate) use wrap::{keep_ranked, prose, wrap_hanging, wrap_pieces, wrap_words};

#[cfg(test)]
mod tests;
