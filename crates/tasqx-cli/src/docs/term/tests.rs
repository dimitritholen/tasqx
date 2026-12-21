use super::*;
use crate::docs::generate;
use crate::docs::style::css;

/// The feature-detection snippet on the API page, against the envelope the
/// binary really emits for that exact request.
///
/// [`capabilities_snippet`] derives its body, so a new method reaches the
/// page for free — but derivation cannot notice the *envelope* drifting
/// around it. Rename `ok`, drop `tasqx`, nest `result` one level deeper, and
/// the snippet would go on rendering a shape no build has emitted since.
/// This pushes the request through `handle_envelope` — the same function
/// `tasqx api` calls — and compares the bytes, so the module's claim that
/// every block of output here was executed against the real binary holds for
/// this block by construction rather than by anyone's diligence.
///
/// The method-name assertion is the D52 regression itself: the pasted copy
/// this replaced was missing `tag.remove` from both `methods` and `params`,
/// and every other guard on this page stayed green through it.
#[test]
fn the_capabilities_snippet_is_the_envelope_the_api_really_emits() {
    let e = tasqx_core::Engine::open_in_memory().expect("in-memory store");
    let mut real = tasqx_core::handle_envelope(
        &e,
        r#"{"tasqx":"1","id":"c1","method":"core.capabilities"}"#,
    );
    // The two values the page substitutes: they belong to the reader's
    // machine, not to this test's empty in-memory one (which has no store
    // path at all — the very field D74 added).
    real["result"]["default_project"] = serde_json::Value::String("work.tasqx".into());
    real["result"]["store"] = serde_json::Value::String("~/.local/share/tasqx/tasks.db".into());
    let shown = capabilities_snippet();
    assert_eq!(
        serde_json::to_string(&real).expect("a Value serialises"),
        shown,
        "the API page's core.capabilities snippet is not what `tasqx api` answers"
    );

    for m in tasqx_core::capabilities()["methods"]
        .as_array()
        .expect("capabilities.methods is an array")
    {
        let m = m.as_str().expect("a method name is a string");
        assert!(
            shown.contains(&format!("\"{m}\"")),
            "method `{m}` is missing from the page's core.capabilities handshake — a client \
             author reading it would conclude this build cannot do it"
        );
    }

    assert!(
        generate().contains(&esc(&shown)),
        "the derived capabilities snippet never reaches the rendered page"
    );
}

/// The guide is escaped by the same rule as the report: a `<` in terminal
/// output is a character, never markup.
#[test]
fn snippet_output_is_escaped() {
    let snip = snippet("tasqx list \"a<b\"", "<script>alert(1)</script> & done");
    assert!(
        !snip.contains("<script>"),
        "raw markup survived into a snippet"
    );
    assert!(snip.contains("&lt;script&gt;"));
    assert!(snip.contains("&amp; done"));
    assert!(snip.contains("a&lt;b"));
}

/// A terminal block is copyable, and its text is escaped by its caller —
/// this asserts the wrapper the copy handler looks for.
#[test]
fn term_block_is_a_copyable_terminal() {
    let html = term_block(&esc("tasqx api < req.json"));
    assert!(html.contains("<div class=\"termbox\">"));
    assert!(html.contains("<button class=\"copy\" type=\"button\">Copy</button>"));
    assert!(html.contains("<pre class=\"term\">"));
    assert!(html.contains("api &lt; req.json"), "{html}");
}

/// The wrapper is the whole point: a bare `<pre class="term">` has no
/// background of its own, so in LIGHT mode the screen would be drawn in
/// `--term-fg` (a pale grey) on the page's white card. The container that
/// carries `--term-bg` is what makes the block a terminal in both themes,
/// and the command line above it is what keeps the screen from being read
/// as the output of a neighbouring snippet.
#[test]
fn a_captured_screen_is_placed_in_a_terminal_container_with_its_command() {
    let html = term_screen("tasqx list", "list");
    assert!(html.starts_with("<div class=\"snip\">"), "{}", &html[..80]);
    assert!(html.contains("<pre class=\"cmd\"><code>tasqx list</code></pre>"));
    assert!(html.contains("<pre class=\"term\">"));
    // Real captured output, rendered as styled text rather than escaped raw
    // ANSI: a span with a colour, and no escape byte anywhere.
    assert!(
        html.contains("<span style=\"color:"),
        "no styled run in {name}",
        name = "list"
    );
    assert!(!html.contains('\u{1b}'));
    // The CSS this markup depends on is in the same file; if `.snip` ever
    // stops carrying the terminal background, this is the pair to fix.
    assert!(css().contains(".snip { margin"));
    assert!(css().contains("background: var(--term-bg)"));
}

/// One copy handler, both block shapes, and a fallback for the browsers
/// (and file:// contexts) where the async clipboard is unavailable.
#[test]
fn copy_buttons_cover_snippets_and_terminal_blocks() {
    let doc = generate();
    assert!(
        doc.contains("closest('.snip, .termbox')"),
        "the copy handler knows only one kind of block"
    );
    assert!(doc.contains("navigator.clipboard"), "no clipboard path");
    assert!(
        doc.contains("createElement('textarea')"),
        "no fallback where the clipboard API is missing"
    );
    assert!(doc.contains("'Copied'"), "no copied state");
}
