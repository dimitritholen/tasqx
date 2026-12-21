//! The flags of the verbs that only read tasks.

use crate::backend::Backend;
use crate::command::{
    Agenda, Brief, Command, Dashboard, History, List, Next, Pick, Report, Show, Why,
};
use crate::theme::Ctx;
use crate::tui::dashboard_screen::run_dashboard_json;
use crate::tui::pick_screen::run_pick;
use crate::verbs::{
    run_agenda, run_brief, run_history, run_list, run_next, run_report, run_show, run_why,
    ListArgs, ReportArgs,
};
use crate::CmdOutcome;

pub(super) fn choose(command: Command, be: &mut Backend, ctx: &Ctx) -> CmdOutcome {
    match command {
        Command::List(List {
            filter,
            sort,
            limit,
            offset,
            fields,
            holder,
        }) => run_list(
            be,
            ctx,
            ListArgs {
                filter: &filter,
                sort: &sort,
                limit,
                offset,
                fields: &fields,
                holder,
            },
        ),
        Command::Agenda(Agenda { filter, days }) => run_agenda(be, ctx, &filter, days),
        Command::Next(Next {
            filter,
            card,
            ascii,
            holder,
        }) => run_next(be, ctx, &filter, card, ascii, holder),
        Command::Pick(Pick { filter, holder }) => run_pick(be, ctx, &filter, holder),
        _ => unreachable!("not routed here"),
    }
}

pub(super) fn one_task(command: Command, be: &mut Backend, ctx: &Ctx) -> CmdOutcome {
    match command {
        Command::Show(Show { r#ref, card, ascii }) => run_show(be, ctx, r#ref, card, ascii),
        Command::Brief(Brief {
            r#ref,
            memory_limit,
            card,
            ascii,
        }) => run_brief(be, ctx, r#ref, memory_limit, card, ascii),
        Command::Why(Why { r#ref, card, ascii }) => run_why(be, ctx, r#ref, card, ascii),
        Command::History(History { r#ref, limit }) => run_history(be, ctx, r#ref, limit),
        _ => unreachable!("not routed here"),
    }
}

pub(super) fn overview(command: Command, be: &mut Backend, ctx: &Ctx) -> CmdOutcome {
    match command {
        Command::Report(Report {
            args,
            all,
            since,
            until,
            metrics,
            outcomes,
            ..
        }) => run_report(
            be,
            ctx,
            ReportArgs {
                args,
                all,
                since,
                until,
                metrics,
                outcomes,
            },
        ),
        // Only the `--json` spelling reaches here: the screen leaves as
        // `SelfFramed` above, for the same D57-hint reason the bare invocation
        // does.
        Command::Dashboard(Dashboard { panels }) => run_dashboard_json(be, ctx, panels.as_deref()),
        _ => unreachable!("not routed here"),
    }
}
