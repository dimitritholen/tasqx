//! The grammar block is documentation, and documentation drifts: it is held here
//! to the prefixes, keywords and token shapes the code reads.

use super::super::grammar::TOKEN_SHAPES;
use super::*;

/// The grammar block, as the docs show it — the same string, by construction.
fn grammar() -> &'static str {
    GRAMMAR
}

/// `VALUE_PREFIXES` is a hand-maintained mirror of the grammar, so a
/// seventh `key:` predicate added to `GRAMMAR` alone would lose shell
/// quoting on that key with no other symptom than a confusing "unknown
/// filter token". The guard reads the grammar text rather than trusting the
/// list, so the two cannot drift apart in silence.
#[test]
fn value_prefixes_match_the_grammar() {
    let mut seen = 0;
    for line in GRAMMAR.lines() {
        // `key:" VALUE` and `key:"  DATE` alike: both take an argument
        // after the colon, so both can carry a space the shell ate.
        //
        // The argument is recognised by SHAPE — a nonterminal starts with a
        // capital — rather than by listing the nonterminal names. Listing
        // them was itself the hand-maintained-parallel-list shape this guard
        // exists to police: renaming `RFC3339` to `DATE` made the scan stop
        // seeing two of the four predicates there were then, and only the
        // floor below — `seen == 4` at the time — caught it.
        let Some((lhs, rhs)) = line.split_once(":\"") else {
            continue;
        };
        if !rhs
            .trim_start()
            .starts_with(|c: char| c.is_ascii_uppercase())
        {
            continue;
        }
        let key = format!("{}:", lhs.rsplit('"').next().unwrap_or_default());
        seen += 1;
        assert!(
            VALUE_PREFIXES.iter().any(|(p, _)| *p == key),
            "`{key}` takes an argument in GRAMMAR but is not in VALUE_PREFIXES, so a                  shell-quoted value would be re-split at its spaces"
        );
    }
    // Without this the guard passes by matching nothing if GRAMMAR is
    // reformatted — the failure mode every text-scanning guard has.
    assert_eq!(seen, 9, "expected nine `key:`-shaped predicates in GRAMMAR");
}

/// The refusal message must offer every token the grammar accepts.
///
/// `TOKEN_SHAPES` was two hand-typed copies of one sentence, and a filter
/// that accepts a token its own error does not list teaches the user the
/// token does not exist — the read-side twin of the drift D30 rules against.
/// Pinned to `VALUE_PREFIXES` rather than to a second list, so the check has
/// nothing of its own to fall out of date.
///
/// The list now has a SECOND consumer outside this crate — `tasqx-cli`'s
/// shell completion builds its filter menu from it — which does not change
/// what this guard checks but does change what it is worth: a prefix missing
/// from the registry is no longer only an error message that under-lists, it
/// is also a Tab press that silently offers nothing for that one predicate.
#[test]
fn token_shapes_name_every_value_prefix() {
    for (p, _) in VALUE_PREFIXES {
        // `+`/`-` spell themselves as `+tag`/`-tag` in prose, since a bare
        // `+` is not something a user types.
        let needle = if p == "+" || p == "-" {
            format!("{p}tag")
        } else {
            p.to_string()
        };
        assert!(
            TOKEN_SHAPES.contains(&needle),
            "`{p}` is an accepted filter prefix but no refusal message offers it: {TOKEN_SHAPES}"
        );
    }
}

/// [`KEYWORDS`] and [`GRAMMAR`] must name the same valueless predicates, in
/// BOTH directions.
///
/// The twin of [`value_prefixes_match_the_grammar`], and it exists for the
/// same reason one level over: `KEYWORDS` is now the menu `tasqx-cli` offers
/// for a bare partial word in a filter position, so a keyword added to the
/// parser and not to the list is a predicate the tool accepts and never
/// teaches, while one listed and not accepted is a Tab press that completes
/// to an error.
///
/// Both directions matter and only one of them is the obvious one. Scanning
/// GRAMMAR for `"@…"` catches the addition; requiring each entry to PARSE
/// catches the removal, which no amount of text scanning can — a keyword
/// deleted from [`predicate`] leaves the grammar block, and this list, and
/// the menu, all still saying it works.
#[test]
fn keywords_match_the_grammar() {
    let mut in_grammar: Vec<String> = Vec::new();
    for line in GRAMMAR.lines() {
        // `"@working"` and `"@blocked"` are the only `"@` shapes; the
        // alternative spellings on the blocked line (`"+blocked"`,
        // `"status:blocked"`) do not start with `@` and are deliberately not
        // in the list — see KEYWORDS for why one concept gets one entry.
        let mut rest = line;
        while let Some(at) = rest.find("\"@") {
            rest = &rest[at + 1..];
            let Some(end) = rest[1..].find('"') else {
                break;
            };
            in_grammar.push(rest[..=end].to_string());
        }
    }
    let keywords: Vec<&str> = KEYWORDS
        .into_iter()
        .chain(CLAIM_KEYWORDS)
        .chain(STALLED_KEYWORDS)
        .collect();
    assert_eq!(
        in_grammar, keywords,
        "GRAMMAR names {in_grammar:?} as valueless predicates and KEYWORDS \
         says {KEYWORDS:?}; one of them moved, and the completion menu reads \
         KEYWORDS"
    );
    for kw in keywords {
        Filter::parse(kw, anchor())
            .unwrap_or_else(|e| panic!("KEYWORDS offers {kw:?} and the parser refuses it: {e}"));
    }
}

/// An operator joins terms and is not one, which is exactly what a consumer
/// offering it in a menu has to know.
///
/// Pinned behaviourally rather than by scanning [`GRAMMAR`], because the
/// operators appear there inside EBNF repetition (`( "or" and_expr )*`) and
/// a scan of that shape would be pinning the formatting. Renaming `or` to
/// something else reddens this in the only way that matters: the spelling
/// the menu offers stops joining two terms.
#[test]
fn operators_join_terms_rather_than_being_ones() {
    for op in OPERATORS {
        Filter::parse(&format!("+api {op} +infra"), anchor()).unwrap_or_else(|e| {
            panic!("OPERATORS offers {op:?} and it does not join two terms: {e}")
        });
        assert!(
            Filter::parse(op, anchor()).is_err(),
            "{op:?} parses as a term on its own, so it is a predicate and \
             does not belong in OPERATORS"
        );
    }
}

/// Every value prefix refuses an empty value, so no token in the grammar
/// parses into a constraint that matches nothing.
///
/// Read out of [`VALUE_PREFIXES`] rather than listed, so a ninth prefix is
/// covered the day it is declared. That is the whole point: `project:` was
/// the one prefix that accepted its empty value, and it stayed that way
/// through several rounds of work on this grammar because nothing compared
/// the arms against each other. It exited 0 and matched nothing —
/// `tasqx list project:` said "No tasks.", `tasqx export project:` wrote a
/// well-formed backup containing none of them — while every sibling exited 2.
///
/// The stubs a shell now offers are exactly these prefixes, which is how it
/// was found and why the guard belongs here rather than in the CLI: the menu
/// made an old silence reachable, it did not create it.
#[test]
fn no_value_prefix_accepts_an_empty_value() {
    let now = crate::clock::now();
    for (prefix, _) in VALUE_PREFIXES {
        assert!(
            Filter::parse(prefix, now).is_err(),
            "`{prefix}` parses with no value, so it is a token that names \
             nothing and matches nothing at exit 0 — the shape every other \
             prefix refuses, and the one a completion menu offers as a stub"
        );
    }
}

/// Every vocabulary in the registry must be reachable, or the CLI's
/// exhaustive match carries an arm for a case that cannot happen while some
/// real prefix quietly shares another arm's answer.
#[test]
fn every_vocabulary_is_named_by_some_prefix() {
    for want in [
        Vocabulary::Tag,
        Vocabulary::Project,
        Vocabulary::Status,
        Vocabulary::Priority,
        Vocabulary::Date,
        Vocabulary::Text,
    ] {
        assert!(
            VALUE_PREFIXES.iter().any(|(_, v)| *v == want),
            "no prefix draws from {want:?}, so a consumer matching on it is \
             writing an unreachable arm"
        );
    }
    // And each prefix really does take the vocabulary it claims: the value
    // is fed back through the parser, which is the only authority on it.
    for (prefix, vocabulary) in VALUE_PREFIXES {
        let sample = match vocabulary {
            Vocabulary::Tag | Vocabulary::Project => "sample",
            Vocabulary::Status => Status::ALL[0].as_str(),
            Vocabulary::Priority => Priority::ALL[0].as_str(),
            Vocabulary::Date => "tomorrow",
            Vocabulary::Text => "sample",
        };
        Filter::parse(&format!("{prefix}{sample}"), anchor()).unwrap_or_else(|e| {
            panic!("`{prefix}` claims {vocabulary:?} and refuses {sample:?}: {e}")
        });
    }
}

/// The grammar's own RHS symbols, minus comments and quoted literals.
///
/// Only ALL-CAPS names are collected. Lowercase productions are the shape of
/// the parser and change when it does; the names that rotted here were the
/// primitives (`WORD`, `CHAR`), which nothing forced anyone to define.
fn referenced_symbols(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("");
        let rhs = line.split_once(":=").map_or(line, |(_, r)| r);
        // Drop `"literal"` runs so a terminal is never mistaken for a symbol.
        let mut outside = String::new();
        let mut in_quote = false;
        for c in rhs.chars() {
            if c == '"' {
                in_quote = !in_quote;
                outside.push(' ');
            } else if !in_quote {
                outside.push(c);
            }
        }
        for word in outside.split(|c: char| !c.is_ascii_alphanumeric()) {
            let is_symbol = word.len() >= 2
                && word.starts_with(|c: char| c.is_ascii_uppercase())
                && word
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
            if is_symbol {
                out.push(word.to_string());
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

fn defined_symbols(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| l.split_once(":=").map(|(lhs, _)| lhs.trim().to_string()))
        .collect()
}

/// A grammar that uses a name it never defines is not a grammar, it is a
/// gesture at one. `WORD` was used in five productions and defined nowhere,
/// for as long as the block has existed, so a reader had to guess whether it
/// admitted a space, a quote, or a parenthesis — the exact question the block
/// is there to answer.
#[test]
fn the_grammar_defines_every_symbol_it_uses() {
    let text = grammar();
    let defined = defined_symbols(text);
    let missing: Vec<String> = referenced_symbols(text)
        .into_iter()
        .filter(|s| !defined.contains(s))
        .collect();
    assert!(
        missing.is_empty(),
        "grammar uses undefined symbol(s) {missing:?}:\n{text}"
    );
}

/// Every predicate that takes a value must *say* it takes a value, because
/// the parser accepts a quoted one for all of them. The block claimed `WORD`
/// for the two tag forms while the prose two paragraphs below advertised
/// `+"needs paint"` — the block and its own surrounding text disagreed, and
/// the code sided with the text.
///
/// The probe value is per-prefix rather than one shared `"two words"`,
/// because `status:` draws from a closed vocabulary and now refuses a value
/// outside it. The quoting is still what is under test — `status:"pending"`
/// only parses if the tokenizer delivered the quoted value whole — and using
/// a valid member keeps this guard about the grammar block instead of
/// accidentally re-testing the status refusal.
#[test]
fn every_value_taking_predicate_is_written_as_taking_a_value() {
    let text = grammar();
    for (prefix, value) in [
        ("+", "two words"),
        ("-", "two words"),
        ("project:", "two words"),
        ("status:", "pending"),
    ] {
        let filter = format!("{prefix}\"{value}\"");
        Filter::parse(&filter, anchor())
            .unwrap_or_else(|e| panic!("the parser accepts {filter:?}, so: {e}"));
        let line = text
            .lines()
            .find(|l| l.contains(&format!("\"{prefix}\"")))
            .unwrap_or_else(|| panic!("no grammar line for the {prefix:?} predicate:\n{text}"));
        assert!(
            line.contains("VALUE"),
            "{prefix:?} takes a quoted value but the grammar says otherwise: {line}"
        );
    }
}
