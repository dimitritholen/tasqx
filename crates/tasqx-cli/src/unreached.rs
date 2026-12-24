//! What a command says when it has no connection to a daemon.

use std::process::exit;

use tasqx_core::daemon::Unreachable;

use crate::backend::report_daemon_retirement;

/// Whether the person named the address of the daemon, and how.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Named {
    /// With `--socket`.
    Flag,
    /// With `$TASQX_SOCK`.
    Env,
    /// Not at all: it is the default.
    No,
}

impl Named {
    pub(crate) fn by(socket_flag: Option<&str>) -> Named {
        if socket_flag.is_some() {
            Named::Flag
        } else if std::env::var("TASQX_SOCK").is_ok_and(|v| !v.is_empty()) {
            Named::Env
        } else {
            Named::No
        }
    }
}

/// A command that works on without the daemon says so where that matters.
///
/// Something of another user is said always (D383). A pipe that Windows does not
/// let us open is said only for an address that the person named: on the default
/// one it can be another user's daemon at any moment, or one's own that runs as
/// administrator, and nothing was sent.
pub(crate) fn note_in_process(why: &Unreachable, target: &str, named: Named) {
    if let Some(why) = worth_a_warning(why, named) {
        eprintln!("tasqx: warning: {why}. This command ran in-process, without a daemon");
        return;
    }
    // Finding #14 (audit-2026-09): an explicitly named `--socket` that
    // turns out unreachable used to fall back to in-process silently, exit
    // 0 — but `--socket`'s own `--help` promises single-writer routing
    // "when a daemon is reachable", and a caller who passed the flag
    // stated an intention the fallback then quietly broke. The env-var and
    // default-discovery paths stay silent on purpose (D74 already covers
    // them via `report_daemon_retirement`, and neither is a stated
    // intention the way an explicit flag is).
    if named == Named::Flag {
        eprintln!(
            "tasqx: warning: no daemon at {target}; this command ran in-process instead \
             (single-writer routing did not happen)"
        );
    }
    // The connect failed and this command is about to address a different
    // store than the last one did, if a daemon recently retired here. Say
    // so once (D74). Deliberately not on the `--no-daemon` path: there the
    // operator chose the in-process store themselves.
    let reported_retirement = report_daemon_retirement(target);
    // #236.4: a daemon killed outright (SIGKILL, a crash) leaves no
    // retirement marker, so `reported_retirement` is false and — before
    // this — nothing was said at all. A live daemon announces itself on
    // every command (the note above); a dead one must not fall back in
    // silence and look the same.
    if !reported_retirement && named != Named::No {
        eprintln!("tasqx: note: no daemon at {target}; running in-process against $TASQX_DB");
    }
}

fn worth_a_warning(why: &Unreachable, named: Named) -> Option<&str> {
    match why {
        Unreachable::NotOurs(why) => Some(why),
        Unreachable::Locked(why) if named != Named::No => Some(why),
        Unreachable::Locked(_) | Unreachable::NoDaemon => None,
    }
}

/// End `verb`, which cannot do without a daemon.
pub(crate) fn exit_without_daemon(verb: &str, socket: &str, why: &Unreachable) -> ! {
    match why {
        Unreachable::NoDaemon => {
            eprintln!("tasqx {verb}: no daemon reachable at {socket}");
            eprintln!("hint: start one with `tasqx daemon` (add `--socket {socket}` to match)");
        }
        Unreachable::Locked(why) | Unreachable::NotOurs(why) => eprintln!("tasqx {verb}: {why}"),
    }
    exit(1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_users_pipe_is_always_said_and_a_locked_one_when_it_was_named() {
        let theirs = Unreachable::NotOurs("theirs".to_string());
        let locked = Unreachable::Locked("locked".to_string());
        for named in [Named::Flag, Named::Env, Named::No] {
            assert_eq!(worth_a_warning(&theirs, named), Some("theirs"));
            assert_eq!(worth_a_warning(&Unreachable::NoDaemon, named), None);
        }
        assert_eq!(worth_a_warning(&locked, Named::Flag), Some("locked"));
        assert_eq!(worth_a_warning(&locked, Named::Env), Some("locked"));
        assert_eq!(worth_a_warning(&locked, Named::No), None);
    }
}
