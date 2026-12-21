//! After an import: the stored documents that may be older copies of the same
//! files under another source key.

use serde_json::{json, Value};

use crate::render;
use crate::theme::Ctx;

/// Turns `find_superseded_sources`'s outcome into what `run_memory_import`
/// prints and stores: on `Ok`, one `note:` line per candidate plus the
/// `superseded` JSON array; on `Err`, one `note:` line saying the check could
/// not run, and no `superseded` key. Split out from `run_memory_import` so the
/// best-effort behaviour is a unit test away from needing a `memory.list` call
/// that actually fails, which nothing in the CLI's own test harness can force.
pub(super) fn superseded_report(
    ctx: &Ctx,
    found: Result<Vec<SupersededSource>, tasqx_core::ApiError>,
) -> (String, Option<Value>) {
    match found {
        Ok(superseded) => {
            let mut text = String::new();
            for s in &superseded {
                // #972: only a doc read from the very same file is called
                // one; a legacy doc with no recorded file is a hint, since a
                // bare `README.md` may be any repo's.
                let line = if s.same_file {
                    format!(
                        "{} is an older key of the same file as {}; remove it with `tasqx \
                         memory rm {}`",
                        s.source,
                        s.matches.join(" or "),
                        s.id
                    )
                } else {
                    format!(
                        "{} has no recorded file; if it is an older key of {}, remove it with \
                         `tasqx memory rm {}`",
                        s.source,
                        s.matches.join(" or "),
                        s.id
                    )
                };
                text.push_str(&render::note_line(ctx, &line));
            }
            let json = (!superseded.is_empty()).then(|| {
                json!(superseded
                    .iter()
                    .map(|s| json!({
                        "id": s.id,
                        "source": s.source,
                        "matches": s.matches,
                        "same_file": s.same_file,
                    }))
                    .collect::<Vec<_>>())
            });
            (text, json)
        }
        Err(e) => (
            render::note_line(
                ctx,
                &format!(
                    "the older-spelling check could not run ({e}); the import itself succeeded"
                ),
            ),
            None,
        ),
    }
}

/// One old-spelling candidate `run_memory_import` found: a doc whose
/// `source` this batch did not write, but whose path is a `/`-suffix match
/// of a source the batch DID write (or vice versa) — the shape an old
/// `docs/`-relative or absolute spelling of the same file takes now that
/// D174/#784 moved `source` to the git-toplevel-relative form.
pub(super) struct SupersededSource {
    id: String,
    source: String,
    matches: Vec<String>,
    /// #972: the stored doc's recorded file IS the file a match was read
    /// from. False means no file is recorded for it, so this is a hint.
    same_file: bool,
}

/// True when `a` and `b` (both `/`-normalised, a leading `./` dropped) look
/// like two spellings of the same file: one ends with `/` + the other, or
/// they are equal outright. A bare file-name compare would flag `guides/a.md`
/// as an older spelling of `docs/a.md`; a suffix compare on the WHOLE
/// remaining path does not.
///
/// Backslashes fold to `/` on Windows only, where `\` is the separator; on
/// unix it is legal inside one file name, and `docs/a\b.md` is its own key
/// (#804, as `slash_joined` keeps it, #798).
fn is_path_suffix_match(a: &str, b: &str) -> bool {
    #[cfg(windows)]
    let (a, b) = (a.replace('\\', "/"), b.replace('\\', "/"));
    let (a, b) = (a.trim_start_matches("./"), b.trim_start_matches("./"));
    a == b || a.ends_with(&format!("/{b}")) || b.ends_with(&format!("/{a}"))
}

/// Whether two sources name one document (D340): `//?/C:/a.md` and
/// `C:/a.md` are the doc this import just wrote, not an older key of it.
fn same_document(a: &str, b: &str) -> bool {
    tasqx_core::memory_doc::source_identity(a) == tasqx_core::memory_doc::source_identity(b)
}

/// Which of `batch` (each entry's `source` and origin file) a stored doc
/// keyed on `source` may be an older key of, and whether that is certain.
///
/// #972: since D203 led every key with the repo's directory name, a legacy
/// bare `README.md` suffix-matches EVERY repo's `<repo>/README.md` — so a
/// suffix alone no longer says "same file". A recorded origin settles it:
/// only batch entries read from that very file count (`same_file`), and a
/// recorded file that is none of them means another repo's doc, not
/// reported. With no recorded file, every suffix match is listed as a hint.
fn superseded_matches(
    source: &str,
    origin: Option<&str>,
    batch: &[(String, Option<String>)],
) -> Option<(Vec<String>, bool)> {
    let matches: Vec<String> = batch
        .iter()
        .filter(|(b, b_origin)| {
            is_path_suffix_match(source, b) && origin.is_none_or(|o| b_origin.as_deref() == Some(o))
        })
        .map(|(b, _)| b.clone())
        .collect();
    (!matches.is_empty()).then_some((matches, origin.is_some()))
}

/// Docs whose `source` looks like an older spelling of something this batch
/// just imported: not itself one of `batch`'s sources, but a path-suffix
/// match of one, narrowed by the stored origin file (`superseded_matches`).
/// One `memory.list` call — no `limit`, which is that method's own spelling
/// for "everything" — is the only cheap way to find a doc whose source might
/// be anywhere in the store, so this is a single full scan rather than a page
/// loop; `memory.list` carries no origin, so each suffix candidate (rare)
/// costs one `memory.get` for it.
///
/// A candidate whose `memory.get` fails (removed since the list, say) is
/// skipped, not fatal: a `?` there threw away every match the scan had
/// already confirmed. Only `memory.list` failing ends the scan.
///
/// `call` is `Backend::call` as a closure — a seam, because `Backend::Local`
/// cannot make one `memory.get` fail while the list still names its doc.
pub(super) fn find_superseded_sources(
    call: &mut dyn FnMut(&str, &Value) -> Result<Value, tasqx_core::ApiError>,
    batch: &[(String, Option<String>)],
) -> Result<Vec<SupersededSource>, tasqx_core::ApiError> {
    if batch.is_empty() {
        return Ok(Vec::new());
    }
    let result = call("memory.list", &json!({}))?;
    let docs = result["docs"].as_array().cloned().unwrap_or_default();
    let mut out = Vec::new();
    for doc in docs {
        let Some(source) = doc["source"].as_str() else {
            continue;
        };
        if source.is_empty()
            || batch.iter().any(|(b, _)| same_document(b, source))
            || superseded_matches(source, None, batch).is_none()
        {
            continue;
        }
        let id = doc["id"].as_str().unwrap_or_default().to_string();
        let Ok(full) = call("memory.get", &json!({ "id": id })) else {
            continue;
        };
        if let Some((matches, same_file)) =
            superseded_matches(source, full["origin_path"].as_str(), batch)
        {
            out.push(SupersededSource {
                id,
                source: source.to_string(),
                matches,
                same_file,
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
