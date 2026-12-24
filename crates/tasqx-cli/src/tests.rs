//! Tests that drive the parsed command line into the module that serves it, one
//! file per subject.

mod burndown;
mod command_line;
mod config_verb;
mod dashboard;
mod docs_open;
mod mcp_stdio;
mod pick;
mod report;
mod settings_screen;
mod store_location;

use clap::Parser;
use tasqx_scratch as _;

use crate::command::{Cli, Command};

fn add_of(argv: &[&str]) -> Command {
    Cli::try_parse_from(argv)
        .expect("argv should parse")
        .command
        .expect("a subcommand")
}
