//! A note's text from `$EDITOR`, through a file only this user can open.

/// `$VISUAL`, else `$EDITOR`, else `vi`.
pub(super) fn editor_command() -> String {
    ["VISUAL", "EDITOR"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .find(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "vi".to_string())
}

/// Open `editor` (a command line, split on spaces so `code -w` works) on a temp
/// file holding `initial`; the saved text is the body. An empty or unchanged
/// file aborts.
// ponytail: no quoting in `editor`; an editor path with spaces needs a wrapper script.
pub(super) fn editor_body(editor: &str, initial: &str) -> Result<String, tasqx_core::ApiError> {
    use tasqx_core::ApiError;
    let path = create_note_file(initial)
        .map_err(|e| ApiError::bad_request(format!("cannot create the note file: {e}")))?;
    let mut parts = editor.split_whitespace();
    let status = std::process::Command::new(parts.next().unwrap_or("vi"))
        .args(parts)
        .arg(&path)
        .status();
    let edited = std::fs::read_to_string(&path);
    let _ = std::fs::remove_file(&path);
    let status = status.map_err(|e| ApiError::bad_request(format!("cannot run {editor}: {e}")))?;
    if !status.success() {
        return Err(ApiError::bad_request(format!(
            "{editor} failed ({status}): no note stored"
        )));
    }
    let body =
        edited.map_err(|e| ApiError::bad_request(format!("cannot read the note back: {e}")))?;
    // Editors end a save with a newline the writer did not mean.
    let body = body.trim_end().to_string();
    if body.is_empty() || body == initial.trim_end() {
        return Err(ApiError::bad_request(
            "note empty or unchanged: nothing stored",
        ));
    }
    Ok(body)
}

/// Write `initial` to `path`, which must not exist (`create_new`, 0600 on
/// unix), so a planted file or symlink there is refused, never followed.
pub(crate) fn write_new(path: &std::path::Path, initial: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    opts.open(path)?.write_all(initial.as_bytes())
}

/// A fresh temp file holding `initial`; a taken name is retried with another
/// suffix.
fn create_note_file(initial: &str) -> std::io::Result<std::path::PathBuf> {
    for attempt in 0..100u32 {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let path = std::env::temp_dir().join(format!(
            "tasqx-note-{}-{nanos}-{attempt}.md",
            std::process::id()
        ));
        match write_new(&path, initial) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            r => return r.map(|()| path),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

#[cfg(all(test, unix))]
mod tests;
