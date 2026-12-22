//! Values in from JSON, and text out to markup.

use serde_json::Value;
/// The ONE duration reader — `tasqx_core::datetime::duration_secs`, the same one
/// `report` and urgency roll-ups use. The report used to carry its own copy,
/// which drifted (it silently ignored years/months) and did unchecked i64
/// multiplies, so `report --html` over a store holding a huge estimate exited
/// 101 while the core reader was being hardened separately. One reader, one
/// overflow rule, no second copy to forget.
use tasqx_core::datetime::duration_secs;
use tasqx_core::engine::turns_text;
use tasqx_core::markdown::dur_compact;

pub(super) fn array_at<'a>(payload: &'a Value, key: &str) -> &'a [Value] {
    payload
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// HTML-escape text so titles/tags can never inject markup (also keeps the file
/// well-formed as a single document).
///
/// `pub(crate)` because `docs.rs` renders the same kind of document and must
/// escape by the same rule — one escaper, one place, so the two surfaces can
/// never drift into two different notions of "safe".
pub(crate) fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        // Drop terminal control bytes before escaping markup. `report --html`
        // defaults to stdout, so this text lands in the same terminal
        // `render::san` protects — escaping `<` while passing `ESC ]0;` through
        // would leave the two output paths holding different standards. Tab and
        // newline are legitimate document whitespace and stay. A mark that turns
        // the direction of text goes for the same reason it does there.
        if (c.is_control() && c != '\t' && c != '\n') || turns_text(c) {
            continue;
        }
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

pub(super) fn parse_ts(s: &str) -> Option<jiff::Timestamp> {
    s.parse().ok()
}

/// ISO-8601 duration → `19h30` by `dur_compact` (or `—` for zero).
///
/// `pub(crate)` so `render::report` (#234 item 11) can print the same human
/// duration the HTML report and the dashboard already use, instead of the
/// machine `PT5H53S` form the terminal used to be alone in showing — `PT5H53S`
/// is five hours and fifty-three SECONDS and reads at a glance as five hours
/// fifty-three minutes, an 87x error in a column a freelancer invoices from.
pub(crate) fn humanize_iso(iso: &str) -> String {
    let secs = duration_secs(iso).unwrap_or(0);
    if secs <= 0 {
        return "—".to_string();
    }
    dur_compact(secs)
}
