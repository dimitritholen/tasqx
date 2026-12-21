//! Charts and the HTML report: pure local reads that render straight from a
//! direct Engine (safe under WAL even if a daemon is also running).

use std::process::exit;

use crate::backend::open_engine;
use crate::command::{Chart, Cli, Command, Report};
use crate::theme::Ctx;
use crate::verbs::{run_chart, run_html_report};
use crate::{html, CmdOutcome};

pub(super) fn takes(cli: &Cli) -> bool {
    matches!(
        &cli.command,
        Some(Command::Chart { .. }) | Some(Command::Report(Report { html: true, .. }))
    )
}

pub(super) fn run(command: Option<Command>, ctx: &Ctx) -> CmdOutcome {
    let engine = match open_engine() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("error: {}", e.message);
            exit(e.exit_code());
        }
    };
    match command {
        Some(Command::Chart(Chart { kind })) => run_chart(&engine, ctx, kind),
        // `args` carries the optional group_by AND the filter DSL. It used
        // to be dropped here with `..`, which is the whole of F1a: clap
        // parsed the filter, `report_params` knew how to read it, and this
        // one match arm never asked.
        // D212: the window, `--all` and `--with-notes` reach the page;
        // `--outcomes` is a section it always carries and `--metrics` is
        // refused by clap, so neither is read here.
        Some(Command::Report(Report {
            html: true,
            args,
            out,
            all,
            since,
            until,
            with_notes,
            ..
        })) => run_html_report(
            &engine,
            ctx,
            args,
            (since, until),
            html::Options { with_notes, all },
            out,
        ),
        _ => unreachable!(),
    }
}
