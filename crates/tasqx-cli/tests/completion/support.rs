//! The completion callback as a shell calls it, and the stores it is asked about.

use crate::common;
use std::process::Command;

/// The variable that activates the callback path.
///
/// Spelled here once and asserted against the registration scripts, because it
/// is not `clap_complete`'s default (`COMPLETE`) and the divergence is the whole
/// mitigation for the residual hazard `complete.rs` documents: a recognised
/// shell name in this variable plus a `--` in argv swallows a real command,
/// silently, exit 0. A generic `COMPLETE` is a name a stale export can plausibly
/// carry; `TASQX_COMPLETE` is not. If `CompleteEnv::var` is ever dropped, the
/// registrations start naming `COMPLETE`, `the_generic_variable_is_not_ours`
/// starts finding a swallowed command, and both fail here rather than in a
/// user's shell.
pub(super) const VAR: &str = "TASQX_COMPLETE";

/// The lookup budget, widened for every callback this suite drives, and the
/// reason it has to be.
///
/// `complete.rs` gives a Tab press 150 ms to resolve a socket, open the store
/// and run a provider, because past a couple hundred milliseconds a shell
/// appears to have hung. That is a latency promise, it is a real one, and
/// `a_lookup_that_blows_the_budget_yields_nothing_promptly` measures it against
/// the clock. This suite asks a different question — what does the shipped
/// binary OFFER — and it asks it of a freshly built subprocess opening a
/// freshly written SQLite file on whatever machine happens to be running it.
///
/// Left on the shipped budget, every test here is also a stopwatch, and the way
/// it loses is silent: a lookup that overruns yields zero candidates at exit 0,
/// which is byte-for-byte what a completer that has stopped working produces.
/// CI proved the point on two platforms in one run, failing two different tests
/// while this suite was green on the developer's machine, and the only evidence
/// either failure offered was `got []`.
///
/// Ten seconds is not a budget anyone should ship; it is the absence of one,
/// which is exactly what these assertions want.
pub(super) const BUDGET: &str = "TASQX_COMPLETE_BUDGET_MS";
/// Long enough that a cold open on a loaded runner cannot lose the race.
pub(super) const GENEROUS: &str = "10000";

/// Every shell `clap_complete` 4.6.7 has a built-in `EnvCompleter` for
/// (`env/mod.rs`: `Shells::builtins()`), spelled the way it spells them.
///
/// Listed here rather than derived because it is the OTHER side of the pin: if
/// upstream drops a shell or renames one, this list stopping to match is the
/// signal. Deriving it from the same table that produces the output would make
/// the guard agree with the implementation by construction.
pub(super) const SHELLS: [&str; 5] = ["bash", "elvish", "fish", "powershell", "zsh"];

pub(super) fn bin_on(db: &std::path::Path) -> Command {
    common::bin(db.parent().expect("fixture dir"), db)
}

/// A temp store path unique to this process and call site.
pub(super) fn temp_db(label: &str) -> std::path::PathBuf {
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    common::scratch(&format!("completion-{label}-{n}")).join("tasks.db")
}

static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Drive one bash completion callback and hand back its raw stdout.
///
/// `words` is the command line as the shell sees it, program name included —
/// bash's registration passes `words=("${COMP_WORDS[@]}")` after a `--`, and
/// `cursor` is the `COMP_CWORD` index of the word being completed. Both are part
/// of the protocol rather than incidental: with the index left at its default of
/// 0, clap completes the PROGRAM NAME and every candidate assertion below would
/// pass or fail for the wrong reason.
pub(super) fn complete_bash(cursor: usize, words: &[&str]) -> std::process::Output {
    let mut c = Command::new(common::tasqx_exe());
    c.env(VAR, "bash")
        .env(BUDGET, GENEROUS)
        .env("_CLAP_COMPLETE_INDEX", cursor.to_string())
        // The registration sets `IFS=$'\013'` and forwards it as `_CLAP_IFS`,
        // and the separator between candidates is read back out of that
        // variable. Set here so the fixture reproduces the real protocol rather
        // than the newline fallback a bare invocation happens to take.
        .env("_CLAP_IFS", SEP.to_string())
        // Isolation, the same reason `complete_bash_in` further
        // down takes an explicit `db`: without `TASQX_DB` the completion
        // engine falls back to the developer's real per-platform store, and a
        // real project name can then surface in a candidate list a test
        // asserts against — found via `-needs` picking up a project like
        // `dimitri-decision` from this machine's own store, which is not
        // fixture data and must never be. Bare `complete_bash` (unlike
        // `complete_bash_in`) never seeds tasks or projects, so an empty
        // scratch path is enough — there is nothing there for it to read.
        .env("TASQX_DB", complete_bash_scratch_db())
        .arg("--")
        .args(words);
    c.output().expect("run the completion callback")
}

/// A store path `complete_bash` points at that is guaranteed to hold nothing
/// — process-pid-scoped so parallel test threads never share (or race on) it.
fn complete_bash_scratch_db() -> std::path::PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("tasqx-completion-bare-{}.db", std::process::id()));
    p
}

/// The candidate separator bash's registration installs: vertical tab, chosen
/// upstream because no candidate can contain it.
pub(super) const SEP: char = '\u{b}';

/// Split bash candidate output into individual candidates.
pub(super) fn candidates(out: &std::process::Output) -> Vec<String> {
    String::from_utf8_lossy(&out.stdout)
        .split(SEP)
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty())
        .collect()
}

/// A store with two tasks in it, and the environment that makes a callback read
/// THAT store rather than the developer's.
///
/// `$TASQX_SOCK` is not optional here, and the reason is the one `tests/help.rs`
/// gives for `--no-daemon`: the completion lookup prefers a reachable daemon and
/// the remote path never consults `$TASQX_DB`, so on a machine running `tasqx
/// daemon` this fixture would seed a temp store and then assert against the
/// user's live one. The callback path parses no flags, so `--no-daemon` is not
/// available to it — pointing the socket at a name nothing is listening on is
/// how the same guarantee is bought. `try_connect` fails immediately on it.
pub(super) fn seeded(label: &str) -> (std::path::PathBuf, String) {
    let db = temp_db(label);
    for title in [SEEDED_TITLE, "a second seeded task"] {
        let out = bin_on(&db)
            .args(["add", title])
            .output()
            .expect("seed the store");
        assert!(out.status.success(), "seeding {title:?} failed");
    }
    let socket = format!("tasqx-completion-no-daemon-{}-{label}", std::process::id());
    (db, socket)
}

/// Distinctive enough that finding it in the output cannot be a coincidence, and
/// free of `:` and `\` so zsh's `escape_help` leaves it byte-identical.
pub(super) const SEEDED_TITLE: &str = "seeded task with a findable title";

/// A store carrying two projects and a task with two tags, plus the socket that
/// keeps the callback off a developer's live daemon.
///
/// One of the projects has a SPACE in its name, and it is the point of the
/// fixture rather than decoration: it is the value a completion candidate cannot
/// deliver, because a shell inserts a candidate verbatim and then splits it.
/// `shell_word::deliverable_as_one_word` withholds it, and
/// `a_project_name_a_shell_would_split_is_never_offered` is what makes that a
/// decision somebody can find rather than a name that quietly went missing.
pub(super) fn seeded_values(label: &str) -> (std::path::PathBuf, String) {
    let db = temp_db(label);
    let run = |args: &[&str]| {
        let out = bin_on(&db)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("seed with {args:?}: {e}"));
        assert!(
            out.status.success(),
            "seeding {args:?} failed: {:?}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run(&["init", SEEDED_PROJECT]);
    run(&["init", SEEDED_SPACED_PROJECT]);
    run(&["init", SEEDED_COLON_PROJECT]);
    run(&[
        "add",
        "a tagged task",
        "--project",
        SEEDED_PROJECT,
        "--tag",
        "api",
        "--tag",
        "docs",
    ]);
    let socket = format!("tasqx-completion-no-daemon-{}-{label}", std::process::id());
    (db, socket)
}

/// Deliverable to a shell as one word, so completion can offer it.
pub(super) const SEEDED_PROJECT: &str = "work";
/// Not deliverable: a shell would split it into two words.
pub(super) const SEEDED_SPACED_PROJECT: &str = "home renovation";
/// Deliverable by a shell and NOT usable after a sugar key: `project:` + this is
/// `project::x`, which `sugar::split_key` refuses as a Rust path. It is in the
/// fixture because without it
/// [`every_offered_candidate_produces_the_command_it_promises`] was
/// fixture-blind — the round trip it asserts held for every name seeded, and the
/// shipped completer was offering `project::x`, which filed the task under the
/// DEFAULT project and appended the candidate to the title at exit 0.
const SEEDED_COLON_PROJECT: &str = ":x";

/// One bash callback against a seeded store.
///
/// Separate from [`complete_bash`] only in that it points the callback at a
/// fixture store and a dead socket; the protocol is identical. `$TASQX_SOCK` is
/// not optional, for the reason `seeded` gives: the lookup prefers a reachable
/// daemon and the remote path never reads `$TASQX_DB`, so without it this suite
/// would assert against the developer's live store.
pub(super) fn complete_bash_in(
    db: &std::path::Path,
    socket: &str,
    cursor: usize,
    words: &[&str],
) -> Vec<String> {
    let mut c = Command::new(common::tasqx_exe());
    let out = c
        .env(VAR, "bash")
        .env(BUDGET, GENEROUS)
        .env("TASQX_DB", db)
        .env("TASQX_SOCK", socket)
        .env("_CLAP_COMPLETE_INDEX", cursor.to_string())
        .env("_CLAP_IFS", SEP.to_string())
        .arg("--")
        .args(words)
        .output()
        .expect("run the completion callback against the fixture store");
    assert_eq!(out.status.code(), Some(0), "the callback must exit 0");
    assert!(
        out.stderr.is_empty(),
        "the callback must never write to stderr, got {:?}",
        String::from_utf8_lossy(&out.stderr)
    );
    candidates(&out)
}

// ---- the read-side filter grammar ------------------------------------------

/// A store shaped for the filter surface: two live projects, one ARCHIVED
/// project holding a task, and a task carrying five tags chosen to be traps.
///
/// Every element earns its place:
///
///  * `needs` is the tag the dash tests reach for, at five prefix lengths. It
///    exists so that "a tag exclusion completes" is a claim with content rather
///    than an empty list nobody can tell from a broken one.
///  * `blocked` is the round-trip gate's trap. `+blocked` parses — as the
///    derived blocked FLAG, not as this tag — so a completion gated on "does it
///    parse" would offer it and silently answer a different question.
///  * `-lead` is the other refusal: `-` + `-lead` is `--lead`, which the grammar
///    refuses as a mistyped flag.
///  * the archived project is the one a WRITE surface must withhold and a READ
///    surface must offer, and the difference is measured here rather than
///    reasoned about.
///  * the SPACED project is the quoting rule. A candidate is inserted verbatim
///    and then word-split, so `project:home renovation` reaches the grammar as
///    two tokens and is refused; it must never be offered.
pub(super) fn seeded_filter(label: &str) -> (std::path::PathBuf, String) {
    let db = temp_db(label);
    let run = |args: &[&str]| {
        let out = bin_on(&db)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("seed with {args:?}: {e}"));
        assert!(
            out.status.success(),
            "seeding {args:?} failed: {:?}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run(&["init", SEEDED_PROJECT]);
    run(&["init", SEEDED_SPACED_PROJECT]);
    run(&["init", ARCHIVED_PROJECT]);
    run(&["add", ARCHIVED_TASK, "--project", ARCHIVED_PROJECT]);
    // Through the capture sugar rather than `--tag`, because `-lead` cannot be
    // spelled as a flag VALUE at all: clap reads `--tag -lead` as an unknown
    // short-flag cluster and refuses it. `+-lead` is the spelling that works,
    // which is itself the asymmetry `standalone_word` documents — a dash-led
    // name is typeable welded behind a prefix and not as a whole argv element.
    run(&[
        "add",
        "a tagged task",
        "--project",
        SEEDED_PROJECT,
        "+api",
        "+needs",
        "+blocked",
        "+-lead",
        // A one-character tag whose letter clap declares as a short flag. It is
        // in the fixture because its exclusion `-h` is valid filter grammar and
        // is NOT deliverable on the CLI: `argv::prepass` deliberately leaves a
        // one-character dash token alone so `tasqx list -h` still prints help,
        // so an offered `-h` completes into the help text at exit 0 rather than
        // filtering. Nothing here seeded such a tag before, so the menu offered
        // it and no test could see it.
        SHORT_FLAG_TAG_SUGAR,
    ]);

    // The `archive` verb, like every other seeding step. This used to go through
    // the one-shot JSON door with a hand-built envelope, for the reason written
    // beside it: `project.archive` had no CLI verb to reach. It has one now, and
    // the fixture is one of the places where that fact is load-bearing — the
    // whole point of the archived project below is that a WRITE surface must
    // withhold it, and `archive` is now itself such a surface.
    run(&["archive", ARCHIVED_PROJECT]);

    let socket = format!("tasqx-completion-no-daemon-{}-{label}", std::process::id());
    (db, socket)
}

/// A tag named `h`, seeded through the capture sugar.
pub(super) const SHORT_FLAG_TAG_SUGAR: &str = "+h";
/// Its exclusion — valid filter grammar, and clap's help flag on the CLI.
pub(super) const SHORT_FLAG_TAG_EXCLUSION: &str = "-h";

/// Archived, and therefore refused by every WRITE that takes a project.
pub(super) const ARCHIVED_PROJECT: &str = "oldstuff";
/// The task that proves the archived project is still readable through a filter.
pub(super) const ARCHIVED_TASK: &str = "a task left in the archive";
