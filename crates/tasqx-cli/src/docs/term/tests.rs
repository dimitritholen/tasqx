use super::*;
use crate::docs::tests::{doc, page};

/// The answer on the page is the one the program gives. Only the two values
/// that belong to the reader's machine are replaced.
#[test]
fn the_capabilities_are_the_ones_the_api_answers() {
    let engine = tasqx_core::Engine::open_in_memory().expect("in-memory store");
    let request = r#"{"tasqx":"1","id":"c1","method":"core.capabilities"}"#;
    let mut real = tasqx_core::handle_envelope(&engine, request);
    real["result"]["default_project"] = "work.tasqx".into();
    real["result"]["store"] = "~/.local/share/tasqx/tasks.db".into();
    real["result"]["store_id"] = "019f5a10-0000-7000-8000-000000000001".into();
    let shown = capabilities_snippet();
    assert_eq!(real.to_string(), shown);
    assert!(page("api").contains(&esc(&shown)));
}

#[test]
fn a_command_and_its_output_are_escaped() {
    let html = snippet("tasqx list \"a<b\"", "<script>x</script> & done");
    assert!(html.contains("a&lt;b"));
    assert!(html.contains("&lt;script&gt;x&lt;/script&gt; &amp; done"));
    assert!(!html.contains("<script>"));
}

#[test]
fn a_command_without_output_has_no_empty_half() {
    assert!(!snippet("tasqx next", "").contains("class=\"out"));
}

/// A browser may break a line after a hyphen, and `--` alone at the end of a
/// line is an option of its own.
#[test]
fn an_option_is_never_cut_in_two() {
    let html = unbroken("tasqx add <title> [--due d] --triage");
    let want = "tasqx add &lt;title&gt; <span class=\"nb\">[--due d]</span> \
                <span class=\"nb\">--triage</span>";
    assert_eq!(html, want);
}

/// A phone gets the screen captured at a phone's width, and the page the other.
#[test]
fn a_screen_with_a_narrow_capture_shows_both() {
    let html = captured("list");
    assert_eq!(html.matches("<span class=\"wide").count(), 1);
    assert_eq!(html.matches("<span class=\"slim").count(), 1);
    assert!(html.contains("Renew the TLS certi"));
    assert!(!html.contains('\u{1b}'), "an escape code is left");
}

/// A row of a table cannot wrap, a sentence can: `done` ends in one.
#[test]
fn a_sentence_wraps_and_a_table_does_not() {
    let sentence = format!("a  b\n{}", "word ".repeat(30));
    assert!(at_width("wide", &sentence, 74).contains("wide wrap"));
    let row = format!("{}  x\n", "y".repeat(80));
    assert!(!at_width("wide", &row.repeat(3), 74).contains("wrap"));
}

#[test]
fn an_answer_wraps_and_rows_of_cells_do_not() {
    assert!(out_block("{&quot;a&quot;:1}").contains("class=\"out json line\""));
    let error = format!("error [bad_request]: {}", "word ".repeat(20));
    assert!(out_block(&error).contains("class=\"out line\""));
    let row = format!("{}  x\n", "y".repeat(50));
    assert!(out_block(&row).contains("class=\"out line\""), "one row");
    assert!(out_block(&row.repeat(2)).contains("class=\"out\""));
}

#[test]
#[should_panic(expected = "no captured screen named")]
fn a_screen_nobody_captured_stops_the_build() {
    captured("no-such-screen");
}

/// Every gauge drawn beside a score is the one the program draws for it.
#[test]
fn every_gauge_in_a_screen_matches_the_renderer() {
    let wrong = crate::render::gauges_disagreeing(doc());
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// D345: a command is copied whole, so it scrolls sideways where it is too
/// long and never wraps; the Scoop line broke inside its URL on a phone
/// (`scoop-` / `tasqx`) and read as two words.
#[test]
fn a_long_command_scrolls_and_never_wraps() {
    let css = include_str!("../style/terminal.css");
    let rule = |sel: &str| {
        let at = css.find(&format!("{sel} {{")).expect(sel);
        css[at..].split('}').next().unwrap_or_default().to_string()
    };
    let cmd = rule(".term .cmd");
    assert!(cmd.contains("white-space: pre;"), "{cmd}");
    assert!(cmd.contains("overflow-x: auto;"), "{cmd}");
    assert!(!cmd.contains("overflow-wrap"), "{cmd}");
    // A phone's rule for a whole option must not wrap one inside the command.
    assert!(
        rule(".term .cmd .nb").contains("white-space: inherit;"),
        "{css}"
    );
}
