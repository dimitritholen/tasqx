//! The records against clap: every verb, alias, flag and subcommand documented.

use crate::docs::cmddoc::{after_help, find, verbs, Topic, COMMAND_REF};

/// D24 changed what `tasqx report` counts, and a default that silently drops
/// rows is only defensible if the surface says so. The existing drift guards
/// compare verbs and aliases, not flags, so a flag can ship undocumented
/// without anything going red — this pins the one flag whose absence would
/// leave users unable to explain a count they think is wrong.
#[test]
fn report_documents_the_all_flag_and_the_cancelled_default() {
    let d = find("report").unwrap();
    assert!(
        d.usage.contains("--all"),
        "usage must offer --all: {}",
        d.usage
    );
    let notes = d.notes.join(" ").to_lowercase();
    assert!(
        notes.contains("cancelled"),
        "the notes must state the D24 default in the user's own vocabulary: {notes}"
    );
    // `after_help` is what a user actually reads at `tasqx report -h`.
    let h = after_help("report").to_lowercase();
    assert!(h.contains("--all"), "{h}");
    assert!(h.contains("cancelled"), "{h}");
}

/// Pull the flag-shaped tokens out of a usage line. Usage strings mix flags
/// with placeholders and punctuation (`[--due d]`, `[-p H|M|L]…`), so the
/// separators have to include the bracket/pipe family, not just whitespace.
fn usage_flags(usage: &str) -> Vec<&str> {
    usage
        .split(|c: char| c.is_whitespace() || "[]<>|()…,".contains(c))
        .filter(|t| t.starts_with('-') && t.len() > 1)
        .collect()
}

/// Flags for tasqx's own use, hidden from help: the daemon starts its child
/// with the first two, by itself (D366) and because a client asked (D379), and
/// the tests shorten the waits with the other. Named
/// here, so another one is a decision somebody has to write down.
const INTERNAL_FLAGS: [(&str, &str); 3] = [
    ("sync", "automatic"),
    ("sync", "asked"),
    ("daemon", "sync-faster"),
];

#[test]
fn every_internal_flag_is_hidden_from_help() {
    use clap::CommandFactory;
    let cmd = crate::Cli::command();
    for (verb, long) in INTERNAL_FLAGS {
        let sub = cmd.find_subcommand(verb).expect(verb);
        let arg = sub.get_arguments().find(|a| a.get_long() == Some(long));
        assert!(arg.expect(long).is_hide_set(), "{verb} --{long}");
    }
    // `sync setup --asked`, for the daemon too (D381).
    let sync = cmd.find_subcommand("sync").expect("sync");
    let setup = sync.find_subcommand("setup").expect("sync setup");
    let arg = setup
        .get_arguments()
        .find(|a| a.get_long() == Some("asked"));
    assert!(arg.expect("asked").is_hide_set(), "sync setup --asked");
}

/// The general form of the guard above. Until this existed, NOTHING in the
/// repo inspected clap's arguments — `get_arguments` appeared zero times —
/// so every one of the eighteen drift guards compared verbs, aliases and
/// methods while a flag could ship entirely undocumented. That is how
/// `--all` shipped: the suite stayed green with the flag absent from every
/// user-facing surface, and the gap was found by a human reading the code.
///
/// A flag the user can type must appear in the `usage` line of its verb, so
/// `tasqx <verb> -h` names it. `--help`/`--version` are clap's own and carry
/// no documentation obligation.
#[test]
fn every_clap_flag_is_documented_in_its_verbs_usage() {
    use clap::CommandFactory;
    let cmd = crate::Cli::command();
    let mut undocumented: Vec<String> = Vec::new();

    for sub in cmd.get_subcommands() {
        let verb = sub.get_name();
        let Some(doc) = find(verb) else { continue }; // covered by the verb guard
        for arg in sub.get_arguments() {
            let Some(long) = arg.get_long() else { continue };
            if matches!(long, "help" | "version") || INTERNAL_FLAGS.contains(&(verb, long)) {
                continue;
            }
            // Either spelling counts as documented: `add`'s usage names
            // `-p H|M|L`, and a reader who sees the short form knows the
            // option exists. The obligation is discoverability, not a
            // particular spelling.
            //
            // Matched against TOKENS, not as a substring. A `contains("-e")`
            // is satisfied by `--expected-rev`, which is how `modify -e`
            // first passed this guard while being genuinely undocumented —
            // the same lexical-vs-structural trap `Filter::constrains_status`
            // exists to avoid.
            let documented = usage_flags(doc.usage).iter().any(|tok| {
                tok.trim_start_matches('-') == long
                    || arg
                        .get_short()
                        .is_some_and(|c| tok.len() == 2 && tok.starts_with('-') && tok.ends_with(c))
            });
            if !documented {
                undocumented.push(match arg.get_short() {
                    Some(c) => format!("{verb} --{long} (or -{c})"),
                    None => format!("{verb} --{long}"),
                });
            }
        }
    }

    assert!(
        undocumented.is_empty(),
        "flags the CLI accepts but no usage line mentions:\n  {}",
        undocumented.join("\n  ")
    );
}

/// The guard above walks SUBCOMMANDS, so the four global flags — declared
/// on the top-level `Cli` and accepted by every verb — sat structurally
/// outside it: `--no-daemon` could vanish, or gain a sibling, with every
/// gate green. Their documented home is the guide's "Global flags" table
/// (`docs::verbs::GLOBAL_FLAGS`, which the Commands page renders); this binds
/// that table to clap's own top-level argument list, both directions, so
/// the table can neither omit a real global nor keep advertising a dead one.
///
/// `--help`/`--version` are clap's own and carry no documentation
/// obligation; the table names them anyway, and they are skipped on both
/// sides rather than asserted.
#[test]
fn every_global_flag_is_documented_in_the_guides_global_table() {
    use clap::CommandFactory;
    let cmd = crate::Cli::command();
    let real: Vec<String> = cmd
        .get_arguments()
        .filter_map(|a| a.get_long())
        .filter(|l| !matches!(*l, "help" | "version"))
        .map(String::from)
        .collect();
    // Floor: the top-level surface is four flags today. Zero would mean
    // this guard is comparing nothing against nothing.
    assert!(
        real.len() >= 4,
        "the top-level Cli lost its global flags: {real:?}"
    );

    let documented: Vec<&str> = crate::docs::verbs::GLOBAL_FLAGS
        .iter()
        .flat_map(|(flag, _)| usage_flags(flag))
        .map(|tok| tok.trim_start_matches('-'))
        .filter(|l| !matches!(*l, "help" | "version"))
        .collect();

    let missing: Vec<&String> = real
        .iter()
        .filter(|l| !documented.contains(&l.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "global flags the CLI accepts but the guide's Global flags table never names: {missing:?}"
    );
    let stale: Vec<&&str> = documented
        .iter()
        .filter(|l| !real.contains(&l.to_string()))
        .collect();
    assert!(
        stale.is_empty(),
        "the Global flags table documents flags the top-level Cli does not declare: {stale:?}"
    );
}

/// `see_also` is a cross-reference the reader is invited to follow, and
/// nothing has ever checked that it names a real verb. A dangling entry
/// renders as a normal suggestion in `-h` and in `tasqx manual`, so the
/// reader types it, gets "unrecognized subcommand", and concludes the tool
/// is broken rather than the doc. Aliases count: pointing at `ls` is fine.
#[test]
fn every_see_also_names_a_real_verb() {
    let known: Vec<&str> = COMMAND_REF
        .iter()
        .flat_map(|d| std::iter::once(d.verb).chain(d.aliases.iter().copied()))
        .collect();
    let mut dangling = Vec::new();
    for d in COMMAND_REF {
        for target in d.see_also {
            if !known.contains(target) {
                dangling.push(format!("{} -> {target}", d.verb));
            }
        }
    }
    assert!(
        dangling.is_empty(),
        "see_also entries naming no real verb: {dangling:?}"
    );
}

/// `Topic::ALL` drives every topic page in `tasqx manual`. The compiler
/// forces a new variant to gain `slug()` and `title()` arms — both are
/// exhaustive matches — but it does NOT force membership in `ALL`, which is
/// a plain array. A variant missing from it is invisible: its commands
/// silently vanish from the manual's table of contents while every command
/// still renders individually, so nothing looks wrong.
#[test]
fn topic_all_lists_every_topic() {
    // Distinctness via slug: `ALL` is the hand-written list, so a duplicate
    // entry would satisfy the declared length while dropping a topic.
    let mut slugs: Vec<&str> = Topic::ALL.iter().map(Topic::slug).collect();
    let before = slugs.len();
    slugs.sort_unstable();
    slugs.dedup();
    assert_eq!(slugs.len(), before, "Topic::ALL contains a duplicate");

    // Every topic a command actually claims must be reachable from ALL.
    let missing: Vec<&str> = COMMAND_REF
        .iter()
        .map(|d| d.topic.slug())
        .filter(|s| !slugs.contains(s))
        .collect();
    assert!(
        missing.is_empty(),
        "topics used by commands but absent from Topic::ALL: {missing:?}"
    );
}

/// The top-level guard above covers VERBS. Nothing covered a verb's
/// SUB-subcommands, which are enumerated by hand inside a `usage` string —
/// so adding `config store` left the documented usage line silently wrong,
/// with every gate green. That is D30's rule (a list kept in sync by hand is
/// a list that will drift) at the one nesting level it had not reached.
///
/// Derived from clap, not from a second list: a new sub-subcommand joins
/// this check the moment it exists.
#[test]
fn every_nested_subcommand_appears_in_its_verbs_usage_line() {
    use clap::CommandFactory;
    let cli = crate::Cli::command();
    for sub in cli.get_subcommands() {
        let nested: Vec<&str> = sub.get_subcommands().map(|c| c.get_name()).collect();
        if nested.is_empty() {
            continue;
        }
        let Some(doc) = COMMAND_REF.iter().find(|d| d.verb == sub.get_name()) else {
            continue;
        };
        let missing: Vec<&&str> = nested.iter().filter(|n| !doc.usage.contains(*n)).collect();
        assert!(
            missing.is_empty(),
            "`{}` has sub-subcommands its documented usage line never names: {missing:?}\n  \
             usage: {}",
            sub.get_name(),
            doc.usage
        );
    }
}

/// The name guard above reaches one level down; nothing reached the FLAGS
/// at that level. `every_clap_flag_is_documented_in_its_verbs_usage` walks
/// `get_subcommands()` and never descends, so a flag on a sub-subcommand —
/// `chart heatmap --year`, `memory search --raw`, `tokens recompute
/// --apply` — carried no documentation obligation at all, which is the
/// exact gap that let `--all` ship undocumented at the top level. Same
/// rule, one nesting deeper: the flag must appear in the parent verb's
/// usage line, the only place `tasqx <verb> -h` will show it. Recursive,
/// so a third nesting level joins the moment it exists.
#[test]
fn every_nested_subcommand_flag_is_documented_in_its_verbs_usage() {
    use clap::CommandFactory;

    let cli = crate::Cli::command();
    let mut seen = 0;
    let mut undocumented: Vec<String> = Vec::new();
    for sub in cli.get_subcommands() {
        let Some(doc) = find(sub.get_name()) else {
            continue; // covered by the verb guard
        };
        let mut flags = Vec::new();
        nested_flags(sub, &mut flags);
        // `sync setup --asked` has the name of `sync --asked`.
        flags.retain(|(long, _)| !INTERNAL_FLAGS.contains(&(sub.get_name(), long.as_str())));
        seen += flags.len();
        for (long, short) in flags {
            // Token-matched with either spelling, same contract as the
            // top-level guard.
            let documented = usage_flags(doc.usage).iter().any(|tok| {
                tok.trim_start_matches('-') == long
                    || short
                        .is_some_and(|c| tok.len() == 2 && tok.starts_with('-') && tok.ends_with(c))
            });
            if !documented {
                undocumented.push(format!("{} … --{long}", sub.get_name()));
            }
        }
    }

    // Floor: chart/memory/tokens/mcp carry eleven nested flags today. An
    // iteration that finds none is the guard silently unplugged, not a CLI
    // that lost its nesting.
    assert!(
        seen >= 10,
        "the nested-flag walk found only {seen} flags — did the recursion break?"
    );
    assert!(
        undocumented.is_empty(),
        "sub-subcommand flags no usage line mentions:\n  {}",
        undocumented.join("\n  ")
    );
}

#[test]
fn command_ref_covers_exactly_the_clap_surface() {
    use clap::CommandFactory;
    let mut real: Vec<String> = crate::Cli::command()
        .get_subcommands()
        .map(|c| c.get_name().to_string())
        .collect();
    let mut doc: Vec<String> = verbs().iter().map(|s| s.to_string()).collect();
    real.sort();
    doc.sort();
    let missing: Vec<_> = real.iter().filter(|v| !doc.contains(v)).collect();
    assert!(
        missing.is_empty(),
        "verbs with no cmddoc entry: {missing:?}"
    );
    let invented: Vec<_> = doc.iter().filter(|v| !real.contains(v)).collect();
    assert!(
        invented.is_empty(),
        "cmddoc entries with no clap subcommand: {invented:?}"
    );
}

#[test]
fn command_ref_aliases_match_clap() {
    use clap::CommandFactory;
    let cmd = crate::Cli::command();
    for d in COMMAND_REF {
        let sub = cmd
            .get_subcommands()
            .find(|c| c.get_name() == d.verb)
            .unwrap_or_else(|| panic!("no clap subcommand: {}", d.verb));
        let mut real: Vec<String> = sub.get_all_aliases().map(|a| a.to_string()).collect();
        let mut ours: Vec<String> = d.aliases.iter().map(|a| a.to_string()).collect();
        real.sort();
        ours.sort();
        assert_eq!(real, ours, "alias drift on `{}`", d.verb);
    }
}

/// (long, short) of every --flag on `cmd`'s descendants, help/version
/// excluded — clap's own, as in the top-level guard.
fn nested_flags(cmd: &clap::Command, out: &mut Vec<(String, Option<char>)>) {
    for sub in cmd.get_subcommands() {
        for arg in sub.get_arguments() {
            let Some(long) = arg.get_long() else { continue };
            if matches!(long, "help" | "version") {
                continue;
            }
            out.push((long.to_string(), arg.get_short()));
        }
        nested_flags(sub, out);
    }
}
