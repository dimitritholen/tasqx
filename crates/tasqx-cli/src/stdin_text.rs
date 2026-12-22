//! What a verb reads as one document, from stdin or from a file.

use std::io::{Read, Result};

/// All of stdin as text, by [`read_document`].
pub(crate) fn read_all() -> Result<String> {
    read_document(std::io::stdin())
}

/// All of the file at `path` as text, by [`read_document`].
pub(crate) fn read_file(path: &str) -> Result<String> {
    read_document(std::fs::File::open(path)?)
}

/// All of `source` as text, without the one UTF-8 byte order mark it may start
/// with. Windows PowerShell 5.1 sends that mark ahead of what it pipes when the
/// console's code page is 65001, and writes it with `Out-File -Encoding utf8`:
/// it is about the encoding, not in the text.
fn read_document(mut source: impl Read) -> Result<String> {
    let mut text = String::new();
    source.read_to_string(&mut text)?;
    if text.starts_with('\u{FEFF}') {
        text.remove(0);
    }
    Ok(text)
}
