//! End-to-end guards for bugs found by using the tool, not by reading it.
//!
//! The first three reproduced as real sessions: a typo'd theme name that was
//! answered with a theme the user did not ask for, a wrong-typed config value
//! that `config` refused to mention, and a saved theme with nothing pointing at
//! the one command that makes it visible. The suite has long since grown past
//! them — argv escaping and quoting, filter spellings, date bounds, table
//! alignment when a title is not ASCII — and anything else found by using the
//! tool belongs here too, in the module named for the behaviour it guards.
//!
//! They all run the real binary because every one of them is about what reaches
//! a terminal — exit code, stdout, stderr — which is the surface a unit test
//! cannot see. For the argv cases the binary is load-bearing twice over: a
//! hand-built `Vec` of arguments in a unit test would encode the very splitting
//! the test exists to check.

#[path = "../common/mod.rs"]
mod common;

mod about;
mod argv;
mod capture;
mod clock_pin;
mod config;
mod dates;
mod filters;
mod json_api;
mod memory_docs;
mod memory_import;
mod memory_import_output;
mod memory_import_source;
mod memory_search;
mod memory_staleness;
mod next_and_agenda;
mod projects;
mod quoting;
mod report;
mod several_tasks;
mod store;
mod support;
mod tables;
mod task_lifecycle;
mod theme_resolution;
mod theme_screens;
mod title_safety;
mod typed_tasks;
