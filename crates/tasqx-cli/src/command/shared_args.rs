//! The flag groups more than one verb takes.

use clap::{Args, ValueHint};

/// The correlation facts `task.start` / `task.done` accept (#12), declared once
/// and flattened into both so the two verbs cannot drift apart.
///
/// These exist because the attribution engine builds its candidate set only from
/// events carrying `client`, `session_id` or `transcript_path`
/// (the "carrying correlation" guard in `done_scan::correlated_done_scan`; a
/// done event with none of the three falls back to the session ids on the
/// task's starts, D247): without them on either a CLI-driven task is never
/// attributed and silently measures zero. Every one is
/// optional and none is read from the environment — `tasqx done 4` must stay a
/// one-word command, and what lands on the event must stay readable off the
/// command line.
///
/// `--session-id` and `--transcript-path` REQUIRE `--client`, enforced here by
/// clap rather than discovered later. The engine selects its transcript parser
/// from `client` alone (the `parser_for` early return in
/// `attribution::compute_attribution`, commented "No client, or a client tasqx
/// has no parser for"); given the other two without it, attribution takes it and
/// stores a zero-sample marker, which `has_attributed_event` then makes
/// permanent. So the clientless form is not a weaker measurement, it is a silent
/// refusal to measure that also poisons the task against a later, correct
/// attempt — the D33 shape: a value that changes nothing must not answer `ok`.
#[derive(Args, Clone, Default)]
pub(crate) struct CorrelationArgs {
    /// Calling tool as "<name> <version>", e.g. "claude-code 2.1". Selects the
    /// transcript parser; without it no transcript is ever read.
    #[arg(long, value_name = "TOOL")]
    pub(crate) client: Option<String>,

    /// Agent session id, verified against the transcript to earn high confidence.
    /// Requires --client.
    #[arg(long, value_name = "ID", requires = "client")]
    pub(crate) session_id: Option<String>,

    /// Absolute path to the session transcript the tokens will be found in.
    /// Requires --client.
    #[arg(
        long,
        value_name = "PATH",
        value_hint = ValueHint::FilePath,
        requires = "client"
    )]
    pub(crate) transcript_path: Option<String>,
}

/// The self-report facts `task.done` accepts on top of [`CorrelationArgs`]
/// (#13, D50/D65): who did the work and what it cost, in the caller's own
/// words. `task.start` does not take these — a report describes a completed
/// turn's spend, and a task can be started without one ever having happened.
///
/// Every field is optional and none is read from the environment, for the
/// same reason `CorrelationArgs` is not: `tasqx done 4` must stay a one-word
/// command. `--tool`/`--model` alone (no count) still land on the completion
/// event (D65) — only a count with neither `--tool` nor `--client` present is
/// refused by the engine, since a measurement attributed to nobody cannot be
/// reported per tool later.
#[derive(Args, Clone, Default)]
pub(crate) struct SelfReportArgs {
    /// The AI tool doing the work, free-form (e.g. "claude-code"). Recorded on
    /// the completion event on its own; when token counts are present it also
    /// names the measurement, defaulting to --client if omitted.
    #[arg(long, value_name = "TOOL")]
    pub(crate) tool: Option<String>,

    /// The model doing the work, e.g. "claude-opus-5". Recorded on the
    /// completion event on its own, and carried on the measurement when token
    /// counts are present.
    #[arg(long, value_name = "MODEL")]
    pub(crate) model: Option<String>,

    /// Self-reported input tokens this task cost (0 or more).
    #[arg(long, value_name = "N")]
    pub(crate) input_tokens: Option<i64>,

    /// Self-reported output tokens this task cost (0 or more).
    #[arg(long, value_name = "N")]
    pub(crate) output_tokens: Option<i64>,

    /// Self-reported cache-read tokens this task cost (0 or more).
    #[arg(long, value_name = "N")]
    pub(crate) cache_read_tokens: Option<i64>,

    /// Self-reported cache-creation tokens this task cost (0 or more).
    #[arg(long, value_name = "N")]
    pub(crate) cache_creation_tokens: Option<i64>,

    /// One unsplit token count, for a harness that reports only a total —
    /// instead of the four counts above, never beside them (D167).
    #[arg(long, value_name = "N")]
    pub(crate) total_tokens: Option<i64>,
}
