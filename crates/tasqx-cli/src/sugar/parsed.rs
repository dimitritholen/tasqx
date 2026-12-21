//! What the parser is given beside the words, and what it hands back.

pub struct ParsedAdd {
    pub title: String,
    pub project: Option<String>,
    pub priority: Option<String>,
    pub tags: Vec<String>,
    /// Raw NL date expressions (unresolved) — the caller parses these.
    pub due: Option<String>,
    pub scheduled: Option<String>,
    pub wait: Option<String>,
    /// Raw recurrence rule string (unvalidated) — the core validates it.
    pub recurrence: Option<String>,
    /// Raw reminder spec (unvalidated): a `due`-anchored offset or an absolute
    /// date expression. The core validates + normalizes it (§9).
    pub remind: Option<String>,
    /// Raw estimate (unparsed), e.g. `4h` — the caller resolves it to ISO-8601.
    pub estimate: Option<String>,
    /// Raw tracked-time correction (unparsed), e.g. `2h30m` — `modify`-only
    /// (D98): there is no inline sugar for it, so this is always exactly
    /// [`AddFlags::tracked`] passed through, never filled by the scanner
    /// below.
    pub tracked: Option<String>,
    /// [`AddFlags::budget_tokens`] passed through. There is no sugar key for
    /// it, so the scanner never fills this.
    pub budget_tokens: Option<i64>,
    /// The project name came from an UNQUOTED `project:`/`proj:` sugar token,
    /// which ends at the first space. If the core then cannot find that name we
    /// genuinely do not know whether it is a typo or the first word of a longer
    /// name the tokenizer never saw, and the message must not pick one and state
    /// it as fact — `project:My "Big" Project` used to answer `no project named
    /// My (create it with `tasqx init My`)` about a project that existed.
    /// False when the name was quoted or came from `--project`: those are whole
    /// by construction, so a miss there really is a typo.
    ///
    /// Also false when NOTHING followed the token. The tokenizer can only cut a
    /// name short by leaving the rest of it in a LATER token, so `add task
    /// project:Zzz` — where `project:` is last — had nothing to lose, and
    /// hedging there described a cut that could not have happened and sent the
    /// user looking for a longer name that never existed.
    pub project_may_be_truncated: bool,
}

/// Which verb is driving `parse_add`.
///
/// Every rule in this module is identical between `add` and `modify` (D13) —
/// this is the one deliberate exception, and it exists because of what a
/// leftover title word MEANS on each verb. On `add` there is no prior title
/// to lose, so a `key:value`-shaped word neither verb recognises is harmless
/// prose that still gets stored, exit 0 — D45's fall-through, narrowed by
/// D108 to add a stderr warning (never a refusal) so the mistake is at least
/// visible: a blanket refusal here would break real prose this project's own
/// tasks are written in (`recur::advance_once`, `note:`, `C:\path`, a ratio).
/// On `modify` that same word REPLACES whatever the task was already called,
/// `undo` cannot reach a `modify` event's replaced value (D54 — it records
/// only what was SET), and `status:`/`priority:` are real, documented FILTER
/// grammar, so the vocabulary itself teaches the mistake — sharp enough there
/// to earn an outright refusal (D83) rather than a warning. See
/// `declined_key_shape`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ParseContext {
    Add,
    Modify,
}

/// Flags supplied explicitly on the command line. Each wins over inline sugar.
#[derive(Default)]
pub struct AddFlags {
    pub project: Option<String>,
    pub priority: Option<String>,
    pub tags: Vec<String>,
    pub due: Option<String>,
    pub scheduled: Option<String>,
    pub wait: Option<String>,
    pub repeat: Option<String>,
    pub remind: Option<String>,
    pub estimate: Option<String>,
    /// `modify`-only (D98); `add` always passes `None`. See
    /// [`ParsedAdd::tracked`].
    pub tracked: Option<String>,
    /// D139's size gauge. A flag only — there is deliberately no capture-sugar
    /// key for it: the sugar exists for what a person types dozens of times a
    /// day, and a token budget is not that.
    pub budget_tokens: Option<i64>,
}
