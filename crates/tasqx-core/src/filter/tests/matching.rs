//! Which rows each predicate selects.

use super::*;

/// D210: a bare word is a case-insensitive substring of the title; several
/// bare words are ANDed, in any order.
#[test]
fn bare_words_are_title_terms_anded() {
    let f = parsed("weekly review");
    assert!(titled(&f, "Weekly planning REVIEW"));
    assert!(!titled(&f, "Weekly planning"));
    assert!(titled(&parsed("PLAN"), "weekly planning review"));
    // A term composes with the rest of the grammar.
    assert!(titled(&parsed("plan or status:done"), "a plan"));
    assert!(!titled(&parsed("plan -x"), "nothing"));
}

/// D210: a quoted phrase is ONE substring, spaces included; it may hold a
/// colon, which an unquoted word may not.
#[test]
fn a_quoted_phrase_is_one_substring() {
    let f = parsed(r#""memory explorer""#);
    assert!(titled(&f, "The Memory Explorer screen"));
    assert!(!titled(&f, "explorer of memory"));
    assert!(titled(&parsed(r#""fix: it""#), "Fix: it now"));
}

/// D210: `title:` is the explicit spelling, quoted or not.
#[test]
fn the_title_key_matches_like_a_bare_word() {
    assert!(titled(&parsed("title:plan"), "A Plan"));
    assert!(titled(&parsed(r#"title:"a plan""#), "is A Plan"));
    assert!(!titled(&parsed(r#"title:"a plan""#), "plan a"));
    assert!(refused("title:").contains("needs a value"));
}

/// D210: matching is in memory, so `%` and `_` are plain characters. Pinned
/// because the ruling named LIKE escaping and a future SQL push-down must
/// not turn them into wildcards.
#[test]
fn percent_and_underscore_in_a_title_term_are_literal() {
    assert!(titled(&parsed("100%"), "reach 100% coverage"));
    assert!(!titled(&parsed("100%"), "reach 1000 coverage"));
    assert!(titled(&parsed("a_b"), "see a_b"));
    assert!(!titled(&parsed("a_b"), "see axb"));
}

/// D210: `status:any` / `status:all` restrict nothing, and count as having
/// named a status so the report and agenda defaults step aside.
#[test]
fn status_any_matches_every_status_and_overrides_defaults() {
    for word in ["status:any", "status:all", "status:ANY"] {
        let f = parsed(word);
        assert!(f.constrains_status(), "{word}");
        for s in Status::ALL {
            assert!(f.matches(&ctx_for(s)), "{word} {s:?}");
        }
    }
}

fn ctx_with_priority(priority: Option<Priority>) -> MatchCtx<'static> {
    MatchCtx {
        title: "",
        status: Status::Pending,
        priority,
        project: None,
        tags: &[],
        due: None,
        completed: None,
        blocked: false,
    }
}

/// #229 item 5: `proj:` is a valid write-side sugar (`tasqx-cli`'s
/// `sugar.rs`, and the manual documents it) but the read side refused it
/// with `unknown filter token`, and the refusal's own "expected" list did
/// not even mention it — a user who learns the alias from `add` or the
/// manual hits a wall on `list`/`report`/`export`/`watch`, all of which
/// share this one parser. Accepting it here, rather than dropping the
/// write-side alias, is the cheaper of the two fixes the finding names.
#[test]
fn proj_is_accepted_as_an_alias_of_project_on_the_read_side_too() {
    let ctx = MatchCtx {
        title: "",
        status: Status::Pending,
        priority: None,
        project: Some("home"),
        tags: &[],
        due: None,
        completed: None,
        blocked: false,
    };
    assert!(parsed("proj:home").matches(&ctx));
    assert!(!parsed("proj:elsewhere").matches(&ctx));
}

/// `-tag` was the one predicate whose *evaluation* nothing exercised. The
/// engine's `task.list` test covers `+tag`, and every context built in this
/// module used an empty tag list — the single case where including and
/// excluding return the same answer — so `Pred::TagExclude` was only ever
/// asked about tasks that had no tags to exclude.
///
/// Mutation testing found three separate one-character edits that the whole
/// 299-test suite accepted: deleting the `!` in `eval_pred`, flipping its
/// `==` to `!=`, and deleting the `!` in `predicate`'s emptiness check (which
/// routes `-infra` to the always-true token instead of an exclusion). All
/// three ship the same user-visible bug, and it is the worst possible shape:
/// `tasqx list -infra` returns a full, plausible-looking table consisting of
/// exactly the tasks the user asked to hide.
#[test]
fn tag_exclusion_hides_tagged_tasks_and_keeps_every_other_task() {
    let has_infra: Vec<String> = vec!["infra".into(), "api".into()];
    let other_tag: Vec<String> = vec!["docs".into()];
    let no_tags: Vec<String> = vec![];

    let f = parsed("-infra");
    assert!(
        !f.matches(&ctx_tagged(&has_infra)),
        "-infra must hide a task tagged infra"
    );
    // Load-bearing: a task carrying some *other* tag is what separates a
    // correct exclusion from one whose comparison has been inverted.
    assert!(
        f.matches(&ctx_tagged(&other_tag)),
        "-infra must keep a task tagged only docs"
    );
    assert!(
        f.matches(&ctx_tagged(&no_tags)),
        "-infra must keep an untagged task"
    );

    // The include/exclude pair must stay exact opposites on the same rows.
    let inc = parsed("+infra");
    for tags in [&has_infra, &other_tag, &no_tags] {
        assert_ne!(
            inc.matches(&ctx_tagged(tags)),
            f.matches(&ctx_tagged(tags)),
            "+infra and -infra disagree on {tags:?}"
        );
    }
}

/// Every real status name must select exactly its own rows — the property the
/// old `ctx.status == s` string compare gave for free and that parsing must
/// not quietly lose. Driven off `Status::ALL`, so a new variant is covered
/// the moment it exists rather than when someone remembers to add a case.
#[test]
fn each_status_value_selects_exactly_that_status() {
    for want in Status::ALL {
        let f = parsed(&format!("status:{}", want.as_str()));
        for have in Status::ALL {
            assert_eq!(
                f.matches(&ctx_for(have)),
                want == have,
                "status:{} vs a {have:?} row",
                want.as_str()
            );
        }
    }
}

/// #187 — priority was first-class on write (`!high`, the `P` column, a
/// `report priority` grouping axis) and unwritable in the filter DSL:
/// `tasqx list priority:H` was `unknown filter token`. `priority:` now
/// exists on the same terms `status:` does — a closed, compile-time
/// vocabulary (D34) — and reuses [`Priority::parse`] so a caller cannot
/// find a spelling the write side accepts and this predicate refuses.
#[test]
fn each_priority_value_selects_exactly_that_priority() {
    for want in Priority::ALL {
        let f = parsed(&format!("priority:{}", want.as_str()));
        for have in Priority::ALL {
            assert_eq!(
                f.matches(&ctx_with_priority(Some(have))),
                want == have,
                "priority:{} vs a {have:?} row",
                want.as_str()
            );
        }
        // A task carrying no priority satisfies no `priority:` bound — the
        // same rule an undated task already has for `due.before:`/
        // `due.after:` (see `instant_cmp`'s doc).
        assert!(
            !f.matches(&ctx_with_priority(None)),
            "priority:{} must not select a bare row",
            want.as_str()
        );
    }
    // The forgiving spellings `Priority::parse` accepts on write must work
    // here too, since a caller must not find one door narrower than the
    // other.
    assert!(parsed("priority:high").matches(&ctx_with_priority(Some(Priority::H))));
}

/// `@working` is documented as "pending|active AND not blocked". It used to
/// be two string equality checks; now it is a `matches!` on the enum, and the
/// set it covers is exactly the thing a new `Status` variant would perturb.
/// Pinned by enumeration so the doc comment and the code cannot drift apart.
#[test]
fn working_covers_pending_and_active_only_and_never_when_blocked() {
    let f = parsed("@working");
    for status in Status::ALL {
        let want = matches!(status, Status::Pending | Status::Active);
        assert_eq!(f.matches(&ctx_for(status)), want, "@working vs {status:?}");

        let blocked = MatchCtx {
            title: "",
            blocked: true,
            ..ctx_for(status)
        };
        assert!(
            !f.matches(&blocked),
            "@working must exclude blocked {status:?}"
        );
    }
}

/// `status:blocked` is the one input where the token a user typed and the
/// predicate they get diverge: `predicate()` maps it to `Pred::Blocked`, not
/// `Pred::Status`, so D24's default still fires even though the word
/// `status:` was typed. That is deliberate, not an oversight. `blocked` is a
/// *derived flag* (has >=1 unresolved dependency), not a member of the
/// status set — and a cancelled task can still carry unresolved edges, so
/// without the default "show me blocked work" would quietly include work
/// nobody will ever unblock. Pinned here so a future editor who spots the
/// asymmetry changes it on purpose rather than by accident.
#[test]
fn blocked_is_a_derived_flag_not_a_status_constraint() {
    for input in ["status:blocked", "@blocked", "+blocked"] {
        assert!(
            !parsed(input).constrains_status(),
            "{input:?} must not suppress the exclude-cancelled default"
        );
    }
}
