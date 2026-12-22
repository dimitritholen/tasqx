//! What a verb reads from stdin as one document.

use std::io::{Read, Result};

/// All of stdin as text, without the one UTF-8 byte order mark it may start
/// with. Windows PowerShell 5.1 sends that mark ahead of what it pipes when the
/// console's code page is 65001: it is about the encoding, not in the text.
pub(crate) fn read_all() -> Result<String> {
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text)?;
    if text.starts_with('\u{FEFF}') {
        text.remove(0);
    }
    Ok(text)
}
