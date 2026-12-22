//! One file as a doc: its title, its body, and the time it was written.

use std::path::Path;

use crate::ApiError;

/// Read `path` into `(title, body)`. Pure I/O — no store access.
///
/// A UTF-8 BOM would defeat the `# ` heading match below AND end up in the
/// stored body and the index; strip it once, here.
///
/// #228.4: YAML frontmatter was indexed and shown as document body — every
/// file in a `~/.claude/.../memory/` directory (the corpus this importer's
/// own `--help` example points at, `docs/adr`, is the same idiom) opens with
/// one, and `originSessionId`/`modified`/`type` then dominated search
/// snippets over the prose that answers the query. Cut before the
/// title/heading scan below, so a frontmatter `title:` does not race the
/// body's own `# ` heading. `frontmatter::block` is the one fence-finder
/// (task #12/D135) — shared with the memory browser's own renderer and
/// `render::doc_summary` instead of each reading `---\n...\n---\n` its own
/// way.
///
/// Title: the first `# ` heading, else frontmatter's `title:`/`name:`, else
/// the file stem. The heading STAYS in the body — the title is an index
/// entry, not a cut. Frontmatter is cut; nothing there is prose meant to be
/// read.
pub fn read_doc(path: &Path) -> Result<(String, String), ApiError> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| ApiError::bad_request(format!("cannot read {}: {e}", path.display())))?;
    Ok(doc_of(path, &text))
}

/// Why [`read_doc_within`] has no doc to give.
pub(crate) enum NotRead {
    /// The file holds more bytes than there was room for.
    TooLarge,
    /// The file cannot be a doc, and why.
    Unfit(String),
}

/// [`read_doc`] of a regular file, which takes no more than `left` bytes off
/// the disk whatever size the file system gives, and takes them off `left`
/// (D357). A file with no text in it is no doc.
pub(crate) fn read_doc_within(path: &Path, left: &mut u64) -> Result<(String, String), NotRead> {
    use std::io::Read;
    let unfit = |e: std::io::Error| NotRead::Unfit(in_plain_words(&e));
    let file = std::fs::File::open(path).map_err(unfit)?;
    if !file.metadata().map_err(unfit)?.is_file() {
        return Err(NotRead::Unfit("it is not a regular file".into()));
    }
    let mut bytes = Vec::new();
    file.take(left.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(unfit)?;
    *left = left
        .checked_sub(bytes.len() as u64)
        .ok_or(NotRead::TooLarge)?;
    let text =
        String::from_utf8(bytes).map_err(|_| unfit(std::io::ErrorKind::InvalidData.into()))?;
    let (title, body) = doc_of(path, &text);
    if is_blank(&body) {
        return Err(NotRead::Unfit(NO_TEXT.into()));
    }
    Ok((title, body))
}

/// The reason given for a file that would leave a doc with nothing in it.
pub(crate) const NO_TEXT: &str = "it has no text";

/// Whether a doc's body, as [`read_doc`] gives it, says nothing.
pub(crate) fn is_blank(body: &str) -> bool {
    body.trim().is_empty()
}

/// Why a file could not be read, for someone who picked it in a dialog.
pub(crate) fn in_plain_words(e: &std::io::Error) -> String {
    use std::io::ErrorKind;
    match e.kind() {
        ErrorKind::InvalidData => "it is not text in UTF-8".into(),
        ErrorKind::PermissionDenied => "tasqx has no access to it".into(),
        ErrorKind::NotFound => "it was not found".into(),
        _ => e.to_string(),
    }
}

/// The `(title, body)` of the file at `path` that holds `text`.
fn doc_of(path: &Path, text: &str) -> (String, String) {
    let body = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let (frontmatter, body) = match crate::frontmatter::block(body) {
        Some((fm, rest)) => (Some(fm), rest),
        None => (None, body),
    };
    let title = body
        .lines()
        .find_map(|l| l.strip_prefix("# "))
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(String::from)
        .or_else(|| frontmatter.and_then(frontmatter_title))
        .unwrap_or_else(|| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("untitled")
                .to_string()
        });
    (title, body.to_string())
}

/// `meta`'s modification time in whole seconds since the unix epoch, or
/// `None` where the platform has no answer — `modified()` is documented as
/// unavailable on some, and a file stamped before 1970 fails the subtraction
/// rather than the call.
///
/// Moved out of `tasqx-cli`'s importer (#789) so the side that WRITES
/// `origin_mtime` and the side that compares against it derive the number the
/// same way (D180). Two derivations of "the file's mtime" that round
/// differently would make every doc look changed.
pub fn unix_seconds(meta: &std::fs::Metadata) -> Option<i64> {
    let since = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    i64::try_from(since.as_secs()).ok()
}

/// The title a frontmatter block would have given the document, if any:
/// `title:` or `name:` (`title` first), a bare or single-quoted scalar value.
/// Deliberately not a YAML parser — the values this needs to read are the
/// simple ones a memory doc's frontmatter actually carries, and a partial
/// parser that silently mis-reads a list or a block scalar would be worse
/// than not trying.
fn frontmatter_title(fm: &str) -> Option<String> {
    for key in ["title", "name"] {
        for line in fm.lines() {
            let Some(rest) = line.strip_prefix(key) else {
                continue;
            };
            let Some(value) = rest.trim_start().strip_prefix(':') else {
                continue;
            };
            let value = value.trim().trim_matches(['"', '\'']);
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}
