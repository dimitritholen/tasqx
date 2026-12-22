//! One TOML value read as a setting's kind, or the reason it is not one.

use std::path::PathBuf;

use jiff::SignedDuration;

use crate::config::many::parse_many;
use crate::config::setting::{Choices, Kind, Setting, MAX_TIMEOUT_MINUTES};

/// Map a TOML value onto a setting's declared `Kind`, or `None` if the types
/// disagree.
///
/// One function because there are two readers — the silent one on every
/// command's path and the strict one behind `tasqx config` — and they must
/// agree on what counts as a value. They started as two copies of this match,
/// which is the parallel-list problem one layer down: a mutation test aimed at
/// the coercion rule hit one copy and passed, because the other still enforced
/// it.
pub(super) fn coerce(s: &Setting, v: &toml_edit::Item) -> Option<String> {
    match s.kind {
        // A string outside its own closed vocabulary is NOT a value, by the
        // same doctrine the kinds already apply to `enabled = "true"` and to an
        // out-of-range port. Without this, `config set` refused a typo with
        // exit 2 while `config get` and `config list` reported the very same
        // typo — hand-written into the file — as live with exit 0. The two
        // surfaces disagreed about what the store's configuration was.
        Kind::Str => {
            let x = v.as_str()?;
            match s.choices {
                Choices::Free | Choices::Themes => Some(x.to_string()),
                Choices::OneOf(allowed) => allowed.contains(&x).then(|| x.to_string()),
                Choices::ManyOf(allowed) => parse_many(allowed, x).ok().map(|v| v.join(",")),
            }
        }
        // A value of the wrong type is not a value. It falls through to the
        // default, exactly as it did before the registry existed: the old
        // reader used `as_bool`, so `enabled = "true"` (a quoted boolean, a
        // common mistake) was a type mismatch that fell to `false`.
        Kind::Bool => v.as_bool().map(|b| b.to_string()),
        // A port is a TOML integer within the valid range; anything else (a
        // string "4318", or an out-of-range number) is not a value and falls to
        // the default.
        Kind::Uint => v
            .as_integer()
            .filter(|&n| is_valid_port(n))
            .map(|n| n.to_string()),
        // Same rule, its own range — and `0` is inside this one, because for a
        // timeout it is the off switch rather than "let the OS choose".
        Kind::Minutes => v
            .as_integer()
            .filter(|&n| is_valid_minutes(n))
            .map(|n| n.to_string()),
        Kind::Span => {
            let text = match v.as_integer() {
                Some(n) => n.to_string(),
                None => v.as_str()?.trim().to_string(),
            };
            parse_span(&text).map(|_| text)
        }
    }
}

/// The TOML type of a value, in the words the mismatch warning has always used
/// (`toml::Value::type_str`'s, before #737 moved reads onto `toml_edit`): a
/// table is a "table" whether it is written inline or under a header, and an
/// array of tables is an "array".
pub(super) fn type_str(v: &toml_edit::Item) -> &'static str {
    match v {
        toml_edit::Item::Table(_) | toml_edit::Item::Value(toml_edit::Value::InlineTable(_)) => {
            "table"
        }
        toml_edit::Item::ArrayOfTables(_) => "array",
        other => other.type_name(),
    }
}

/// The value `config.toml` holds for one setting, if it names it at all.
pub(super) fn lookup<'a>(
    doc: &'a toml_edit::DocumentMut,
    s: &Setting,
) -> Option<&'a toml_edit::Item> {
    let (section, name) = s.parts();
    doc.get(section)?.get(name)
}

/// A TCP port a listener can actually bind: `1..=65535` (0 asks the OS to pick
/// one, which is never what a fixed telemetry endpoint wants). Shared by the
/// silent coercion and the `config set` validator so both agree.
pub(super) fn is_valid_port(n: i64) -> bool {
    (1..=65535).contains(&n)
}

/// A timeout a user could mean: `0` (off) up to [`MAX_TIMEOUT_MINUTES`]. Shared
/// by the silent coercion and the `config set` validator for the same reason
/// [`is_valid_port`] is: two copies of a range is two chances to disagree about
/// whether `0` is a value, and here `0` is the one that matters most.
pub(super) fn is_valid_minutes(n: i64) -> bool {
    (0..=MAX_TIMEOUT_MINUTES).contains(&n)
}

/// A [`Kind::Span`] value: `None` for text that is not one, `Some(None)` for
/// `0`, `off` or a duration of nothing (`PT0S`). The grammar is an estimate's, so there is one to learn.
pub(crate) fn parse_span(text: &str) -> Option<Option<SignedDuration>> {
    let text = text.trim();
    if text == "0" || text.eq_ignore_ascii_case("off") {
        return Some(None);
    }
    let iso = tasqx_core::datetime::parse_duration(text).ok()?;
    let secs = tasqx_core::datetime::duration_secs(&iso)?;
    Some((secs > 0).then(|| SignedDuration::from_secs(secs)))
}

/// What a [`Kind::Span`] setting takes, for the refusal of anything else.
pub(super) const SPAN_TAKES: &str = "a duration (24h, 2d, 90m), or 0 or off for never";

/// The file names a key, but with a value of a type the setting does not
/// declare — `name = 42` where a string was expected.
///
/// Carried out of the reader instead of printed inside it so `config/file.rs` stays
/// free of I/O and a test can assert the detection without capturing stderr.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mismatch {
    pub key: &'static str,
    pub declared: &'static str,
    pub found: &'static str,
    pub path: PathBuf,
    /// Why the value was rejected, when the type was not the problem.
    ///
    /// A closed vocabulary refuses a value of exactly the declared type, so
    /// without this the warning read "expected string, found string" — a
    /// sentence that tells the reader nothing and reads as a bug in tasqx
    /// rather than a typo in their file.
    pub reason: Option<String>,
}

impl std::fmt::Display for Mismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Deliberately does NOT claim which value is used instead: `$TASQX_THEME`
        // and `--theme` both outrank the file, so "falling back to the default"
        // would be a lie in exactly the sessions where it matters most.
        //
        // No articles before the type names: "a integer" is what an `a {}`
        // template produces, and the set of found types is open enough
        // (integer, array, …) that hand-picking articles is a bug waiting to
        // happen for one word of polish.
        match &self.reason {
            Some(why) => write!(
                f,
                "{} in {}: {why} — the file's value is ignored",
                self.key,
                self.path.display()
            ),
            None => write!(
                f,
                "{} in {}: expected {}, found {} — the file's value is ignored",
                self.key,
                self.path.display(),
                self.declared,
                self.found
            ),
        }
    }
}

/// What `config.toml` says about one setting, read strictly.
///
/// `value` is `None` both when the key is absent and when it is present but
/// wrong-typed; `mismatch` is what distinguishes those two, and it is the whole
/// reason this type exists. Before it, `toml_value_strict` returned a bare
/// `Option` and the two cases were indistinguishable — so `config get
/// theme.name` answered `nord` for a file that plainly said `name = 42`, which
/// is the "you never set this" confusion D25 set out to kill, one layer down.
#[derive(Clone, Debug, Default)]
pub struct FileValue {
    pub value: Option<String>,
    pub mismatch: Option<Mismatch>,
}
