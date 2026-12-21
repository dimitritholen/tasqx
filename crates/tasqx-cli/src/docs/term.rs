//! Terminal blocks: a command, what it printed, and the captured screens.

use super::ansi_html;
use super::fixtures;
use crate::html::esc;

#[cfg(test)]
mod tests;

/// A command and its typed output, both plain text. No output, no second half.
pub(super) fn snippet(cmd: &str, output: &str) -> String {
    let out = if output.is_empty() {
        String::new()
    } else {
        out_block(&esc(output))
    };
    block(cmd, &out)
}

/// A command and the screen captured under `name`.
pub(super) fn term_screen(cmd: &str, name: &str) -> String {
    block(cmd, &out_block(&captured(name)))
}

/// The screen captured under `name`, with no command above it.
pub(super) fn term_screen_bare(name: &str) -> String {
    format!("<div class=\"term\">{}</div>", out_block(&captured(name)))
}

/// A command and an answer that is already markup.
pub(super) fn block(cmd: &str, out: &str) -> String {
    let lines: Vec<String> = cmd
        .lines()
        .map(|l| format!("<span class=\"ln\">{}</span>", unbroken(l)))
        .collect();
    format!(
        "<div class=\"term\"><div class=\"cmdrow\"><pre class=\"cmd\"><code>{}</code></pre></div>{out}</div>",
        lines.join("\n")
    )
}

/// A command as markup, with its options kept whole: a browser may break a line
/// after any hyphen, and `--` at the end of one line reads as an option. A
/// `[--due d]` of a synopsis is one option too, spaces and all.
pub(super) fn unbroken(command: &str) -> String {
    let mut pieces: Vec<String> = Vec::new();
    let mut open = false;
    for word in command.split(' ') {
        match pieces.last_mut() {
            Some(group) if open => group.push_str(&format!(" {word}")),
            _ => pieces.push(word.to_string()),
        }
        let group = pieces.last().expect("a word was just put in");
        open = group.starts_with('[') && !group.contains(']');
    }
    let whole = |s: &str| s.contains(['-', ' ']) && s.len() <= LONGEST_WHOLE;
    pieces
        .iter()
        .map(|s| match whole(s) {
            true => format!("<span class=\"nb\">{}</span>", esc(s)),
            false => esc(s),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The longest piece of a command that a phone has room for on one line.
const LONGEST_WHOLE: usize = 32;

/// What a command printed, as markup. A long sentence or a line of JSON wraps
/// where there is no room for it, and the text a reader copies stays one line.
pub(super) fn out_block(html: &str) -> String {
    let class = match (is_table(&plain(html), PHONE), html.starts_with('{')) {
        (true, _) => "out",
        (false, true) => "out json line",
        (false, false) => "out line",
    };
    format!("<pre class=\"{class}\"><code>{html}</code></pre>")
}

/// The columns a phone has room for.
const PHONE: usize = 46;

/// Whether `text` has rows wider than `columns` that wrapping would take apart:
/// more than one, each with a gap between its cells.
fn is_table(text: &str, columns: usize) -> bool {
    let rows = text.lines().map(str::trim).filter(|l| l.contains("  "));
    rows.filter(|l| l.chars().count() > columns).count() > 1
}

/// A captured screen as markup. A screen with a `-slim` twin carries both: the
/// page shows the wide one, and a phone the one captured at a phone's width.
///
/// # Panics
/// When nothing was captured under `name`.
pub(super) fn captured(name: &str) -> String {
    let wide = fixtures::screen(name).unwrap_or_else(|| {
        panic!(
            "no captured screen named {name:?}; add a row to \
             crates/tasqx-cli/docs-fixtures/manifest.tsv and re-run \
             scripts/docs-capture.sh"
        )
    });
    match fixtures::screen(&format!("{name}-slim")) {
        Some(slim) => format!(
            "{}{}",
            at_width("wide", wide, 74),
            at_width("slim", slim, PHONE)
        ),
        None => ansi_html::render(wide),
    }
}

/// One capture. A terminal wraps a sentence longer than its width, so the page
/// does too; the rows of a table would come apart, so a table scrolls.
fn at_width(class: &str, screen: &str, columns: usize) -> String {
    let html = ansi_html::render(screen);
    let text = plain(&html);
    if is_table(&text, columns) {
        return format!("<span class=\"{class}\">{html}</span>");
    }
    let width = |l: &str| l.trim_end().chars().count();
    let longest = text.lines().map(width).max().unwrap_or(0);
    let longest = longest.min(columns);
    format!("<span class=\"{class} wrap\" style=\"--w:{longest}ch\">{html}</span>")
}

/// The text of rendered markup, without its tags.
fn plain(html: &str) -> String {
    html.split('<')
        .map(|piece| piece.split_once('>').map_or(piece, |(_, text)| text))
        .collect()
}

/// `core.capabilities` as the API answers it, with a store and a default
/// project that belong to nobody's machine.
pub(super) fn capabilities_snippet() -> String {
    let mut caps = tasqx_core::capabilities();
    caps["default_project"] = serde_json::Value::String("work.tasqx".into());
    caps["store"] = serde_json::Value::String("~/.local/share/tasqx/tasks.db".into());
    caps["store_id"] = serde_json::Value::String("019f5a10-0000-7000-8000-000000000001".into());
    serde_json::to_string(&serde_json::json!({
        "tasqx": "1",
        "id": "c1",
        "ok": true,
        "result": caps,
    }))
    .expect("a serde_json::Value always serialises")
}
