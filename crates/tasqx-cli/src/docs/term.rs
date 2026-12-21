//! Terminal blocks: a command, what it printed, and the captured screens.

use crate::html::esc;

#[cfg(test)]
mod tests;

/// A command + its real output. Both are **escaped** — they are verbatim terminal
/// text, and an unescaped `<` in a snippet would be markup rather than a character.
pub(super) fn snippet(cmd: &str, output: &str) -> String {
    let out = if output.is_empty() {
        String::new()
    } else {
        format!("<pre class=\"out\"><code>{}</code></pre>", esc(output))
    };
    format!(
        "<div class=\"snip\">\
           <div class=\"snip-h\"><span class=\"dollar\">$</span><button class=\"copy\" type=\"button\">Copy</button></div>\
           <pre class=\"cmd\"><code>{}</code></pre>{out}\
         </div>",
        esc(cmd),
    )
}

/// The `core.capabilities` handshake, as this build would really answer it.
///
/// Derived from [`tasqx_core::capabilities`] instead of pasted, and the reason
/// is a bug this page shipped: when `tag.remove` was added (D52) the pasted copy
/// stayed at twenty-nine methods with no `tag.remove` in either `methods` or
/// `params`. Nothing went red — [`documented_methods_match_core_capabilities`]
/// compares the [`METHODS`] *table* to the real report and never looks at this
/// string. So the one section headed "do not guess what a build supports — ask
/// it" was itself guessing, and an API author reading it would have written a
/// client that never calls `tag.remove`. A literal that no test can falsify has
/// to stop being a literal; nothing short of deriving it can rot again.
///
/// `default_project` is the single substituted value. The real answer depends on
/// whichever store the reader happens to have open, and the rest of the page is
/// written against an example store whose default project is `work.tasqx` — so
/// printing this machine's answer would be less true, not more.
pub(super) fn capabilities_snippet() -> String {
    let mut caps = tasqx_core::capabilities();
    caps["default_project"] = serde_json::Value::String("work.tasqx".into());
    // D74: like `default_project`, `store` belongs to the reader's machine —
    // the page shows a plausible one rather than this build's.
    caps["store"] = serde_json::Value::String("~/.local/share/tasqx/tasks.db".into());
    serde_json::to_string(&serde_json::json!({
        "tasqx": "1",
        "id": "c1",
        "ok": true,
        "result": caps,
    }))
    .expect("a serde_json::Value always serialises")
}

/// A terminal block: the palette of a terminal, and a copy button.
///
/// [`snippet`] is the shape for *a command and the output it really produced*.
/// This is the shape for terminal text that is not that pair — the invocation
/// on its own in a code column, next to the prose describing it. `html_inner`
/// is trusted markup; callers pass [`esc`]aped terminal text.
pub(super) fn term_block(html_inner: &str) -> String {
    // The button rides in a strip above the text, the same shape [`snippet`]
    // uses, rather than floating over the first line: a long line scrolling
    // under a translucent button is unreadable exactly where it matters.
    format!(
        "<div class=\"termbox\"><div class=\"snip-h\">\
           <button class=\"copy\" type=\"button\">Copy</button></div>\
         <pre class=\"term\"><code>{html_inner}</code></pre></div>"
    )
}

/// A captured screen, placed: the command that produced it, then the real
/// output — a fixture from `crates/tasqx-cli/docs-fixtures` rendered by
/// [`crate::docs::ansi_html::render`], which is text and not a picture (D149).
///
/// ONE call, because #646 and #647 place one of these per verb and per method
/// and the wrapper is not decoration. `pre.term` sets a colour and a padding
/// and no background: a rendered screen dropped into the page bare would sit on
/// the CARD background, which is white in light mode, where `--term-fg`'s pale
/// grey is unreadable. The container is what carries `background:
/// var(--term-bg)` — dark in BOTH themes — the border, the rounded corners and
/// the block's own horizontal scroll, and `.snip` is the one that also has a
/// place to put the command line, so the table underneath can never be read as
/// the output of whatever command happened to be quoted above it.
///
/// Panics when `name` is not a captured screen, which is a build-time mistake:
/// the manifest, the directory and the embedded list are already held equal by
/// a test in [`crate::docs::fixtures`], so a name that misses is a typo here.
pub(super) fn term_screen(cmd: &str, name: &str) -> String {
    format!(
        "<div class=\"snip\"><div class=\"snip-h\"><span class=\"dollar\">$</span></div>\
           <pre class=\"cmd\"><code>{}</code></pre>{}</div>",
        esc(cmd),
        captured(name),
    )
}

/// [`term_screen`] with no command above it: a screen whose page prose has
/// already said what produced it.
pub(super) fn term_screen_bare(name: &str) -> String {
    format!("<div class=\"snip\">{}</div>", captured(name))
}

pub(super) fn captured(name: &str) -> String {
    let screen = crate::docs::fixtures::screen(name).unwrap_or_else(|| {
        panic!(
            "no captured screen named {name:?}; add a row to \
             crates/tasqx-cli/docs-fixtures/manifest.tsv and re-run \
             scripts/docs-capture.sh"
        )
    });
    crate::docs::ansi_html::render(screen)
}
