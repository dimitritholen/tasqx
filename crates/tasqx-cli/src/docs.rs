//! `tasqx docs` — the English user guide, as ONE self-contained HTML file.
//!
//! Same idiom as `html.rs` (the `report --html` generator): one document with an
//! inline `<style>`, an inline `<script>`, a system-font stack, and zero external
//! requests — no CDN, no web fonts, no images, no server. Everything the browser
//! needs is in the file, so it opens off a temp path, a USB stick, or an air-gapped
//! box identically. Light/dark via `prefers-color-scheme` over the same CSS custom
//! properties. Every string that could contain markup goes through [`html::esc`] —
//! the one escaper both surfaces share.
//!
//! **Multi-page without a server.** The guide is many pages, each a `<section>`
//! with a stable `id`. The stylesheet shows one at a time with `:target` —
//! the page the hash names, or the one holding the heading it names, or the
//! first page when it names neither — so every page is cross-linkable
//! (`docs.html#filters`) and the back button works, with no script involved:
//! the content is never *hidden behind* the script.
//!
//! **The doc-drift guard lives here, not in prose.** [`VERBS`], [`METHODS`], and
//! [`DOCUMENTED_CLEAR_FIELDS`] are the lists the page renders *from*, and the
//! tests at the bottom of this file assert each one equals the real surface it
//! claims to describe — clap's subcommand table, the core's `core.capabilities`,
//! and `crate::CLEARABLE`. Adding a verb without documenting it fails the
//! build, which is the cheapest honest guard available: the docs cannot
//! silently fall behind the CLI, because the CLI's own table is the assertion.
//!
//! Beyond the *names*, the guards now reach some of the descriptive columns too:
//! each verb's one-line description is rendered from [`crate::docs::cmddoc`] rather
//! than restated here (so `-h` and this guide cannot disagree), and every
//! method's documented **required** parameters are checked against the engine's
//! own "missing required field" complaint. Two honest gaps remain, both named at
//! their tests: *optional* parameter names are unguarded (the engine ignores
//! unknown keys, so there is no failure to observe), and only the seven
//! bare-callable methods have their return shapes checked.
//!
//! Every command and every block of output on this page was executed against the
//! real binary on an isolated store; nothing here is illustrative.
//!
//! **Every page of prose is the repository's own markdown.** `docs/site`,
//! `docs/wiki` and `docs/guides` are `include_str!`d by [`markdown`] and
//! rendered into pages of this same document at generation time, rather than
//! retyped as Rust literals — one artifact, and no second copy of a sentence to
//! drift. What a page needs from the code (the filter grammar, the settings
//! table) it names with a `<!-- generated: NAME -->` comment, and
//! [`generated`] builds it. Only the references — commands, API, MCP,
//! objects — are generated pages.

pub mod ansi_html;
mod api_ref;
mod chrome;
mod cli_ref;
pub mod cmddoc;
pub mod fixtures;
mod generated;
mod grid;
pub(crate) mod manual;
mod markdown;
mod mcp_ref;
mod methods;
mod obj_ref;
pub(crate) mod open;
mod pages;
mod params;
mod parts;
mod style;
mod term;
#[cfg(test)]
mod tests;
mod verbs;

use crate::html::esc;
use chrome::{header, nav, page_markdown};
pub(crate) use markdown::wiki_source;
use pages::PAGES;
pub(crate) use style::screen_page;
use style::{css, SCRIPT};

/// Render the whole guide as one self-contained HTML string.
pub fn generate() -> String {
    // Table ids (`next_table_id`) are unique per call, not globally — reset
    // so two `generate()` calls in one test process don't disagree with
    // themselves.
    grid::reset_table_ids();
    let mut body = String::new();

    body.push_str(&header());
    body.push_str("<div class=\"shell\">");
    body.push_str(&nav());
    body.push_str("<main>");

    // Emitted in PAGES order, which is sidebar order: with no hash in the URL
    // the document is one long page and that order is the only reading order
    // there is.
    for pg in PAGES.iter() {
        if let Some(md) = markdown::PAGES.iter().find(|m| m.id == pg.id) {
            body.push_str(&page_markdown(md));
        } else if let Some(o) = obj_ref::OBJECTS.iter().find(|o| o.id == pg.id) {
            body.push_str(&obj_ref::page(o));
        } else {
            body.push_str(&match pg.id.as_str() {
                "commands" => page_commands(),
                "api" => page_api(),
                "mcp" => page_mcp(),
                other => unreachable!("FIXED_PAGES has no builder for `{other}`"),
            });
        }
    }

    body.push_str("</main></div>");
    body.push_str(&format!(
        "<footer>tasqx {ver} · every command and every block of output on this page was \
         executed against this binary. One file, no external requests.</footer>",
        ver = esc(env!("CARGO_PKG_VERSION")),
    ));

    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>tasqx — user guide</title>\n<style>\n{css}\n</style>\n</head>\n\
         <body>\n{body}\n<script>\n{js}\n</script>\n</body>\n</html>\n",
        css = css(),
        js = SCRIPT,
    )
}

/// The Commands page: the CLI reference, one section per verb.
///
/// The body lives in [`cli_ref`], which derives every section from
/// [`crate::docs::cmddoc::COMMAND_REF`] and clap rather than spelling verbs out here.
/// What was in this function was a hand-picked dozen verbs with hand-typed
/// output beside them, which is two drift surfaces at once: a verb could be
/// missing and a block could describe a screen this build no longer prints.
fn page_commands() -> String {
    cli_ref::page()
}

/// The MCP reference — [`mcp_ref`] builds it: the setup prose, then one
/// section per tool, generated from the server's own roster (#647).
fn page_mcp() -> String {
    mcp_ref::page()
}

/// The JSON API reference — [`api_ref`] builds it: the envelope and error
/// prose, then one section per method with its parameters, its response shape
/// and a real request/response pair (#647).
fn page_api() -> String {
    api_ref::page()
}
