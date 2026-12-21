//! The dashboard driver (D58): the terminal-fitness questions, the settings
//! that shape the screen, the four-payload data fetch, the auto-refresh loop
//! and the `--json` document. The pure model and the panels live under
//! `tui::dashboard`; the bare-invocation decision stays in `execute`, where
//! it must order against the store-open.

mod after;
mod data;
mod gate;
mod json;
mod options;
mod session;

#[cfg(test)]
pub(crate) use data::dashboard_data;
pub(crate) use data::{burndown_members, events_since, lifecycle_events_since};
pub(crate) use gate::{dashboard_active, dashboard_enabled, dashboard_refusal, terminal_size};
#[cfg(test)]
pub(crate) use gate::{dashboard_enabled_in, dashboard_enabled_with, DASHBOARD_NEEDS_A_TERMINAL};
pub(crate) use json::run_dashboard_json;
#[cfg(test)]
pub(crate) use options::parse_panel_list;
pub(crate) use session::run_dashboard;

#[cfg(test)]
mod tests;
