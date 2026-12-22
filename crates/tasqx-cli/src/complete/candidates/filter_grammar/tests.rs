use super::super::shell_word::deliverable_as_one_word;
use super::super::tests::values;
use super::*;

/// A bare partial word offers the SHAPES the grammar accepts, and it offers
/// them out of core's registries rather than out of a list kept here.
///
/// Asserted as an exact set built from those same registries, which sounds
/// circular and is not: what it pins is that every entry reaches the menu and
/// nothing else does. A prefix dropped from `VALUE_PREFIXES` reddens core's
/// own `token_shapes_name_every_value_prefix`; a prefix silently skipped
/// HERE — filtered out by some rule added later — reddens this.
#[test]
fn a_bare_partial_offers_the_grammar_shapes() {
    let want: Vec<String> = filter::KEYWORDS
        .into_iter()
        .chain(filter::CLAIM_KEYWORDS)
        .chain(filter::STALLED_KEYWORDS)
        .chain(filter::OPERATORS)
        .chain(filter::VALUE_PREFIXES.iter().map(|&(p, _)| p))
        .map(str::to_string)
        .collect();
    assert_eq!(values(filter_candidates("")), want);
    // The registries really do carry the tokens a reader expects to see, so
    // the assertion above is not satisfiable by two empty lists.
    for shape in ["@working", "@blocked", "and", "or", "project:", "status:"] {
        assert!(want.iter().any(|w| w == shape), "{shape:?} missing");
    }

    // Filtered by what has been typed, case-sensitively, exactly as clap's
    // engine filters a possible value.
    assert_eq!(
        values(filter_candidates("@")),
        ["@working", "@blocked", "@claimed", "@stalled"]
    );
    assert_eq!(values(filter_candidates("@w")), ["@working"]);
    // #229 item 5: `proj:` joined `project:` as a real read-side prefix,
    // so both now complete a "pro" partial.
    assert_eq!(values(filter_candidates("pro")), ["project:", "proj:"]);
    assert_eq!(
        values(filter_candidates("due.")),
        ["due.before:", "due.after:"]
    );
    assert_eq!(values(filter_candidates("@W")), Vec::<String>::new());
    // Prose is not a filter shape and must offer nothing rather than the
    // whole grammar — the same rule the sugar dispatcher applies to a title.
    assert_eq!(values(filter_candidates("zzq")), Vec::<String>::new());
}

/// `(` and `)` are grammar terminals and are deliberately NOT offered.
///
/// Pinned rather than left implicit, because "the registries happen not to
/// contain them" is a fact somebody could undo in one line while believing
/// they were completing the grammar. A bare `(` is the one candidate no shell
/// delivers: bash calls it a syntax error and PowerShell opens a
/// subexpression, which is the class `deliverable_as_one_word` refuses.
#[test]
fn parentheses_are_not_offered_because_no_shell_delivers_one() {
    for typed in ["", "(", ")"] {
        for got in values(filter_candidates(typed)) {
            assert!(
                !got.contains('(') && !got.contains(')'),
                "`list {typed}<TAB>` offered {got:?}, which a shell cannot \
                 insert as one word"
            );
        }
    }
    assert!(!deliverable_as_one_word("("));
}

/// `status:` is the one filter vocabulary that is closed and compiled in, so
/// it answers without a store — and it answers with exactly `Status::ALL`.
///
/// Driven off the enum rather than a list of five spellings, so a sixth
/// variant joins the menu the day it exists rather than when someone
/// remembers this test.
#[test]
fn a_status_prefix_offers_the_closed_status_set() {
    let want: Vec<String> = Status::ALL
        .iter()
        .map(|s| format!("status:{}", s.as_str()))
        .collect();
    assert_eq!(values(filter_candidates("status:")), want);
    assert_eq!(values(filter_candidates("status:d")), ["status:done"]);
    assert_eq!(
        values(filter_candidates("status:zz")),
        Vec::<String>::new(),
        "a value no status starts with must offer nothing, not everything"
    );
    // `status:blocked` is a third spelling of `@blocked` and is not a member
    // of the status set; the keyword menu is where the blocked flag lives.
    assert!(!values(filter_candidates("status:")).contains(&"status:blocked".to_string()));
}

/// The four date-shaped keys offer NOTHING, and that is the answer rather
/// than a gap: they take whatever `datetime::parse_when` takes, which is an
/// open natural-language vocabulary no module exports.
///
/// Driven off the registry so the day a fifth date key is added it is covered
/// without this test being touched — and so that a key whose vocabulary was
/// mis-declared as `Date` shows up here as a menu that went quiet.
#[test]
fn a_date_bound_offers_nothing_because_its_vocabulary_is_open() {
    let mut seen = 0;
    for (prefix, vocabulary) in filter::VALUE_PREFIXES {
        if vocabulary != Vocabulary::Date {
            continue;
        }
        seen += 1;
        assert!(
            filter_candidates(prefix).is_empty(),
            "`{prefix}<TAB>` offered a menu for a vocabulary that has no list"
        );
        assert!(filter_candidates(&format!("{prefix}tomo")).is_empty());
    }
    assert_eq!(seen, 4, "the grammar declares four date bounds");
}

/// The round-trip gate, and the case that makes it a VALUE check rather than
/// a parse check.
///
/// A tag genuinely named `blocked` composes `+blocked`, which parses
/// perfectly — as the derived blocked FLAG, because `filter/predicate.rs`
/// claims that spelling before it reaches the tag branch. Offering it means
/// Tab silently swaps "tasks tagged blocked" for "tasks with an unresolved
/// dependency", at exit 0. A gate that only asked "does this parse?" would
/// ship it.
///
/// Mutation-proven: dropping the `parses_back_to` filter in [`composed`]
/// reddens this naming `+blocked`, and `-lead` with it.
#[test]
fn a_candidate_the_filter_parser_would_read_differently_is_not_offered() {
    let offered = |prefix: &str, typed: &str, names: &[&str]| -> Vec<String> {
        values(composed(
            prefix,
            typed,
            names.iter().map(|s| (*s).to_string()).collect(),
        ))
    };

    assert_eq!(
        offered("+", "", &["blocked", "api"]),
        ["+api"],
        "`+blocked` is the derived blocked flag, not the tag `blocked`, so \
         offering it answers a different question at exit 0"
    );
    // The exclusion spelling of the same tag is fine and must stay offered:
    // only `+blocked` is claimed by the flag.
    assert_eq!(offered("-", "", &["blocked"]), ["-blocked"]);
    // A tag whose name begins with a dash composes `--lead`, which the
    // grammar refuses as a mistyped flag — the refusal that lets `argv` tell
    // a filter token from a flag one token at a time.
    assert_eq!(offered("-", "", &["-lead", "api"]), ["-api"]);
    // ...and is perfectly includable, because `+-lead` is not flag-shaped.
    assert_eq!(offered("+", "", &["-lead"]), ["+-lead"]);
    // An empty value composes a bare `+`, an unknown token.
    assert_eq!(offered("+", "", &[""]), Vec::<String>::new());
    // The ordinary case still works, or the assertions above would be
    // satisfied by a gate that refuses everything.
    assert_eq!(
        offered("project:", "wo", &["work", "home"]),
        ["project:work"]
    );
}

/// The cap bounds the MENU, not the vocabulary — the filter surface's copy of
/// the property `the_cap_applies_after_the_prefix_not_before_it` pins on the
/// sugar surface, and it needs its own because it is a second `take` in a
/// second function.
///
/// Mutation-proven: moving the `take` above the `starts_with` filter in
/// [`composed`] reddens this naming the tag it swallowed.
#[test]
fn the_filter_cap_applies_after_the_typed_word() {
    let many: Vec<String> = (0..MAX_VALUE_CANDIDATES * 2)
        .map(|i| format!("a{i:04}"))
        .chain(["zebra".to_string()])
        .collect();

    let late = values(composed("-", "zeb", many.clone()));
    assert_eq!(
        late,
        ["-zebra"],
        "`zebra` sorts past the cap but uniquely matches `zeb`, so \
         `list -zeb<TAB>` must still find it; got {late:?}"
    );
    assert_eq!(composed("+", "a", many).len(), MAX_VALUE_CANDIDATES);
}
