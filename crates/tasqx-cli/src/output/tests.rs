use std::io::Write;

use crate::output::{emit_via, json_line, json_pretty};

/// A writer whose reader has gone away: every byte is refused `BrokenPipe`.
struct ClosedPipe;

impl Write for ClosedPipe {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A writer with a real fault (disk full, not a departed reader).
struct FaultyPipe;

impl Write for FaultyPipe {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("write fault"))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn emit_via_writes_and_reports_the_reader_present() {
    let mut out = Vec::new();
    let open = emit_via(&mut out, "hello\n").expect("a healthy writer");
    assert!(open, "a successful write means the reader is still there");
    assert_eq!(out, b"hello\n");
}

#[test]
fn emit_via_reports_a_closed_pipe_as_success_without_a_reader() {
    // The contract every call site leans on: `watch | head` losing its
    // reader is a clean end of stream, not an error and never a panic.
    let open = emit_via(&mut ClosedPipe, "frame\n").expect("BrokenPipe is not an error here");
    assert!(!open, "a closed pipe must report the reader gone");
}

#[test]
fn emit_via_passes_a_real_write_fault_through() {
    // Only BrokenPipe is tolerated; a genuine fault must surface so
    // `emit_open` can print the diagnostic and exit 1.
    assert!(emit_via(&mut FaultyPipe, "x").is_err());
}

/// Task #258: nothing but the controls moves, so what has none of them is the
/// bytes serde writes. Its own escapes, and text next to the range, stay.
#[test]
fn json_without_del_or_c1_is_byte_for_byte_what_serde_writes() {
    let text = "\u{0}\u{1b}[31m \n \"q\" \\ ~ \u{a0}\u{e9} \u{202e} \u{1f680}";
    let value = serde_json::json!({ "a": [text, 1, null], text: {} });
    let pretty = serde_json::to_string_pretty(&value).expect("JSON");
    assert_eq!(json_pretty(&value), pretty);
    assert_eq!(json_line(&value), value.to_string());
}

/// A key can hold one too: `report` groups by project name.
#[test]
fn json_escapes_the_controls_in_a_value_and_in_a_key() {
    let value = serde_json::json!({ "k\u{9b}": "\u{7f}\\\u{80}\u{9f}" });
    let line = json_line(&value);
    assert_eq!(line, r#"{"k\u009b":"\u007f\\\u0080\u009f"}"#);
    let back: serde_json::Value = serde_json::from_str(&line).expect("JSON");
    assert_eq!(back, value);
}
