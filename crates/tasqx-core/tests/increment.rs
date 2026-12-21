//! Tests for the additive increment (DESIGN §4 method catalogue, §12-D8 filter
//! grammar, real dependency/blocked logic, default project, instant `due`
//! comparison, report.summary, and store export/import round-trip).
//!
//! Each module in `increment/` holds one subject; what more than one of them
//! needs is in `support`.

mod common;

#[path = "increment/blank_strings.rs"]
mod blank_strings;
#[path = "increment/default_project.rs"]
mod default_project;
#[path = "increment/dependencies.rs"]
mod dependencies;
#[path = "increment/event_list.rs"]
mod event_list;
#[path = "increment/export.rs"]
mod export;
#[path = "increment/export_dependencies.rs"]
mod export_dependencies;
#[path = "increment/import_keys.rs"]
mod import_keys;
#[path = "increment/import_values.rs"]
mod import_values;
#[path = "increment/projects.rs"]
mod projects;
#[path = "increment/recurrence.rs"]
mod recurrence;
#[path = "increment/reminders.rs"]
mod reminders;
#[path = "increment/reports.rs"]
mod reports;
#[path = "increment/status.rs"]
mod status;
#[path = "increment/support.rs"]
mod support;
#[path = "increment/task_list.rs"]
mod task_list;
#[path = "increment/task_writes.rs"]
mod task_writes;
#[path = "increment/tracked_time.rs"]
mod tracked_time;
