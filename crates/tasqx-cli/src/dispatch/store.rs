//! The flags of the verbs on the store itself: its projects, and what goes in
//! and out of it.

use serde_json::json;

use crate::backend::Backend;
use crate::command::{
    Archive, Command, Export, Import, Init, Projects, Sync, SyncAction, Unarchive, Use,
};
use crate::theme::Ctx;
use crate::verbs::{run_call, run_export, run_import, run_init};
use crate::{render, sync, CmdOutcome};

pub(super) fn project(command: Command, be: &mut Backend, ctx: &Ctx) -> CmdOutcome {
    match command {
        Command::Init(Init { name, desc }) => run_init(be, ctx, name, desc),
        Command::Use(Use { name }) => run_call(
            be,
            ctx,
            "project.use",
            &json!({ "name": name }),
            render::default_switched,
        ),
        Command::Archive(Archive { name }) => run_call(
            be,
            ctx,
            "project.archive",
            &json!({ "name": name }),
            render::project_archived,
        ),
        Command::Unarchive(Unarchive { name }) => run_call(
            be,
            ctx,
            "project.unarchive",
            &json!({ "name": name }),
            render::project_unarchived,
        ),
        Command::Projects(Projects { all }) => run_call(
            be,
            ctx,
            "project.list",
            &json!({ "include_archived": all }),
            render::project_table,
        ),
        _ => unreachable!("not routed here"),
    }
}

pub(super) fn transfer(command: Command, be: &mut Backend, ctx: &Ctx) -> CmdOutcome {
    match command {
        Command::Export(Export {
            filter,
            include_unscoped,
            out,
        }) => run_export(be, &filter, include_unscoped, out),
        Command::Import(Import {
            file,
            dry_run,
            merge,
        }) => run_import(be, ctx, file, dry_run, merge),
        Command::Sync(Sync {
            action,
            status,
            automatic,
            asked,
        }) => match action {
            Some(SyncAction::Setup { asked: true, .. }) => sync::setup_asked(be, ctx),
            Some(SyncAction::Setup { connector, set, .. }) => {
                sync::setup(be, ctx, connector.as_deref(), &set)
            }
            Some(SyncAction::Join { code }) if code.is_empty() => sync::show_code(be, ctx),
            Some(SyncAction::Join { code }) => sync::join(be, ctx, &code.join(" ")),
            None if status => sync::status(be, ctx),
            None if automatic => sync::run_automatic(be, ctx),
            None if asked => sync::run_asked(be, ctx),
            None => sync::run(be, ctx),
        },
        _ => unreachable!("not routed here"),
    }
}
