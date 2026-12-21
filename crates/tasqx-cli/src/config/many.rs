//! A value that is a list of words from a closed vocabulary.

use tasqx_core::ApiError;

use crate::config::setting::Setting;

/// Split, trim and check an ordered comma list against a closed vocabulary.
///
/// One implementation because three callers need the same answer: the writer,
/// the reader (`coerce`) and the dashboard. `is_valid_port` established the
/// shape — a validator shared by the silent coercion and the `config set` path,
/// so the two cannot come to disagree about what counts as a value.
pub fn parse_many<'a>(allowed: &[&str], value: &'a str) -> Result<Vec<&'a str>, ManyError> {
    let mut out: Vec<&str> = Vec::new();
    for part in value.split(',') {
        let word = part.trim();
        if word.is_empty() {
            continue;
        }
        if !allowed.contains(&word) {
            return Err(ManyError::Unknown(word.to_string()));
        }
        if out.contains(&word) {
            return Err(ManyError::Repeated(word.to_string()));
        }
        out.push(word);
    }
    if out.is_empty() {
        return Err(ManyError::Empty);
    }
    Ok(out)
}

/// Why a comma list was refused. Carries the offending word so every surface
/// can name it — a refusal that says only "no" leaves the user guessing at a
/// vocabulary the binary is holding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ManyError {
    Unknown(String),
    Repeated(String),
    Empty,
}

impl ManyError {
    /// The reason on its own, for a context that has already named the setting.
    pub fn reason(&self, allowed: &[&str]) -> String {
        match self {
            ManyError::Unknown(word) => {
                format!(
                    "unknown {word:?} — expected a comma list of {}",
                    allowed.join(", ")
                )
            }
            ManyError::Repeated(word) => {
                format!("{word:?} appears twice; position is meaning, so a name appears once")
            }
            ManyError::Empty => "the list is empty".to_string(),
        }
    }

    /// The message, with the setting and its vocabulary filled in.
    pub fn message(&self, key: &str, allowed: &[&str]) -> String {
        match self {
            ManyError::Unknown(word) => format!(
                "{key} takes a comma list of {} — unknown {word:?}",
                allowed.join(", ")
            ),
            ManyError::Repeated(word) => {
                format!("{key} lists {word:?} twice; position is meaning, so a name appears once")
            }
            ManyError::Empty => format!("{key} takes at least one value, or omit the key"),
        }
    }
}

/// [`parse_many`] rejoined into the spelling that goes on disk.
pub fn canonical_many(s: &Setting, allowed: &[&str], value: &str) -> Result<String, ApiError> {
    parse_many(allowed, value)
        .map(|v| v.join(","))
        .map_err(|e| ApiError::bad_request(e.message(s.key, allowed)))
}
