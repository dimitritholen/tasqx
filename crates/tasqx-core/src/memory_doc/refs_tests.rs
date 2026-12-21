//! Which spans of a doc are taken for a cited path or symbol.

use super::refs::{extract_refs, CodeRef};

fn r(path: &str, symbol: Option<&str>, anchored: bool) -> CodeRef {
    CodeRef {
        path: path.into(),
        symbol: symbol.map(Into::into),
        anchored,
    }
}

/// `(source, body, expected repo, expected refs)`.
type Case<'a> = (Option<&'a str>, &'a str, Option<&'a str>, Vec<CodeRef>);

/// D235: one table over every span shape the extractor reads or refuses.
#[test]
fn extract_refs_reads_source_and_backticked_paths() {
    let branches: String = (0..20).map(|i| format!("`origin/b{i}` ")).collect();
    let after_branches = format!("{branches}`src/real.rs`");
    let cases: &[Case] = &[
        // D203 source: the repo segment is stripped and remembered.
        (
            Some("tasqx/docs/a.md"),
            "",
            Some("tasqx"),
            vec![r("docs/a.md", None, true)],
        ),
        // A fragment is cut; a key with no extension is a path too.
        (
            Some("klustaken/src/reminders.js#shape"),
            "",
            Some("klustaken"),
            vec![r("src/reminders.js", None, true)],
        ),
        (
            Some("tasqx/Dockerfile"),
            "",
            Some("tasqx"),
            vec![r("Dockerfile", None, true)],
        ),
        (
            Some("hubq/ORC-01/intake"),
            "",
            Some("hubq"),
            vec![r("ORC-01/intake", None, true)],
        ),
        // Not a D203 key: no repo, no ref.
        (Some("task:#12"), "", None, vec![]),
        (Some("SPEC.md (#2277)"), "", None, vec![]),
        (Some("/abs/path/x.md"), "", None, vec![]),
        // Body: path, path:line, path::symbol, half path-like spans.
        (
            None,
            "see `crates/a/src/b.rs`, `crates/a/src/c.rs:42` and \
             `crates/a/src/d.rs::Engine::open()`",
            None,
            vec![
                r("crates/a/src/b.rs", None, false),
                r("crates/a/src/c.rs", None, false),
                r("crates/a/src/d.rs", Some("Engine::open"), false),
            ],
        ),
        (
            None,
            "`origin/main`, `memory.rs`, `docs/wiki/`",
            None,
            vec![
                r("origin/main", None, false),
                r("memory.rs", None, false),
                r("docs/wiki", None, false),
            ],
        ),
        // Refused: no path shape, a URL, a placeholder, an escape, an
        // elision, a rust path, whitespace, an absolute or home path, a
        // fenced block.
        (
            None,
            "`foo` `https://x.y/z.md` `task/<id>` `../x.rs` `crates/.../engine.rs` \
             `a/.../b` `.../x.rs` `crates/…/x.rs` `crate::memory_doc::read_doc` \
             `a b.rs` `/etc/x.rs` `~/.claude/x.md`\n```\n`in/fence.rs`\n```\n`after/fence.rs`",
            None,
            vec![r("after/fence.rs", None, false)],
        ),
        // CommonMark fences: a ```` block holds a ``` line, a ``` block
        // holds a ~~~ line, and neither closes it.
        (
            None,
            "````\n```\n`in/a.rs`\n```\n`in/b.rs`\n````\n`out/a.rs`\n\
             ```\n~~~\n`in/c.rs`\n~~~\n```\n`out/b.rs`\n```x```\n`out/c.rs`",
            None,
            vec![
                r("out/a.rs", None, false),
                r("out/b.rs", None, false),
                r("out/c.rs", None, false),
            ],
        ),
        // `path:line:col` strips both numbers; a third colon part, or a
        // non-numeric one, is no path.
        (
            None,
            "`src/a.rs:12:4` `src/b.rs:1:2:3` `src/c.rs:x`",
            None,
            vec![r("src/a.rs", None, false)],
        ),
        // A fence line indented four columns is code, not a fence: it
        // opens nothing, so the span after it is read.
        (
            None,
            "    ```\n`after/indented.rs`\n\t~~~\n`after/tab.rs`",
            None,
            vec![
                r("after/indented.rs", None, false),
                r("after/tab.rs", None, false),
            ],
        ),
        // A root-level source file is a ref too.
        (
            Some("tasqx/DESIGN.md"),
            "",
            Some("tasqx"),
            vec![r("DESIGN.md", None, true)],
        ),
        // CommonMark code spans: a double-backtick span closes on the next
        // double run, so the backticked name inside it is not a path; an
        // unmatched run is literal and does not swallow the next span.
        (
            None,
            "``crates/x.rs`` and `` `y/z.rs` `` then a `` b `c/d.rs` e",
            None,
            vec![r("crates/x.rs", None, false), r("c/d.rs", None, false)],
        ),
        // Duplicates fold.
        (
            Some("r/a/b.rs"),
            "`a/b.rs` `a/b.rs:3`",
            Some("r"),
            vec![r("a/b.rs", None, true)],
        ),
    ];
    for (source, body, repo, refs) in cases {
        let got = extract_refs(*source, body);
        assert_eq!(got.repo.as_deref(), *repo, "repo of {source:?} / {body:?}");
        assert_eq!(&got.refs, refs, "refs of {source:?} / {body:?}");
    }
    // No cap at extraction: twenty branch names cannot crowd out a path.
    let got = extract_refs(None, &after_branches);
    assert_eq!(got.refs.last(), Some(&r("src/real.rs", None, false)));
}
