//! `config.toml` as this process reads it: parsed at most once, until it is
//! written.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use tasqx_core::ApiError;

use crate::config::location::config_dir;
use crate::config::many::parse_many;
use crate::config::setting::{Choices, Kind, Setting};
use crate::config::value::{coerce, lookup, type_str, FileValue, Mismatch, SPAN_TAKES};

/// Read and parse a `config.toml`; `Ok(None)` when there is no file, which is a
/// legitimate fresh-install state. `note` finishes the "is not valid TOML"
/// sentence, so the reader and the writer can each say what they did about it.
pub(super) fn parse_config(
    path: &std::path::Path,
    note: &str,
) -> Result<Option<toml_edit::DocumentMut>, ApiError> {
    #[cfg(test)]
    READS.fetch_add(1, Ordering::SeqCst);
    match std::fs::read_to_string(path) {
        Ok(text) => text
            .parse::<toml_edit::DocumentMut>()
            .map(Some)
            .map_err(|e| {
                ApiError::bad_request(format!("{} is not valid TOML{note}: {e}", path.display()))
            }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(ApiError::bad_request(format!(
            "cannot read {}: {e}",
            path.display()
        ))),
    }
}

/// Parse `config.toml` under `dir`, reporting a file that does not parse.
///
/// Silent degradation is right on the path of every command — a malformed
/// config must never block a task capture, so [`toml_value`] drops this error.
/// It is indefensible for `config list`/`get`, where the user is explicitly
/// asking about the file: they would be told they never set the value, which
/// is the exact confusion that sends someone looking at the wrong thing.
pub fn read_table_strict(
    dir: &std::path::Path,
) -> Result<Option<Arc<toml_edit::DocumentMut>>, ApiError> {
    ConfigFile::at(dir).document()
}

/// One setting's raw value from `config.toml`, or `None` if the file, the key
/// or a value of the declared `Kind` is missing.
///
/// Matching is by declared `Kind`, not "whatever converts". The first version
/// of this accepted any scalar and stringified it, which quietly changed
/// behaviour: the old reader used `as_bool`, so `enabled = "true"` (a quoted
/// boolean, a common mistake) was a type mismatch and fell to `false`.
/// Stringifying turned that exact input into `true`, so a user who had been
/// silent since install would start getting OS toasts after an upgrade — on
/// the one code path whose doc comment promises every failure mode lands on
/// "don't notify".
pub fn toml_value(dir: Option<&std::path::Path>, s: &Setting) -> Option<String> {
    match dir {
        Some(dir) => ConfigFile::at(dir).value(s),
        None => ConfigFile::user().value(s),
    }
}

/// One setting's value, reading the file strictly. Used by `tasqx config`.
///
/// Reports a wrong type rather than swallowing it. The silent counterpart
/// [`toml_value`] must keep swallowing it: it is on the path of every
/// command, and nothing about a bad config line may stand between a user and a
/// captured task.
pub fn toml_value_strict(
    dir: Option<&std::path::Path>,
    s: &Setting,
) -> Result<FileValue, ApiError> {
    match dir {
        Some(dir) => ConfigFile::at(dir).value_strict(s),
        None => ConfigFile::user().value_strict(s),
    }
}

/// Every read of a `config.toml` from disk in this process, by any reader or
/// writer (#94).
#[cfg(test)]
static READS: AtomicU64 = AtomicU64::new(0);

/// How many times this process has read a `config.toml` from disk.
#[cfg(test)]
pub(crate) fn reads() -> u64 {
    READS.load(Ordering::SeqCst)
}

/// Bumped by every write through `write::write_document`; a [`ConfigFile`] whose
/// parse predates the current count reads the file again.
pub(super) static WRITES: AtomicU64 = AtomicU64::new(0);

/// What one read of `config.toml` produced: the document, `None` for no file,
/// or the message of the `bad_request` [`parse_config`] refused it with.
type Parsed = Result<Option<Arc<toml_edit::DocumentMut>>, String>;

/// One `config.toml`, read and parsed at most once until this process writes
/// it again (D274).
///
/// Every reader on a command's path goes through one of these: the file
/// warnings, the theme name and the detail time format in `build_ctx`, and
/// every `toml_value(None, ..)`. Each of them used to read and parse the file
/// itself, three times before the first line of output on every command.
/// A write through [`super::write_value`] or [`super::clear_value`] is seen by the next read
/// in the same process, which is what the settings screen relies on.
/// An edit made by another process after the first read is not. The
/// readers that run long after start-up do not come through here and read the
/// file fresh: `tasqx work`'s codex hook hint (`work::hook_hint::hint_once_in`,
/// D289) and the bound for stalled tasks (`config_cmd::readers`, D359).
pub struct ConfigFile {
    dir: Option<PathBuf>,
    parsed: Mutex<Option<(u64, Parsed)>>,
}

impl ConfigFile {
    /// The `config.toml` under `dir`, not yet read.
    pub fn at(dir: impl Into<PathBuf>) -> ConfigFile {
        ConfigFile::new(Some(dir.into()))
    }

    fn new(dir: Option<PathBuf>) -> ConfigFile {
        ConfigFile {
            dir,
            parsed: Mutex::new(None),
        }
    }

    /// The user's own `config.toml`, under [`config_dir`], shared by the whole
    /// process.
    ///
    /// Resolved on every call and replaced when `$TASQX_CONFIG_DIR` names
    /// another directory than the cached file's, so a test that points the
    /// variable elsewhere never reads a file it did not name.
    pub fn user() -> Arc<ConfigFile> {
        static USER: Mutex<Option<Arc<ConfigFile>>> = Mutex::new(None);
        let dir = config_dir();
        let mut user = USER
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match &*user {
            Some(file) if file.dir == dir => Arc::clone(file),
            _ => Arc::clone(user.insert(Arc::new(ConfigFile::new(dir)))),
        }
    }

    /// The parsed document; `Ok(None)` for no config directory or no file.
    pub fn document(&self) -> Result<Option<Arc<toml_edit::DocumentMut>>, ApiError> {
        let Some(dir) = &self.dir else {
            return Ok(None);
        };
        let mut parsed = self
            .parsed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let writes = WRITES.load(Ordering::SeqCst);
        if let Some((at, doc)) = &*parsed {
            if *at == writes {
                return doc.clone().map_err(ApiError::bad_request);
            }
        }
        let fresh = parse_config(&dir.join("config.toml"), "")
            .map(|doc| doc.map(Arc::new))
            .map_err(|e| e.message);
        let (_, doc) = parsed.insert((writes, fresh));
        doc.clone().map_err(ApiError::bad_request)
    }

    /// One setting's raw value, or `None` if the file, the key or a value of
    /// the declared `Kind` is missing. See [`toml_value`].
    pub fn value(&self, s: &Setting) -> Option<String> {
        let doc = self.document().ok()??;
        coerce(s, lookup(&doc, s)?)
    }

    /// One setting's value, read strictly. See [`toml_value_strict`].
    pub fn value_strict(&self, s: &Setting) -> Result<FileValue, ApiError> {
        let Some(dir) = &self.dir else {
            return Ok(FileValue::default());
        };
        let Some(doc) = self.document()? else {
            return Ok(FileValue::default());
        };
        let Some(v) = lookup(&doc, s) else {
            return Ok(FileValue::default());
        };
        // A vocabulary refusal knows more than "wrong type" — carry its own words.
        let reason = match (v.as_str(), s.choices) {
            (Some(x), _) if s.kind == Kind::Span => Some(format!("{x:?} is not {SPAN_TAKES}")),
            (Some(x), Choices::OneOf(allowed)) if !allowed.contains(&x) => {
                Some(format!("{x:?} is not one of {}", allowed.join(", ")))
            }
            (Some(x), Choices::ManyOf(allowed)) => {
                parse_many(allowed, x).err().map(|e| e.reason(allowed))
            }
            _ => None,
        };
        match coerce(s, v) {
            Some(value) => Ok(FileValue {
                value: Some(value),
                mismatch: None,
            }),
            None => Ok(FileValue {
                value: None,
                mismatch: Some(Mismatch {
                    key: s.key,
                    declared: s.kind.type_str(),
                    found: type_str(v),
                    path: dir.join("config.toml"),
                    reason,
                }),
            }),
        }
    }
}
