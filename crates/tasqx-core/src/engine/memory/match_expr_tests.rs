//! Which words of a query a search uses.

use super::match_expr::{content_words, is_content};

fn has_content_word(query: &str) -> bool {
    content_words(query).any(|(_, bare)| is_content(&bare))
}

#[test]
fn a_content_word_has_three_letters_and_is_not_a_stopword() {
    for q in [
        "D41", "#607", "v2.3.1", "the and", "a to", "D41 #607", "SQ1",
    ] {
        assert!(!has_content_word(q), "{q}");
    }
    for q in ["SSO", "sign-in", "the release", "D41 rules", "\"ledger\""] {
        assert!(has_content_word(q), "{q}");
    }
}
