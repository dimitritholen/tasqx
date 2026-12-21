//! The verbs that run an agent on a task: `work`, and the `hook` it registers.

use clap::builder::PossibleValuesParser;
use clap::Args;

/// Launch your agent CLI (claude or codex) bound to a task (maps to
/// task.brief, task.claim, task.start, then task.stop and task.release).
///
/// tasqx runs the official binary on PATH as a child on this terminal and
/// waits for it (D245). Before it starts, the task is claimed and its timer
/// started; the agent gets the task's brief, its acceptance checks and the
/// project's standing rulings as start context, and TASQX_WORK_TASK,
/// TASQX_WORK_SESSION and TASQX_WORK_CONTEXT in its environment, with
/// TASQX_DB (and TASQX_SOCK, through a daemon) naming the store this
/// command used. When it
/// exits, the timer stops and the claim is released, and its exit code is
/// this command's.
///
/// Without a ref, the `pick` browser opens over the working set (less
/// tasks someone has claimed or that are running) with the cursor on what
/// `tasqx next` would answer; enter launches. Without
/// --agent, the remembered `work.agent` is used, else the one agent on
/// PATH, else one question among them whose answer is remembered. Off a
/// terminal nothing is asked: a missing ref or agent is refused with exit
/// 2, naming what to pass. Leaving a question writes nothing.
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("work"))]
pub(crate) struct Work {
    /// short_id or UUID. Omitted, choose one in the `pick` browser.
    #[arg(add = crate::complete::candidates::task_ids())]
    pub(crate) r#ref: Option<String>,
    /// The agent CLI to launch, this time.
    #[arg(long, value_parser = PossibleValuesParser::new(crate::work::AGENTS))]
    pub(crate) agent: Option<String>,
}

/// The hook command `tasqx work` registers with the agent (no API call).
///
/// The agent runs it on its session events with the event's JSON on
/// stdin (D248, D256). It acts only inside the `tasqx work` session it was
/// registered for, named by TASQX_WORK_TASK and TASQX_WORK_SESSION (for
/// codex, TASQX_WORK_SESSIONS), and never breaks the agent: anything it
/// cannot do is a line on stderr, and it exits 0. You do not run it
/// yourself.
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("hook"))]
pub(crate) struct Hook {
    /// The agent whose hook this is.
    #[arg(value_parser = PossibleValuesParser::new(crate::work::AGENTS))]
    pub(crate) agent: String,
}
