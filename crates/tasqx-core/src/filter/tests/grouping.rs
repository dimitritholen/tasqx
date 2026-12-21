//! `and`, `or`, parentheses and how deep they may nest.

use super::super::grammar::TOKEN_SHAPES;
use super::super::parser::MAX_NESTING;
use super::*;

/// Grouping has to actually GROUP. Nothing in this suite ever *evaluated* a
/// parenthesised filter — the only paren case was inside a
/// `constrains_status` assertion, which returns true either way — so the
/// `Some(")") => break` arm in `parse_and` could be deleted with the whole
/// workspace staying green. Without it, `)` is swallowed as an ordinary
/// token (becoming `Pred::Always`) instead of closing the group, and
/// `(a or b) and c` silently reassociates to `a or (b and c)`.
///
/// That is the worst shape a filter bug can take: no error, no crash, just a
/// full and entirely credible table containing exactly the rows the user
/// asked to exclude. Found by cargo-mutants, not by review.
#[test]
fn parentheses_group_rather_than_reassociating() {
    // a = project:home -> TRUE, b = +api -> FALSE, c = status:done -> FALSE.
    // Correct: (a or b) and c == (T or F) and F == FALSE.
    // Reassociated: a or (b and c) == T or (F and F) == TRUE.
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
    assert!(
        !parsed("(project:home or +api) and status:done").matches(&ctx),
        "the group must bind before `and` — this row was filtered out"
    );
    // The same tokens without parentheses DO match, which is what proves the
    // assertion above is about grouping and not about the predicates.
    assert!(parsed("project:home or +api and status:done").matches(&ctx));
}

/// #229 item 12: `or` with a missing operand is already refused
/// (`+api or` -> `expected a filter term`), but `and` was silently
/// SKIPPED as a no-op separator regardless of position — so a truncated
/// `project:web and`, a leading `and +api`, or `+pr and or +review` (the
/// `and`'s operand slot swallowed by the `or` that follows) all parsed
/// and answered the WIDER set silently, exactly the failure mode this
/// module refuses `or` to prevent.
#[test]
fn a_dangling_and_is_refused_exactly_like_a_dangling_or() {
    for bad in ["+pr and", "and +pr", "+pr and or +review", "and", "and and"] {
        let err = refused(bad);
        assert!(
            err.contains("expected a filter term"),
            "{bad:?} must be refused the same way a dangling `or` is: {err}"
        );
    }
    // The well-formed forms must still work exactly as before.
    let ctx = MatchCtx {
        title: "",
        status: Status::Pending,
        priority: None,
        project: None,
        tags: &["pr".into()],
        due: None,
        completed: None,
        blocked: false,
    };
    assert!(parsed("+pr and status:pending").matches(&ctx));
    assert!(parsed("+pr status:pending").matches(&ctx), "implicit and");
    assert!(!parsed("+pr and status:done").matches(&ctx));

    // The refusal's own "expected" list is generated from VALUE_PREFIXES
    // (`token_shapes_name_every_value_prefix`), so once `proj:` is a real
    // prefix it must be named there too — asserted directly, since a
    // filter that stops being refused cannot exercise `TOKEN_SHAPES` any
    // other way.
    assert!(
        TOKEN_SHAPES.contains("proj:"),
        "the refusal's expected-token list must name every accepted \
         spelling, `proj:` included: {TOKEN_SHAPES}"
    );
}

/// A filter nested past the cap must come back as an `Err`, and the process
/// must still be alive to return it.
///
/// Every `(` costs three stack frames — `parse_or` -> `parse_and` ->
/// `parse_term` -> `parse_or` — so before the cap this input did not fail,
/// it ABORTED: `fatal runtime error: stack overflow`, SIGABRT, which Rust
/// gives no way to catch. The filter string arrives verbatim from
/// `task.list` / `store.export` / `report.*` / `watch`, so any client could
/// end the daemon process for every other client with one call, defeating
/// the `catch_unwind` in `handle_conn` that exists precisely so a bad
/// request never takes the daemon down (an abort is not an unwind).
///
/// 100_000 and not a friendlier number on purpose: a release build survived
/// 10_000, so a smaller case here would have passed against the unfixed
/// parser and proved nothing. ~50 KB of input is also well under the
/// daemon's `MAX_FRAME_BYTES` (1 MiB), which is why the frame cap was not
/// already a guard.
#[test]
fn deep_nesting_is_refused_rather_than_overflowing_the_stack() {
    let err = Filter::parse(&"(".repeat(100_000), anchor())
        .expect_err("100k nested groups must be refused, not parsed")
        .to_string();
    assert!(
        err.contains("nest") && err.contains(&MAX_NESTING.to_string()),
        "the refusal must name nesting and the cap, got {err:?}"
    );
    // The unclosed-`(` check must not shadow it: a *closed* nest is equally
    // fatal and equally refused, so the cap is what is being asserted here
    // rather than the balance check that happens to sit on the same path.
    let closed = format!("{}@working{}", "(".repeat(100_000), ")".repeat(100_000));
    let err = Filter::parse(&closed, anchor())
        .expect_err("a balanced 100k-deep nest is still too deep")
        .to_string();
    assert!(
        err.contains("nest"),
        "a balanced deep nest must be refused for nesting, not for balance, got {err:?}"
    );
}

/// The cap has to sit far above anything a person or a composer writes, and
/// the boundary has to be exact — a cap that refuses one group fewer than it
/// advertises turns a working filter into a `bad_request` for no reason.
///
/// `html.rs` wraps the caller's filter in one more paren (`({f}) and
/// @working`), so the usable depth for a client is the cap minus one; at 64
/// that is still two orders of magnitude past any real filter.
#[test]
fn nesting_up_to_the_cap_still_parses_and_groups() {
    let deep = format!(
        "{}project:home{}",
        "(".repeat(MAX_NESTING as usize),
        ")".repeat(MAX_NESTING as usize)
    );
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
    // Parses AND still means what it says: a cap that quietly truncated the
    // tree would also "parse".
    assert!(parsed(&deep).matches(&ctx));
    assert!(!parsed(&deep).matches(&ctx_for(Status::Pending)));

    let over = format!(
        "{}project:home{}",
        "(".repeat(MAX_NESTING as usize + 1),
        ")".repeat(MAX_NESTING as usize + 1)
    );
    assert!(
        Filter::parse(&over, anchor()).is_err(),
        "one group past the cap must be refused, or the cap is not the cap"
    );
}

/// Depth is a depth, not a running total. Incrementing on `(` without
/// giving the count back on `)` is the easy way to write this cap, and it
/// refuses `(+a) (+b) (+c) ...` — a flat list of sibling groups that never
/// nests at all and costs no stack — once the list is longer than the cap.
/// That failure mode is invisible to the deep-nesting test above, and it
/// breaks filters people actually write.
#[test]
fn sibling_groups_do_not_accumulate_depth() {
    let flat = vec!["(project:home)"; 5_000].join(" or ");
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
    // Not through `parsed`: its panic message echoes the filter, and this
    // one is 70 KB of `(project:home)`.
    let f = Filter::parse(&flat, anchor())
        .unwrap_or_else(|e| panic!("5000 sibling groups nest one deep, so: {e}"));
    assert!(f.matches(&ctx));
}
