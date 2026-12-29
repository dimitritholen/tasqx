//! The flags of the verbs that write a task's own fields, tags, dependencies
//! and notes.

use crate::backend::Backend;
use crate::command::{Add, Annotate, Command, Dep, Modify, Tag, Unannotate, Undep, Untag};
use crate::theme::Ctx;
use crate::verbs::{
    self, run_add, run_annotate, run_dep, run_modify, run_tag, run_unannotate, How, ModifyArgs,
};
use crate::{sugar, CmdOutcome};

pub(super) fn add(command: Command, be: &mut Backend, ctx: &Ctx) -> CmdOutcome {
    match command {
        Command::Add(Add {
            title,
            project,
            priority,
            due,
            scheduled,
            wait,
            repeat,
            remind,
            estimate,
            budget_tokens,
            tags,
            triage,
            discovered_from,
        }) => run_add(
            be,
            ctx,
            title,
            verbs::Proposal {
                triage,
                discovered_from,
            },
            sugar::AddFlags {
                project,
                priority,
                tags,
                due,
                scheduled,
                wait,
                repeat,
                remind,
                estimate,
                tracked: None,
                budget_tokens,
            },
        ),
        _ => unreachable!("not routed here"),
    }
}

pub(super) fn modify(mut command: Command, be: &mut Backend, ctx: &Ctx, json: bool) -> CmdOutcome {
    let flags = modify_flags(&mut command);
    let Command::Modify(Modify {
        r#ref,
        rest,
        together,
        move_due,
        clear,
        expected_rev,
        holder,
        force_claim,
        yes,
        ..
    }) = command
    else {
        unreachable!("not routed here")
    };
    let args = ModifyArgs {
        r#ref,
        rest,
        together,
        how: How { yes, json },
        flags,
        move_due,
        clear,
        expected_rev,
        holder,
        force_claim,
    };
    run_modify(be, ctx, args)
}

/// Take the flags `modify` shares with the sugar parser out of `command`.
fn modify_flags(command: &mut Command) -> sugar::AddFlags {
    let Command::Modify(Modify {
        project,
        priority,
        tags,
        due,
        scheduled,
        wait,
        repeat,
        remind,
        estimate,
        tracked,
        budget_tokens,
        ..
    }) = command
    else {
        unreachable!("not routed here")
    };
    sugar::AddFlags {
        project: project.take(),
        priority: priority.take(),
        tags: std::mem::take(tags),
        due: due.take(),
        scheduled: scheduled.take(),
        wait: wait.take(),
        repeat: repeat.take(),
        remind: remind.take(),
        estimate: estimate.take(),
        tracked: tracked.take(),
        budget_tokens: budget_tokens.take(),
    }
}

pub(super) fn link(command: Command, be: &mut Backend, ctx: &Ctx) -> CmdOutcome {
    match command {
        Command::Tag(Tag { r#ref, tags }) => run_tag(be, ctx, "tag.add", r#ref, &tags),
        Command::Untag(Untag { r#ref, tags }) => run_tag(be, ctx, "tag.remove", r#ref, &tags),
        Command::Dep(Dep { r#ref, depends_on }) => {
            run_dep(be, ctx, "dependency.add", r#ref, depends_on)
        }
        Command::Undep(Undep { r#ref, depends_on }) => {
            run_dep(be, ctx, "dependency.remove", r#ref, depends_on)
        }
        _ => unreachable!("not routed here"),
    }
}

pub(super) fn annotate(command: Command, be: &mut Backend, ctx: &Ctx) -> CmdOutcome {
    match command {
        Command::Annotate(Annotate {
            r#ref,
            edit,
            move_,
            to,
            text,
        }) => run_annotate(be, ctx, r#ref, edit, move_.zip(to), text),
        Command::Unannotate(Unannotate {
            r#ref,
            annotation_id,
        }) => run_unannotate(be, ctx, r#ref, annotation_id),
        _ => unreachable!("not routed here"),
    }
}
