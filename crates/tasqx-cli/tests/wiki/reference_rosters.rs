//! The lists the wiki restates from the code: clearable fields, `memory`
//! subcommands, exit codes and filter predicates.

use super::support::{chunks, pages, pages_and_readme, read_text, wiki_and_guides};
use std::path::Path;

/// Every exit code the CLI can leave with.
///
/// Derived: [`ErrorCode::exit_code`] owns the mapping, so a renumbered code
/// reaches the prose guards without anyone retyping a literal. `0` is success
/// and belongs to no error code. The variants are listed here because
/// `ErrorCode::ALL` is test-local to `tasqx-core` on purpose ("a `pub ALL`
/// would be API surface with no consumer"), and a guard is not reason enough
/// to widen a published API.
fn expected_exit_codes() -> Vec<i32> {
    use tasqx_core::ErrorCode;
    // MEMBERSHIP is derived, not just the numbers. This used to retype the
    // five variants, so adding a sixth left every roster green; and the floor
    // underneath (`>= 5`, against six codes) meant deleting `6` from all three
    // documents passed too. Both halves came from the same mistake: asking how
    // MANY instead of asking WHICH.
    let mut codes: Vec<i32> = ErrorCode::all().iter().map(|c| c.exit_code()).collect();
    codes.push(0);
    codes.sort_unstable();
    codes.dedup();
    codes
}

/// Every field `modify --clear` accepts must be named where the wiki lists them.
///
/// It drifted to eight of nine. `tracked` joined `CLEARABLE`, the generated
/// guide picked it up through the binding it already had
/// (`documented_clear_fields_match_the_parser`), and the hand-written page
/// went on listing the set it was written against. The flag refuses nothing —
/// a reader simply never learns the field can be cleared at all.
#[test]
fn the_wiki_lists_every_clearable_field() {
    let fields = tasqx_cli::clearable_fields();
    assert!(
        fields.len() >= 8,
        "the parser reports only {} clearable fields — the derivation broke",
        fields.len()
    );

    const OPENS: &str = "`--clear` works for:";
    let (page, text) = pages()
        .into_iter()
        .find(|(_, t)| t.contains(OPENS))
        .expect("some wiki page lists what `--clear` accepts");
    // The ROSTER, not the paragraph: the list ends at its own sentence break,
    // so a field dropped from it cannot be satisfied by the same word
    // appearing in the prose underneath ("Tags are also not `tracked`").
    // Equality, not containment, so a field the parser drops must leave too.
    let list = text
        .split(OPENS)
        .nth(1)
        .expect("checked above")
        .split(". ")
        .next()
        .expect("the list ends at the first sentence break");
    let named: Vec<&str> = list.split('`').skip(1).step_by(2).collect();

    assert_eq!(
        named, fields,
        "{page}'s `--clear` roster is not the parser's. The page lists \
         {named:?}; `CLEARABLE` is {fields:?}. A reader cannot clear a field \
         the page omits, and will try to clear one it invents."
    );
}

/// Every `tasqx memory` subcommand must have a wiki section.
///
/// The page documented five of seven: `memory list` — a full-screen browser
/// (D121) — and `memory update` appeared nowhere under `docs/wiki/`, which
/// left the page calling `rm` the only way to deal with a wrong document when
/// `update` corrects one in place.
///
/// The verb-level guard in `page_structure.rs` cannot catch this: `memory`
/// counts as covered the moment any `tasqx memory <anything>` heading exists.
#[test]
fn the_wiki_documents_every_memory_subcommand() {
    let subs = tasqx_cli::memory_subcommand_names();
    assert!(
        subs.len() >= 5,
        "clap reports only {} memory subcommands — the derivation broke",
        subs.len()
    );

    let headings: Vec<String> = wiki_and_guides()
        .iter()
        .flat_map(|(_, text)| {
            text.lines()
                .filter(|l| l.starts_with('#'))
                .map(|l| l.trim_start_matches('#').trim().to_string())
                .collect::<Vec<_>>()
        })
        .collect();

    for sub in &subs {
        let want = format!("tasqx memory {sub}");
        assert!(
            headings.contains(&want),
            "no wiki page has a `{want}` heading — the command ships and the \
             wiki that claims to explain every command never mentions it"
        );
    }
}

/// A wiki (or README) chunk that lists exit codes must list every code the CLI
/// can leave with.
///
/// Two were missing, and for the same reason. `tasqx --no-daemon watch` exits
/// 1; `echo '{"tasqx":"2",…}' | tasqx api` exits 6. Every roster jumped 0 → 2,
/// so a script author reads it as an enumeration they may rely on and treats
/// both as impossible.
///
/// The numbers are DERIVED from [`ErrorCode::exit_code`], the mapping that
/// decides them, so renumbering a code moves this guard rather than leaving it
/// asserting a stale literal. The variant list is spelled out because
/// `ErrorCode::ALL` is deliberately test-local to `tasqx-core`; a floor below
/// catches a list that stops enumerating.
///
/// Backticked spellings only. The first version also accepted a bare `" 1 "`,
/// which "and 1 other thing to know" satisfies while exit 1 stays
/// undocumented.
#[test]
fn every_wiki_exit_code_roster_names_every_code() {
    let codes = expected_exit_codes();
    let mut rosters = 0;
    for (name, text) in pages_and_readme() {
        for chunk in chunks(&text) {
            let lower = chunk.to_lowercase();
            if !lower.contains("exit code")
                || !lower.contains("not found")
                || !lower.contains("conflict")
            {
                continue;
            }
            rosters += 1;
            for code in &codes {
                assert!(
                    chunk.contains(&format!("`{code}`")),
                    "{name} lists exit codes and never names `{code}`. The CLI \
                     can leave with {codes:?}, and a roster a script author \
                     reads as exhaustive must be:\n{chunk}"
                );
            }
        }
    }
    assert!(
        rosters >= 2,
        "found only {rosters} exit-code rosters in the wiki — the scan stopped \
         finding them and this guard is checking almost nothing"
    );
}

/// The two filter tables must name every predicate the grammar accepts. The
/// lists are the pub vocabulary in tasqx-core, so a predicate added there and
/// forgotten here fails this test rather than shipping undocumented (#4107).
#[test]
fn the_filter_tables_name_every_grammar_predicate() {
    use tasqx_core::filter::{CLAIM_KEYWORDS, KEYWORDS, STALLED_KEYWORDS, VALUE_PREFIXES};
    let table_of = |path: &str, heading: &str| {
        let text = read_text(&Path::new(env!("CARGO_MANIFEST_DIR")).join(path));
        let rest = text
            .split(heading)
            .nth(1)
            .unwrap_or_else(|| panic!("{path}: no {heading}"));
        rest.split("\n## ").next().unwrap().to_string()
    };
    let tables = [
        (
            "docs/wiki/Finding-Tasks.md",
            table_of("../../docs/wiki/Finding-Tasks.md", "## The filter language"),
        ),
        (
            "docs/site/filters.md",
            table_of("../../docs/site/filters.md", "## Predicates"),
        ),
    ];
    let wanted = VALUE_PREFIXES
        .iter()
        .map(|(p, _)| *p)
        .chain(KEYWORDS)
        .chain(CLAIM_KEYWORDS)
        .chain(STALLED_KEYWORDS);
    for token in wanted {
        for (page, table) in &tables {
            assert!(
                table.contains(&format!("`{token}")),
                "{page}: filter table lacks `{token}`"
            );
        }
    }
}
