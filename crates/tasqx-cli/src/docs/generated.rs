//! Generated blocks: what a markdown page cannot hold as text.

use super::api_ref;
use super::grid::table_with_id;
use super::parts::{p, pre_plain};

#[cfg(test)]
mod tests;

/// The block a `<!-- generated: NAME -->` comment in a markdown page stands
/// for, or `None` for a name nobody builds (the page's renderer panics).
///
/// Each is rendered from the code it documents, so it cannot be transcribed
/// into the page and go stale there: the filter grammar is the parser's own
/// const (the transcription that used to live on the page still said a tag
/// took a bare `WORD` after quoted tags shipped), the settings table is
/// `config::SETTINGS` (a new setting appears the moment it is registered),
/// and the import keys are `IMPORT_TASK_KEYS` (D15's rule).
pub(super) fn generated(name: &str) -> Option<String> {
    Some(match name {
        "architecture" => ARCH_SVG.to_string(),
        "filter-grammar" => pre_plain(tasqx_core::filter::GRAMMAR),
        "import-task-keys" => p(&tasqx_core::engine::IMPORT_TASK_KEYS
            .iter()
            .map(|k| format!("<code>{k}</code>"))
            .collect::<Vec<_>>()
            .join(", ")),
        "settings" => {
            let rows: Vec<Vec<String>> = crate::config::SETTINGS
                .iter()
                .map(|st| {
                    vec![
                        format!("<code>{}</code>", st.key),
                        match st.home {
                            crate::config::Home::Toml => "<code>config.toml</code>".to_string(),
                            crate::config::Home::Store => "the store".to_string(),
                        },
                        if st.default.is_empty() {
                            "—".to_string()
                        } else {
                            format!("<code>{}</code>", st.default)
                        },
                        api_ref::describe(st.summary),
                    ]
                })
                .collect();
            // A fixed table id: markdown pages are rendered once per process,
            // outside any one `generate` call's `tbl-<n>` count.
            table_with_id(
                "settings",
                &["Setting", "Home", "Default", "What it does"],
                &rows,
            )
        }
        _ => return None,
    })
}

/// The Overview page's "How the pieces fit" picture, drawn as inline SVG so it
/// scales with the column and takes its colours from the theme variables: no
/// asset file, and the light/dark switch repaints it like any other element.
pub(super) const ARCH_SVG: &str = r##"<figure class="arch"><figcaption class="scrollhint">Scroll sideways for the whole picture →</figcaption><svg viewBox="0 0 820 244" role="img" aria-labelledby="arch-t arch-d">
<title id="arch-t">How the pieces fit</title>
<desc id="arch-d">The tasqx CLI, the report, plugins and the MCP server each send one JSON envelope over stdio; a TUI or GUI talks to the daemon over a socket or named pipe. Both paths reach the same dispatch layer, which calls storage, which writes SQLite (tasks.db plus its WAL) and the append-only events log.</desc>
<g class="wire">
<path d="M110,31 C130,31 130,94 150,94"/><path d="M110,73 C130,73 130,94 150,94"/>
<path d="M110,115 C130,115 130,94 150,94"/><path d="M110,157 C130,157 130,94 150,94"/>
<path d="M110,217 H150"/><path d="M320,94 H370"/><path d="M320,217 H375"/>
<path d="M420,200 V114"/><path d="M470,94 H510"/><path d="M610,94 H650"/>
<path d="M560,114 V202 H650"/>
</g>
<g class="head">
<path d="M142,90 L150,94 L142,98 z"/><path d="M142,213 L150,217 L142,221 z"/><path d="M362,90 L370,94 L362,98 z"/>
<path d="M367,213 L375,217 L367,221 z"/><path d="M416,122 L420,114 L424,122 z"/><path d="M502,90 L510,94 L502,98 z"/>
<path d="M642,90 L650,94 L642,98 z"/><path d="M642,198 L650,202 L642,206 z"/>
</g>
<g class="box">
<rect x="0" y="14" width="110" height="34" rx="7"/><rect x="0" y="56" width="110" height="34" rx="7"/>
<rect x="0" y="98" width="110" height="34" rx="7"/><rect x="0" y="140" width="110" height="34" rx="7"/>
<rect x="0" y="200" width="110" height="34" rx="7"/>
<rect x="150" y="74" width="170" height="40" rx="7"/><rect x="150" y="200" width="170" height="34" rx="7"/>
<rect x="375" y="200" width="90" height="34" rx="7"/><rect x="510" y="74" width="100" height="40" rx="7"/>
<rect x="650" y="60" width="170" height="68" rx="7"/><rect x="650" y="176" width="170" height="52" rx="7"/>
<rect class="hub" x="370" y="74" width="100" height="40" rx="7"/>
</g>
<g class="label">
<text x="55" y="36">tasqx CLI</text><text x="55" y="78">report</text><text x="55" y="120">plugins</text>
<text x="55" y="162">MCP</text><text x="55" y="222">TUI / GUI</text>
<text x="235" y="91">stdio</text><text class="sub" x="235" y="106">one JSON envelope</text>
<text x="235" y="222">socket / named pipe</text><text x="420" y="222">daemon</text>
<text class="hub" x="420" y="99">dispatch</text><text x="560" y="99">storage</text>
<text x="735" y="90">SQLite</text><text class="sub" x="735" y="108">tasks.db + WAL</text>
<text x="735" y="199">events</text><text class="sub" x="735" y="216">append-only log</text>
</g>
</svg></figure>"##;
