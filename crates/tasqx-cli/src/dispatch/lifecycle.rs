//! The flags of the verbs that move a task: its clock, its claim, its end and
//! its place in the inbox.

use serde_json::json;

use crate::backend::Backend;
use crate::command::{
    Accept, Adjust, Cancel, Claim, Command, Decline, Done, Duplicate, Release, Reopen, Start, Stop,
};
use crate::theme::Ctx;
use crate::verbs::How;
use crate::verbs::{
    self, run_adjust, run_claim, run_claimed_ref, run_done, run_simple_ref, run_start,
};
use crate::{render, CmdOutcome};

pub(super) fn clock(command: Command, be: &mut Backend, ctx: &Ctx) -> CmdOutcome {
    match command {
        Command::Start(Start {
            r#ref,
            keep,
            holder,
            correlation,
        }) => run_start(be, ctx, r#ref, keep, holder, &correlation),
        Command::Stop(Stop {
            r#ref,
            holder,
            force_claim,
        }) => run_claimed_ref(
            be,
            ctx,
            "task.stop",
            r#ref,
            holder,
            force_claim,
            render::stopped,
        ),
        Command::Adjust(Adjust {
            r#ref,
            delta,
            reason,
        }) => run_adjust(be, ctx, r#ref, delta, reason),
        _ => unreachable!("not routed here"),
    }
}

pub(super) fn claim(command: Command, be: &mut Backend, ctx: &Ctx) -> CmdOutcome {
    match command {
        Command::Claim(Claim {
            r#ref,
            lease,
            holder,
        }) => run_claim(be, ctx, r#ref, lease, holder),
        Command::Release(Release {
            r#ref,
            holder,
            force_claim,
        }) => run_claimed_ref(
            be,
            ctx,
            "task.release",
            r#ref,
            holder,
            force_claim,
            render::claim_released,
        ),
        _ => unreachable!("not routed here"),
    }
}

pub(super) fn close(command: Command, be: &mut Backend, ctx: &Ctx, json: bool) -> CmdOutcome {
    match command {
        Command::Done(Done {
            r#ref,
            force,
            holder,
            force_claim,
            yes,
            correlation,
            self_report,
        }) => run_done(
            be,
            ctx,
            (&r#ref, How { yes, json }),
            (force, force_claim),
            holder,
            &correlation,
            &self_report,
        ),
        Command::Cancel(Cancel {
            r#ref,
            holder,
            force_claim,
            yes,
        }) => {
            let mut params = json!({});
            verbs::claim_params(&mut params, holder, force_claim);
            verbs::run_cancel(be, ctx, (&r#ref, How { yes, json }), params)
        }
        Command::Reopen(Reopen { r#ref }) => {
            run_simple_ref(be, ctx, "task.reopen", json!({ "ref": r#ref }))
        }
        _ => unreachable!("not routed here"),
    }
}

pub(super) fn triage(command: Command, be: &mut Backend, ctx: &Ctx) -> CmdOutcome {
    match command {
        Command::Triage(_) => verbs::run_triage_inbox(be, ctx),
        Command::Accept(Accept { r#ref }) => {
            verbs::run_triage(be, ctx, r#ref, json!({ "action": "accept" }))
        }
        Command::Decline(Decline {
            r#ref,
            reason,
            holder,
            force_claim,
        }) => {
            let mut p = json!({ "action": "decline" });
            if let Some(r) = reason {
                p["reason"] = json!(r);
            }
            verbs::claim_params(&mut p, holder, force_claim);
            verbs::run_triage(be, ctx, r#ref, p)
        }
        Command::Duplicate(Duplicate {
            r#ref,
            of,
            holder,
            force_claim,
        }) => {
            let mut p = json!({ "action": "duplicate", "of": of });
            verbs::claim_params(&mut p, holder, force_claim);
            verbs::run_triage(be, ctx, r#ref, p)
        }
        _ => unreachable!("not routed here"),
    }
}
