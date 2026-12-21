//! One command's record, its examples, and the shorthands the table writes them with.

use super::Topic;
#[derive(Clone, Copy)]
pub enum RunKind {
    /// Idempotent / read-only. The integration guard executes it on a temp DB.
    Safe,
    /// Mutating, long-running, or illustrative. Structurally checked only.
    NoRun,
}

#[derive(Clone, Copy)]
pub struct Example {
    pub cmd: &'static str,
    pub note: Option<&'static str>,
    /// Whether the executable-examples guard runs this for real. It is read by
    /// `tests/help.rs`, which selects the `Safe` entries straight out of
    /// `COMMAND_REF`. It used to be `#[allow(dead_code)]` because that guard
    /// hand-copied its own list — and that copy had drifted to thirteen of the
    /// twenty-seven Safe examples before the crate grew a lib target the test
    /// could import.
    pub run: RunKind,
}

pub struct CmdDoc {
    pub verb: &'static str,
    pub aliases: &'static [&'static str],
    pub method: &'static str,
    pub summary: &'static str,
    pub usage: &'static str,
    pub examples: &'static [Example],
    pub notes: &'static [&'static str],
    pub see_also: &'static [&'static str],
    pub topic: Topic,
}

// Ergonomic shorthands for the table in `cmddoc.rs`.
use RunKind::{NoRun, Safe};
pub(super) const fn ex(cmd: &'static str) -> Example {
    Example {
        cmd,
        note: None,
        run: Safe,
    }
}
/// A `Safe` example with a note. Was `#[allow(dead_code)]` for as long as every
/// annotated example happened to be `NoRun`; `archive` is the first Safe one
/// that needs a note, so the allow is gone.
pub(super) const fn exn(cmd: &'static str, note: &'static str) -> Example {
    Example {
        cmd,
        note: Some(note),
        run: Safe,
    }
}
pub(super) const fn ex_norun(cmd: &'static str, note: &'static str) -> Example {
    Example {
        cmd,
        note: Some(note),
        run: NoRun,
    }
}
/// A `NoRun` example with no note. `ex_norun` requires one — there was no
/// plain `NoRun` shorthand, so four call sites that had nothing to say
/// passed `""` just to get the `NoRun` behavior, and `after_help` rendered
/// that empty note as a dangling `# ` (#229 item 14).
pub(super) const fn ex_norun_plain(cmd: &'static str) -> Example {
    Example {
        cmd,
        note: None,
        run: NoRun,
    }
}
