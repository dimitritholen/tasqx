//! The flags of the verbs on what is recorded beside a task: checks, commits,
//! tokens and notes.

use serde_json::json;

use crate::backend::Backend;
use crate::command::{Check, Command, Git, Note, Notes, Tokens};
use crate::theme::Ctx;
use crate::verbs::{run_check, run_git, run_note, run_notes, run_tokens};
use crate::CmdOutcome;

pub(super) fn evidence(command: Command, be: &mut Backend, ctx: &Ctx) -> CmdOutcome {
    match command {
        Command::Check(Check { action }) => run_check(be, ctx, &action),
        Command::Git(Git { action }) => run_git(be, ctx, &action),
        Command::Tokens(Tokens { action }) => run_tokens(be, ctx, &action),
        _ => unreachable!("not routed here"),
    }
}

pub(super) fn notes(command: Command, be: &mut Backend, ctx: &Ctx) -> CmdOutcome {
    match command {
        Command::Note(Note {
            action,
            text,
            project,
        }) => run_note(be, ctx, action, text, project),
        Command::Notes(Notes {
            links,
            archived,
            all,
            search,
            project,
        }) => {
            let status = match (archived, all) {
                (true, _) => "archived",
                (_, true) => "all",
                _ => "open",
            };
            let mut params = json!({ "status": status, "links": links });
            if let Some(q) = search {
                params["query"] = json!(q);
            }
            if let Some(p) = project {
                params["project"] = json!(p);
            }
            run_notes(be, ctx, params)
        }
        _ => unreachable!("not routed here"),
    }
}
