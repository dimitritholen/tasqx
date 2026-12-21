use std::io::Write;

use crate::output::emit_via;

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
