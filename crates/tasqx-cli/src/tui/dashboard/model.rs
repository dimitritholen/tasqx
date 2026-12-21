//! The dashboard's data layer and its geometry — both pure, neither aware that
//! a terminal exists (D58).
//!
//! Two halves, and the split is the point. [`build`](fn@build) turns the four JSON
//! results into typed submodels; [`layout`](fn@layout) turns two integers into a set of
//! absolute rectangles. Neither takes a `Frame`, neither reads the clock, and
//! neither knows a colour. Everything that draws lives in the sibling module and
//! decides nothing — the same shape `pick` and `settings` have, for the reason
//! `tui.rs` states: it is what makes a screen testable in a repo that fails the
//! build on a warning.
//!
//! **`layout` deliberately does not use `ratatui::layout::Layout`.** That is not
//! purity for its own sake. `Constraint::Length` is a *soft* cassowary
//! constraint: asked for eight panels in a twenty-row column, ratatui keeps all
//! eight and silently shrinks them, and at fourteen rows every panel becomes a
//! two-row box with nothing inside it. `Constraint::Min(n)` does not vanish
//! below its floor either — it wins and starves its neighbour. D58 requires the
//! opposite rule, *a panel that does not fit is omitted, never drawn clipped*,
//! and that is only reachable by doing the arithmetic here, in integers a test
//! can read.

mod build;
mod demand;
mod detail;
mod groups;
mod layout;
mod panel_id;
mod project_rows;
mod rows;
mod screen;
mod sections;
mod task;

pub use build::{build, Sources};
pub use demand::demand;
pub use detail::TaskDetail;
pub use groups::{group_tasks, Sort, TaskGroup, Tasks};
pub use layout::{layout, METRICS};
pub use panel_id::{PanelId, ACCEPTED_PANEL_NAMES, PANEL_NAMES, RETIRED_PANEL_NAMES};
pub use rows::{project_at, row_at, row_count, urgent_in};
pub use screen::{Placement, Rung, Screen, MIN_HEIGHT, MIN_WIDTH};
#[cfg(test)]
pub(crate) use sections::Pulse;
pub use sections::{Activity, Dashboard, ProjectRow, ACTIVITY_DAYS};
#[cfg(test)]
pub(crate) use task::Status;
pub use task::Task;

#[cfg(test)]
mod tests;
