//! Edits to `config.toml` that keep its comments, its order and the file whole.

use std::path::PathBuf;
use std::sync::atomic::Ordering;

use tasqx_core::ApiError;

use crate::config::file::{parse_config, WRITES};
use crate::config::location::dir_or_default;
use crate::config::many::canonical_many;
use crate::config::setting::{Choices, Home, Kind, Setting, MAX_TIMEOUT_MINUTES};
use crate::config::value::{is_valid_minutes, is_valid_port};

/// Load a `config.toml` as an editable document, preserving comments and
/// layout. An absent file is an empty document; an unparseable one is an error,
/// because the caller is about to write and must not clobber content it cannot
/// read.
fn read_document(path: &std::path::Path) -> Result<toml_edit::DocumentMut, ApiError> {
    Ok(parse_config(path, " and was left untouched")?.unwrap_or_default())
}

/// Write the document back through [`tasqx_core::atomic_file::write_atomic`].
/// A crash mid-write would otherwise leave no config at all, and the reader
/// degrades silently, so the user would get no error, just their theme quietly
/// reverting.
pub(super) fn write_document(
    path: &std::path::Path,
    doc: &toml_edit::DocumentMut,
) -> Result<PathBuf, ApiError> {
    let written = tasqx_core::atomic_file::write_atomic(path, doc.to_string().as_bytes(), None)
        .map_err(|e| ApiError::internal(format!("cannot write {}: {e}", path.display())));
    // Counted whatever the outcome: a failed write may still have replaced
    // the file, and a needless re-read costs one parse.
    WRITES.fetch_add(1, Ordering::SeqCst);
    written?;
    Ok(path.to_path_buf())
}

/// The one explanation of why a `Home::Store` setting cannot be written through
/// `config.toml`, and what to do instead.
///
/// Two places refuse this now — `write_value`, which is reached by `config
/// set`, and the settings screen, which never attempts the write and so cannot
/// borrow the writer's error. A second literal would drift, and the two answers
/// a user gets to the same question would disagree about which command works.
pub fn store_home_message(s: &Setting) -> String {
    format!(
        "{} lives in the store, not config.toml — set it with `tasqx use <project>`, \
         which validates the name against this store (D21)",
        s.key
    )
}

/// Set one setting in `config.toml`, creating the section if needed.
pub fn write_value(
    dir: Option<&std::path::Path>,
    s: &Setting,
    value: &str,
) -> Result<PathBuf, ApiError> {
    let dir = dir_or_default(dir)
        .ok_or_else(|| ApiError::bad_request("no config directory on this platform"))?;
    if s.home != Home::Toml {
        return Err(ApiError::bad_request(store_home_message(s)));
    }
    // Built once as a bare `Value` so both branches below can use it: the
    // decor-preserving path needs a Value, the insert path wraps it in an Item.
    let parsed: toml_edit::Value = match s.kind {
        Kind::Bool => match value {
            "true" => true.into(),
            "false" => false.into(),
            _ => {
                return Err(ApiError::bad_request(format!(
                    "{} takes true or false, got {value:?}",
                    s.key
                )))
            }
        },
        Kind::Uint => match value.parse::<i64>() {
            Ok(n) if is_valid_port(n) => n.into(),
            _ => {
                return Err(ApiError::bad_request(format!(
                    "{} takes a port in 1..=65535, got {value:?}",
                    s.key
                )))
            }
        },
        Kind::Minutes => match value.parse::<i64>() {
            Ok(n) if is_valid_minutes(n) => n.into(),
            _ => {
                return Err(ApiError::bad_request(format!(
                    "{} takes minutes in 0..={MAX_TIMEOUT_MINUTES} (0 = never), got {value:?}",
                    s.key
                )))
            }
        },
        // A `Str` is free text unless the registry closed the set for it, in
        // which case the list is the validator — the same shape as the `Bool`
        // and `Uint` arms above, just with the vocabulary carried in `choices`
        // instead of implied by the type.
        // Exhaustive over `Choices` rather than ending in `_ =>`: a wildcard
        // here is how a new variant lands unvalidated and silently, which is
        // the failure this whole field exists to prevent. The next variant is
        // a compile error instead.
        Kind::Str => match s.choices {
            Choices::Free | Choices::Themes => value.into(),
            Choices::OneOf(allowed) if !allowed.contains(&value) => {
                return Err(ApiError::bad_request(format!(
                    "{} takes one of {}, got {value:?}",
                    s.key,
                    allowed.join(", ")
                )))
            }
            Choices::OneOf(_) => value.into(),
            // Normalised on the way in: a human hand-edits `panels = "now, next"`
            // and `resolve` only trims the outer edges, so what lands on disk is
            // the canonical spelling and every reader sees the same string.
            Choices::ManyOf(allowed) => canonical_many(s, allowed, value)?.into(),
        },
    };
    let path = dir.join("config.toml");
    let mut doc = read_document(&path)?;
    let (section, name) = s.parts();
    // Seed a real `[section]` table when the file does not have one yet.
    // Assigning straight into a missing key makes toml_edit emit an implicit
    // inline table (`theme = { name = "mono" }`), which is valid TOML but not
    // the hand-editable shape a config file the user opens should have.
    if !doc.contains_key(section) {
        doc.insert(section, toml_edit::Item::Table(toml_edit::Table::new()));
    }
    // Replace the VALUE, not the Item. `doc[section][name] = parsed` swaps the
    // whole entry including its decor, which silently drops an inline comment:
    // `name = "gruvbox"  # for the projector` came back as `name = "mono"`.
    // That is the spec's own motivating example, and cmddoc tells the user this
    // command preserves their comments — so losing it made the help text a lie.
    match doc[section].get_mut(name).and_then(|i| i.as_value_mut()) {
        Some(existing) => {
            let decor = existing.decor().clone();
            *existing = parsed;
            *existing.decor_mut() = decor;
        }
        // The key is absent: a plain insert, with no decor to carry over.
        None => doc[section][name] = toml_edit::Item::Value(parsed),
    }
    write_document(&path, &doc)
}

/// Remove one setting from `config.toml`, so it falls back to its default.
/// Returns whether the key was actually present.
pub fn clear_value(dir: Option<&std::path::Path>, s: &Setting) -> Result<bool, ApiError> {
    let dir = dir_or_default(dir)
        .ok_or_else(|| ApiError::bad_request("no config directory on this platform"))?;
    if s.home != Home::Toml {
        return Err(ApiError::bad_request(format!(
            "{} lives in the store, not config.toml",
            s.key
        )));
    }
    let path = dir.join("config.toml");
    let mut doc = read_document(&path)?;
    let (section, name) = s.parts();
    let existed = doc
        .get_mut(section)
        .and_then(|t| t.as_table_like_mut())
        .map(|t| t.remove(name).is_some())
        .unwrap_or(false);
    if existed {
        write_document(&path, &doc)?;
    }
    Ok(existed)
}
