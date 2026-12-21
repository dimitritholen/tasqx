//! What a filter says about itself without a row: the reads over the parsed tree.

use super::*;

/// `report.summary` only applies its exclude-cancelled default when the
/// caller has *not* said anything about status (D24 rule 2). Getting this
/// predicate wrong is silent: too eager and `tasqx report status:cancelled`
/// returns an empty table, too lax and the default never fires. The check
/// must be structural — a lexical `contains("status")` would call
/// `+status-page` a status constraint and miss `@working` entirely.
#[test]
fn constrains_status_sees_only_real_status_predicates() {
    for (input, want) in [
        ("", false),
        ("project:x", false),
        ("+api -infra", false),
        ("status:pending", true),
        ("@working", true),                 // expands to pending|active
        ("project:x or status:done", true), // must reach into Or branches
        ("(project:x and +api) or @working", true),
    ] {
        assert_eq!(
            parsed(input).constrains_status(),
            want,
            "constrains_status({input:?})"
        );
    }
}

/// The round-trip accessor the CLI's completion gate is built on, including
/// the case that makes it a VALUE check rather than a parse check.
///
/// `+blocked` parses — as the derived blocked flag, not as a tag named
/// `blocked` — so a completion that only asked "does this parse?" would
/// offer it for such a tag and silently answer a different question at exit
/// 0. That is the shape this accessor exists to make refusable.
#[test]
fn sole_value_hands_back_what_the_token_carried() {
    let value = |s: &str| {
        Filter::parse(s, anchor())
            .ok()
            .and_then(|f| f.sole_value().map(str::to_string))
    };
    assert_eq!(value("+api"), Some("api".to_string()));
    assert_eq!(value("-api"), Some("api".to_string()));
    assert_eq!(value("project:work"), Some("work".to_string()));
    assert_eq!(value("status:done"), Some("done".to_string()));
    // The trap: a tag literally named `blocked` cannot be spelled `+blocked`.
    assert_eq!(value("+blocked"), None);
    assert_eq!(value("@working"), None);
    // A date bound resolved its value away at parse time, by design.
    assert_eq!(value("due.before:tomorrow"), None);
    // Not one predicate at all, so there is no single value to hand back.
    assert_eq!(value("+api +infra"), None);
    assert_eq!(value("+api or +infra"), None);
    // The empty filter is `Pred::Always`, which carries nothing.
    assert_eq!(value(""), None);
}

/// D109's seam: every `project:`/`proj:` value in the tree, including
/// both sides of an `or` and duplicates, is what the three engine call
/// sites walk to validate against the live projects table.
#[test]
fn project_names_collects_every_project_value_in_the_tree() {
    let names = |s: &str| {
        Filter::parse(s, anchor())
            .unwrap_or_else(|e| panic!("{s:?} must parse: {e}"))
            .project_names()
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    assert_eq!(names("project:work"), vec!["work".to_string()]);
    assert_eq!(names("proj:work"), vec!["work".to_string()]);
    assert_eq!(
        names("project:work or project:home"),
        vec!["work".to_string(), "home".to_string()]
    );
    assert_eq!(
        names("project:work and project:work"),
        vec!["work".to_string(), "work".to_string()],
        "duplicates are not collapsed — the caller decides what to do with them"
    );
    // No `project:` predicate at all: nothing to validate.
    assert_eq!(names("status:done"), Vec::<String>::new());
    assert_eq!(names(""), Vec::<String>::new());
}

/// D171: only the empty string is unfiltered — a predicate that happens to
/// match every row (e.g. a status every task has) still counts as a filter
/// the caller wrote on purpose.
#[test]
fn is_unfiltered_is_true_only_for_the_empty_filter() {
    let parses = |s: &str| Filter::parse(s, anchor()).unwrap_or_else(|e| panic!("{s:?}: {e}"));
    assert!(parses("").is_unfiltered());
    assert!(!parses("status:pending").is_unfiltered());
    assert!(!parses("project:work").is_unfiltered());
    assert!(!parses("+tag").is_unfiltered());
}
