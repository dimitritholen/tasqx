//! Drift guards over clap's whole arg table: an argument that takes a task, a
//! project, a tag or capture sugar must offer it.

use clap::CommandFactory;
use clap_complete::engine::{ArgValueCandidates, ArgValueCompleter, CompletionCandidate};

/// The help text every task-reference positional in the derive tree carries,
/// and the first of the two signals [`every_task_id_positional_offers_ids`]
/// reads out of clap's own arg table.
const TASK_REF_HELP: &str = "short_id or UUID";

/// The second signal: the field names the derive tree gives those
/// positionals. Two independent signals rather than one, because either
/// alone is a single point of drift — a reworded doc comment, or a renamed
/// field — and the guard asserts they AGREE, so losing one is a red build
/// rather than a quietly narrower guard.
const TASK_REF_IDS: [&str; 2] = ["ref", "depends_on"];

/// Floor, not a list. The tree declares fifteen task-reference positionals
/// today; the guard finds them itself and this only stops it from passing
/// vacuously if the discovery breaks. Raise it when the surface grows.
///
/// Re-derived from the guard's own count rather than bumped by hand when
/// `tag`/`untag` landed: a floor arrived at by addition drifts below the
/// truth the first time somebody's arithmetic is off, and a floor below the
/// truth is a guard that has stopped guarding while still reporting green.
const KNOWN_TASK_REF_POSITIONALS: usize = 15;

/// Every subcommand in the tree, at every depth.
///
/// Recursive because `memory`, `config`, `chart`, `theme`, `tokens` and
/// `mcp` hold their verbs one level down, and a task reference added under
/// one of them would be invisible to a single-level walk.
fn all_subcommands(cmd: &clap::Command) -> Vec<&clap::Command> {
    let mut out = Vec::new();
    for sc in cmd.get_subcommands() {
        out.push(sc);
        out.extend(all_subcommands(sc));
    }
    out
}

/// The same walk, carrying the path each verb is reached by.
///
/// The bare name is not an identity in this tree and treating it as one is a
/// measured mistake, not a hypothetical: `memory add` is also called `add`,
/// and it also declares a positional called `title` — so a guard matching
/// `("add", "title")` against `get_name()` accuses `memory add` of failing
/// to complete task capture sugar. The path is what distinguishes them, and
/// it is what `sugar::SUGAR_POSITIONALS` therefore spells.
fn all_subcommands_trailed<'a>(
    cmd: &'a clap::Command,
    prefix: &str,
) -> Vec<(String, &'a clap::Command)> {
    let mut out = Vec::new();
    for sc in cmd.get_subcommands() {
        let trail = match prefix.is_empty() {
            true => sc.get_name().to_string(),
            false => format!("{prefix} {}", sc.get_name()),
        };
        out.extend(all_subcommands_trailed(sc, &trail));
        out.push((trail, sc));
    }
    out
}

/// Drift guard: a positional that takes a task reference must offer task
/// ids.
///
/// **Read out of clap's arg table, never a list of verbs kept here.** The
/// hand-kept list is the shape this repository keeps paying for — the
/// `COMMAND_REF` drift that left fourteen of twenty-seven examples
/// unexecuted, and `FILTER_COMMANDS` leaking twice in the `argv` cluster —
/// and a verb added tomorrow with a `ref` positional and no completer would
/// be exactly that failure: `tasqx newverb <TAB>` silently offering nothing,
/// with no symptom anywhere else.
///
/// The two signals are asserted to agree BEFORE the attachment is checked.
/// If only the help text decided membership, rewording one doc comment would
/// quietly drop a positional out of the guard's scope and the guard would go
/// on passing; the same is true of the field name alone. Disagreement means
/// one of them moved, which is the moment to look — not later.
///
/// Mutation-proven: removing the attachment from any single positional
/// reddens this test naming that positional.
#[test]
fn every_task_id_positional_offers_ids() {
    let mut cmd = crate::Cli::command();
    cmd.build();

    let mut checked = 0;
    for sc in all_subcommands(&cmd) {
        for pos in sc.get_positionals() {
            let help = pos.get_help().map(ToString::to_string).unwrap_or_default();
            let by_help = help.contains(TASK_REF_HELP);
            let by_id = TASK_REF_IDS.contains(&pos.get_id().as_str());
            assert_eq!(
                by_help,
                by_id,
                "`{} {}` is a task reference by one signal and not the other \
                 (help {help:?}). One of them moved: either the doc comment \
                 stopped saying {TASK_REF_HELP:?} or the field is no longer \
                 one of {TASK_REF_IDS:?}. Fix the signal, do not narrow the \
                 guard.",
                sc.get_name(),
                pos.get_id()
            );
            if !by_id {
                continue;
            }
            checked += 1;
            assert!(
                pos.get::<ArgValueCandidates>().is_some()
                    || pos.get::<ArgValueCompleter>().is_some(),
                "`{} {}` takes a task id and offers no candidates, so \
                 `tasqx {} <TAB>` is silent — the one surface this feature \
                 exists for. Attach \
                 `add = crate::complete::candidates::task_ids()`.",
                sc.get_name(),
                pos.get_id(),
                sc.get_name()
            );
        }
    }
    assert!(
        checked >= KNOWN_TASK_REF_POSITIONALS,
        "the guard found {checked} task-reference positionals and the tree \
         declares at least {KNOWN_TASK_REF_POSITIONALS}; the discovery is \
         broken and this test is guarding nothing"
    );
}

/// The second signal [`every_sugar_positional_offers_sugar`] reads, and the
/// only one that lives outside `sugar.rs`: the phrase every capture-sugar
/// positional's help text carries.
const SUGAR_HELP: &str = "inline sugar";

/// Drift guard: a positional whose words reach `sugar::parse_add` must offer
/// the sugar candidates, and must do it through
/// `complete::escaped_word_completer`.
///
/// **Membership is not a list of verbs kept here.** It is
/// `sugar::SUGAR_POSITIONALS` — the registry beside the parser those words
/// are parsed by — checked against a second, independent signal: the
/// positional's own help text. The two must AGREE before the attachment is
/// looked at, exactly as [`every_task_id_positional_offers_ids`] makes the
/// help text and the field name agree, and for the same reason: either
/// signal alone is one edit from quietly narrowing the guard's scope. A verb
/// that gains a sugar tail and is added to only one of them is a red build
/// naming which one it is missing from.
///
/// **The assertion is behavioural, not structural.** It does not ask whether
/// *something* is attached; it drives the completer with an escaped probe
/// word through `complete::restores_the_escaped_dash` and requires the dash
/// back. That is what makes it catch the likelier of the two mistakes — a
/// bare `ArgValueCompleter`, which is the right type, compiles, reads
/// correctly, and returns nothing for every `-tag` if a sugar positional
/// ever becomes a filter positional. `Some(false)` is that defect,
/// `None` is no completer at all, and both fail here with their own message.
///
/// Mutation-proven: removing either attachment reddens this test naming that
/// positional, and swapping either for a bare `ArgValueCompleter` reddens it
/// with the other message.
#[test]
fn every_sugar_positional_offers_sugar() {
    let mut cmd = crate::Cli::command();
    cmd.build();

    let mut checked = 0;
    for (trail, sc) in all_subcommands_trailed(&cmd, "") {
        for pos in sc.get_positionals() {
            let help = pos.get_help().map(ToString::to_string).unwrap_or_default();
            let by_help = help.contains(SUGAR_HELP);
            let by_registry =
                crate::sugar::SUGAR_POSITIONALS.contains(&(trail.as_str(), pos.get_id().as_str()));
            assert_eq!(
                by_help,
                by_registry,
                "`{trail} {}` takes capture sugar by one signal and not the \
                 other (help {help:?}). Either the help stopped saying \
                 {SUGAR_HELP:?} or `sugar::SUGAR_POSITIONALS` was not updated. \
                 Fix the signal, do not narrow the guard.",
                pos.get_id()
            );
            if !by_registry {
                continue;
            }
            checked += 1;
            match crate::complete::restores_the_escaped_dash(pos) {
                Some(true) => {}
                Some(false) => panic!(
                    "`{trail} {}` carries an ArgValueCompleter that did not \
                     restore the escaped dash. Build it with \
                     `complete::escaped_word_completer`, as \
                     `candidates::sugar_words` does.",
                    pos.get_id()
                ),
                None => panic!(
                    "`{trail} {}` is parsed by `sugar::parse_add` and offers no \
                     candidates, so `tasqx {trail} +<TAB>` is silent. Attach \
                     `add = crate::complete::candidates::sugar_words()`.",
                    pos.get_id()
                ),
            }
        }
    }
    assert_eq!(
        checked,
        crate::sugar::SUGAR_POSITIONALS.len(),
        "the guard found {checked} sugar positionals and the registry names \
         {}; one of them is not in clap's tree under the name it is \
         registered with, so the guard is looking at less than it claims",
        crate::sugar::SUGAR_POSITIONALS.len()
    );
}

/// The value name that means "this argument's value IS a project name".
const PROJECT_VALUE_NAME: &str = "PROJECT";

/// Drift guard: an argument announcing that its value is a project must say
/// how to complete one.
///
/// Membership is read off clap's own arg table by the name the argument
/// gives its value — the same technique, and the same fallback, as
/// `command/tests.rs`'s `every_path_shaped_arg_declares_how_to_complete_it`. A
/// list of `--project` sites kept in this test is the shape this repository
/// keeps paying for: there are five today (`add`, `modify`, `chart
/// burndown`, `use`, `archive`) and two of them are POSITIONALS, which is
/// exactly the kind a list written from memory forgets.
///
/// It is a naming convention, enforced in the direction that can be
/// enforced: it cannot know that some argument is secretly a project, but it
/// can insist that one calling its value `<PROJECT>` completes projects.
/// `init` is outside it on purpose and says so at the declaration — it
/// creates a project, so the existing names are the ones it refuses.
///
/// Mutation-proven: removing the attachment from any of the five reddens
/// this test naming that argument.
#[test]
fn every_project_valued_arg_offers_project_names() {
    let mut cmd = crate::Cli::command();
    cmd.build();

    let mut checked = 0;
    for (trail, sc) in all_subcommands_trailed(&cmd, "") {
        for arg in sc.get_arguments() {
            // The same fallback the path-hint guard uses: clap leaves
            // `get_value_names` empty for some arguments and the id,
            // uppercased, is what it then renders.
            let name = arg
                .get_value_names()
                .and_then(|n| n.first().map(|s| s.as_str().to_string()))
                .unwrap_or_else(|| arg.get_id().as_str().to_ascii_uppercase());
            if name != PROJECT_VALUE_NAME {
                continue;
            }
            checked += 1;
            assert!(
                arg.get::<ArgValueCandidates>().is_some(),
                "`{trail} {}` takes a project name and offers no candidates, \
                 so `tasqx {trail} …<TAB>` is silent where the tool knows the \
                 answer. Attach \
                 `add = crate::complete::candidates::projects()`.",
                arg.get_id()
            );
        }
    }
    assert!(
        checked >= KNOWN_PROJECT_VALUED_ARGS,
        "the guard found {checked} project-valued arguments and the tree \
         declares at least {KNOWN_PROJECT_VALUED_ARGS}; the discovery is \
         broken and this test is guarding nothing"
    );
}

/// Floor, not a list: `add --project`, `modify --project`,
/// `chart burndown --project`, `use <PROJECT>` and `archive <PROJECT>`.
/// #663/D173 also folded `chart burndown`'s scope into a `project:<name>`
/// filter-DSL positional (the convention `list`/`report`/`agenda` already
/// use), which this guard does not count — it is a `filter_words()`
/// positional, not a `PROJECT`-valued flag — but a review finding on the
/// same task kept `--project` itself working as shorthand for it, so the
/// flag is still here. Raise it when the surface grows; the guard finds
/// the members itself.
///
/// Re-derived from the count the guard itself reports (5), not incremented
/// by hand — a floor that drifts below the real count is a guard that has
/// stopped guarding while still printing green.
const KNOWN_PROJECT_VALUED_ARGS: usize = 5;

/// The value name that means "this argument's value IS a tag name".
const TAG_VALUE_NAME: &str = "TAG";

/// Drift guard: an argument announcing that its value is a tag must say how
/// to complete one.
///
/// The twin of [`every_project_valued_arg_offers_project_names`], and it
/// exists because the pair was NOT symmetric for one commit: `+<TAB>` in the
/// title position offered the whole tag vocabulary while `--tag` one
/// argument away offered nothing, and no guard could have noticed, because
/// the project convention keys on `<PROJECT>` and the derive renders these
/// two `<TAGS>` off the plural field name.
///
/// So the `value_name = "TAG"` at each declaration is load-bearing rather
/// than cosmetic — it is what puts the argument inside this guard — and that
/// is said at the declaration too, since an annotation whose purpose lives
/// only in a test is one refactor from being tidied away.
///
/// The membership is not flags-only: `tag`/`untag` take their tags as a
/// POSITIONAL, and `get_arguments` returns those too, which is why nothing
/// here filters on `get_long`.
///
/// Mutation-proven: removing either attachment, or either `value_name`,
/// reddens this test naming the argument (the `value_name` case through the
/// floor below).
#[test]
fn every_tag_valued_arg_offers_tag_names() {
    let mut cmd = crate::Cli::command();
    cmd.build();

    let mut checked = 0;
    for (trail, sc) in all_subcommands_trailed(&cmd, "") {
        for arg in sc.get_arguments() {
            let name = arg
                .get_value_names()
                .and_then(|n| n.first().map(|s| s.as_str().to_string()))
                .unwrap_or_else(|| arg.get_id().as_str().to_ascii_uppercase());
            if name != TAG_VALUE_NAME {
                continue;
            }
            checked += 1;
            // An `ArgValueCompleter`, specifically, and not merely "some
            // provider": an `ArgValueCandidates` here is filtered by the
            // engine after the cap has already been applied, which is the
            // measured defect `tags()` documents. Accepting either shape
            // would let that regress silently.
            assert!(
                arg.get::<ArgValueCompleter>().is_some(),
                // No `--` in front of the id: two of the four members are
                // POSITIONALS (`tag`/`untag`), and a message that spells
                // them as flags sends the reader looking for an argument
                // that does not exist.
                "`{trail} {}` takes a tag name and offers no candidates \
                 from a completer, while `+<TAB>` on a sugar command offers \
                 every tag. Attach `add = crate::complete::candidates::tags()` \
                 — and note it must be a completer, so the typed word is \
                 applied before the candidate cap.",
                arg.get_id()
            );
        }
    }
    assert!(
        checked >= KNOWN_TAG_VALUED_ARGS,
        "the guard found {checked} tag-valued arguments and the tree declares \
         at least {KNOWN_TAG_VALUED_ARGS}; a `value_name = \"TAG\"` was \
         dropped and this test is guarding less than it claims"
    );
}

/// Floor, not a list: `add --tag`, `modify --tag`, and the `tag`/`untag`
/// positionals. Re-derived from the guard's own count, not incremented.
const KNOWN_TAG_VALUED_ARGS: usize = 4;

pub(super) fn values(got: Vec<CompletionCandidate>) -> Vec<String> {
    got.iter()
        .map(|c| c.get_value().to_string_lossy().into_owned())
        .collect()
}
