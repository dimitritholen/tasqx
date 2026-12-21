use serde_json::{json, Value};

use super::super::tag_names::tags_from;
use super::super::tests::values;
use super::*;

/// A candidate the SHELL can deliver is not automatically a candidate the
/// PARSER accepts, and conflating the two shipped a silent misfile.
///
/// `:x` is a legal project name and is perfectly deliverable; `project:` +
/// `:x` is `project::x`, which `sugar::split_key` refuses as a Rust path. The
/// task then went to the DEFAULT project with the candidate appended to its
/// title, at exit 0 — measured against the built binary. The gate reads the
/// answer out of `sugar::parsed_value_of` rather than restating a `::` rule
/// that already moved once.
///
/// Mutation-proven: dropping the `parsed_value_of` filter in [`prefixed`]
/// reddens this test, and `every_offered_candidate_produces_the_command_it_promises`
/// end to end.
#[test]
fn a_candidate_the_sugar_parser_would_refuse_is_not_offered() {
    let offered = |spelling: &str, typed: &str, names: &[&str]| -> Vec<String> {
        prefixed(
            spelling,
            typed,
            names.iter().map(|s| (*s).to_string()).collect(),
        )
        .iter()
        .map(|c| c.get_value().to_string_lossy().into_owned())
        .collect()
    };

    assert_eq!(
        offered("project:", "", &[":x", "work"]),
        ["project:work"],
        "`project::x` is a Rust path to the parser, so it must not be a menu \
         entry — accepting it files the task under the default project"
    );
    assert_eq!(offered("proj:", "", &[":x", "work"]), ["proj:work"]);

    // The tag arm shares the gate and needs it for nothing today; asserted
    // anyway, because `tag_of`'s refusals are the ones most likely to grow.
    assert_eq!(offered("+", "", &["api", "docs"]), ["+api", "+docs"]);
    // A dash-led name survives here and is withheld at the flag surface —
    // the asymmetry `shell_word`'s test states, proven through the real seam.
    assert_eq!(offered("+", "", &["-lead"]), ["+-lead"]);
}

/// The cap bounds the MENU, not the vocabulary: a name that exists and
/// uniquely matches what the user typed must be offered however late it
/// sorts.
///
/// This is the ordering [`MAX_VALUE_CANDIDATES`]'s doc describes and the code
/// did not have for one commit: the cap sat in [`tags_from`], so on a store
/// with more than two hundred tags `+api<TAB>` answered nothing while an
/// api-tagged task sat in the store — the exact silent tag loss [`tag_names`]
/// sends no `limit` to avoid, merely reordered alphabetically.
///
/// Mutation-proven: putting `truncate(MAX_VALUE_CANDIDATES)` back into
/// `tags_from` reddens this naming the tag it swallowed.
#[test]
fn the_cap_applies_after_the_prefix_not_before_it() {
    let many: Vec<String> = (0..MAX_VALUE_CANDIDATES * 2)
        .map(|i| format!("a{i:04}"))
        .chain(["zebra".to_string()])
        .collect();

    let late = prefixed("+", "zeb", many.clone());
    assert_eq!(
        late.len(),
        1,
        "`zebra` sorts past the cap but uniquely matches `zeb`, so Tab must \
         still find it; got {late:?}"
    );

    // And the cap is still a cap for what DOES survive the prefix.
    assert_eq!(prefixed("+", "a", many).len(), MAX_VALUE_CANDIDATES);

    // The readers hand the whole vocabulary over; capping there is what put
    // the cut before the prefix.
    let rows: Vec<Value> = many_tag_rows(MAX_VALUE_CANDIDATES * 2 + 1);
    assert_eq!(
        tags_from(&json!({ "tasks": rows })).len(),
        MAX_VALUE_CANDIDATES * 2 + 1,
        "`tags_from` must not truncate — the prefix has not been applied yet"
    );
}

/// One task per tag, which is the shape `task.list` really returns.
fn many_tag_rows(n: usize) -> Vec<Value> {
    (0..n)
        .map(|i| json!({ "tags": [format!("t{i:04}")] }))
        .collect()
}

/// The two dispatcher arms that need no store, so they can be driven in
/// process: an ordinary title word offers nothing, and `!` offers the
/// engine's priority table.
///
/// The `+` and `project:` arms are deliberately NOT driven here — they call
/// `super::lookup`, which would open whatever store this developer's
/// environment points at. They are proven end to end against a seeded store
/// in `tests/completion/store_values.rs`, through the real binary and the real callback
/// protocol, which is the only place that proof means anything.
#[test]
fn a_title_word_offers_nothing_and_a_bang_offers_priorities() {
    for prose in ["zz", "Ship", "the", "Display", "recur::advance_once", ""] {
        assert!(
            sugar_candidates(prose).is_empty(),
            "{prose:?} is title text and must offer nothing"
        );
    }

    let all: Vec<String> = values(sugar_candidates("!"));
    assert_eq!(all, ["!H", "!high", "!M", "!medium", "!med", "!L", "!low"]);
    // Filtered by what has been typed, prefix re-attached.
    assert_eq!(values(sugar_candidates("!hi")), ["!high"]);
    assert_eq!(values(sugar_candidates("!zz")), Vec::<String>::new());
}

/// `project::config` is a Rust path, not a project key — the same refusal
/// `sugar::split_key` makes on the parse path, made here so a Tab press in
/// the middle of typing one does not go to the store.
#[test]
fn a_rust_path_is_not_a_sugar_prefix() {
    for path in ["project::config", "recur::advance_once", "due::soon"] {
        assert!(
            sugar_candidates(path).is_empty(),
            "{path:?} is a path and must not reach a provider"
        );
    }
}

/// Both aliases of the project key survive into the candidate, because the
/// candidate replaces the whole word and rewriting `proj:` to `project:`
/// would change what the user chose to type.
#[test]
fn the_key_spelling_the_user_typed_is_the_one_that_comes_back() {
    let names = vec!["work".to_string(), "home".to_string()];
    assert_eq!(
        values(prefixed("proj:", "", names.clone())),
        ["proj:work", "proj:home"]
    );
    assert_eq!(values(prefixed("project:", "wo", names)), ["project:work"]);
}
