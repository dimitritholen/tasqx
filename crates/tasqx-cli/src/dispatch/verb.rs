//! Every verb that reads or writes the store, sent to the function that turns
//! its flags into one call.

use crate::backend::Backend;
use crate::command::{Cli, Command, Config, Memory, Work};
use crate::config_cmd::run_config;
use crate::dispatch::{capture, lifecycle, read, records, store};
use crate::exit::Exit;
use crate::theme::Ctx;
use crate::verbs::{run_list, run_memory, run_redo, run_undo, run_undo_list, ListArgs};
use crate::{work, CmdOutcome};

pub(super) fn run(cli: Cli, be: &mut Backend, ctx: &Ctx) -> Exit {
    let json = cli.json;
    Exit::Out(match cli.command {
        None => run_list(be, ctx, ListArgs::default()),
        Some(Command::Config(Config { action })) => {
            run_config(be, ctx, &action, cli.theme.as_deref())
        }
        // `screens::gate` declared it: the agent it launched owned stdout.
        Some(Command::Work(Work { r#ref, agent })) => match work::run_work(be, ctx, r#ref, agent) {
            Ok(_) => return Exit::SelfFramed,
            Err(e) => Err(e),
        },
        Some(command) => route(command, be, ctx, json),
    })
}

/// No `_` arm: a new verb must name the group that serves it, or not compile.
fn route(command: Command, be: &mut Backend, ctx: &Ctx, json: bool) -> CmdOutcome {
    use Command as C;
    match command {
        C::Add { .. } => capture::add(command, be, ctx),
        C::Modify { .. } => capture::modify(command, be, ctx, json),
        C::Annotate { .. } | C::Unannotate { .. } => capture::annotate(command, be, ctx),
        C::Tag { .. } | C::Untag { .. } => capture::link(command, be, ctx),
        C::Dep { .. } | C::Undep { .. } => capture::link(command, be, ctx),
        C::Start { .. } | C::Stop { .. } => lifecycle::clock(command, be, ctx),
        C::Adjust { .. } => lifecycle::clock(command, be, ctx),
        C::Claim { .. } | C::Release { .. } => lifecycle::claim(command, be, ctx),
        C::Done { .. } | C::Cancel { .. } => lifecycle::close(command, be, ctx, json),
        C::Reopen { .. } => lifecycle::close(command, be, ctx, json),
        C::Triage(_) | C::Accept { .. } => lifecycle::triage(command, be, ctx),
        C::Decline { .. } | C::Duplicate { .. } => lifecycle::triage(command, be, ctx),
        C::Undo(a) if a.list => run_undo_list(be, ctx, a.limit),
        C::Undo(a) => run_undo(be, ctx, a.step),
        C::Redo => run_redo(be, ctx),
        C::List { .. } | C::Agenda { .. } => read::choose(command, be, ctx),
        C::Next { .. } | C::Pick { .. } => read::choose(command, be, ctx),
        C::Show { .. } | C::Brief { .. } => read::one_task(command, be, ctx),
        C::Why { .. } | C::History { .. } => read::one_task(command, be, ctx),
        C::Report { .. } | C::Dashboard { .. } => read::overview(command, be, ctx),
        C::Init { .. } | C::Use { .. } | C::Projects { .. } => store::project(command, be, ctx),
        C::Archive { .. } | C::Unarchive { .. } => store::project(command, be, ctx),
        C::Export { .. } | C::Import { .. } => store::transfer(command, be, ctx),
        C::Sync { .. } => store::transfer(command, be, ctx),
        C::Check { .. } | C::Git { .. } => records::evidence(command, be, ctx),
        C::Tokens { .. } => records::evidence(command, be, ctx),
        C::Memory(Memory { action }) => run_memory(be, ctx, &action),
        C::Note { .. } | C::Notes { .. } => records::notes(command, be, ctx),
        C::Config { .. } | C::Work { .. } | C::Chart { .. } => unreachable!("handled above"),
        C::Theme { .. } | C::Docs { .. } | C::Watch { .. } => unreachable!("handled above"),
        C::Board { .. } | C::Api(_) | C::Daemon { .. } => unreachable!("handled above"),
        C::Mcp { .. } | C::Hook { .. } | C::About { .. } => unreachable!("handled above"),
        C::Manual { .. } | C::Completions { .. } => unreachable!("handled above"),
        C::Setup { .. } => unreachable!("handled above"),
    }
}
