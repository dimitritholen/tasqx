//! The connector a store syncs through: finding it, describing it, and what of
//! its words may be shown.

use std::ffi::OsStr;
use std::path::Path;

use tasqx_core::remote::{self, Connector};
use tasqx_core::ApiError;

use super::kept_in::KeptIn;

/// The connector `name` for a setup of `store`, with a folder of its own.
pub(crate) fn connector_at(store: &Path, name: &str) -> Result<Connector, ApiError> {
    Connector::find(name, KeptIn::Own.dir(store, name)?).map_err(remote_error)
}

/// Refused when `path`, a `PATH`, has no connector `name`, as a sync that looks
/// there is. Nothing runs.
pub(super) fn is_there(name: &str, path: &OsStr) -> Result<(), ApiError> {
    let missing = || remote::Error::NotFound { name: name.into() };
    let found = remote::find_in(name, path).ok_or_else(missing);
    found.map(|_| ()).map_err(remote_error)
}

/// `describe`, with what it says to a person cleaned of control characters; a
/// field's help keeps its line breaks. A field's key goes back to the connector as it is, so one that holds any is
/// refused rather than changed.
pub(crate) fn describe(connector: &Connector) -> Result<remote::Description, ApiError> {
    use crate::render::{san, san_multiline};
    let mut d = connector.describe().map_err(remote_error)?;
    d.version = san(&d.version);
    for f in &mut d.fields {
        if f.key.chars().any(char::is_control) {
            return Err(ApiError::internal(format!(
                "sync: the connector's setting {:?} has a control character in its name",
                f.key
            )));
        }
        f.label = san(&f.label);
        f.help = san_multiline(&f.help);
        f.help_url = f.help_url.as_deref().map(san);
    }
    Ok(d)
}

/// A connector error in the API's vocabulary: an unknown connector is
/// `not_found`, a name that cannot be one is `bad_request`, and everything a
/// running connector can go wrong with — a failed exit, a bad reply, a
/// timeout — is exit 1, a failure this command could not complete.
pub(super) fn remote_error(e: remote::Error) -> ApiError {
    match e {
        remote::Error::NotFound { .. } => ApiError::not_found(e.to_string(), None),
        remote::Error::BadName { .. } => ApiError::bad_request(e.to_string()),
        // It quotes the connector: its stderr, or its reply.
        other => ApiError::internal(crate::render::san(&format!("sync: {other}"))),
    }
}

/// `remote_error` of a connector that was given `secrets`, without them.
pub(super) fn remote_error_without(e: remote::Error, secrets: &[String]) -> ApiError {
    // From the error itself: `remote_error` takes the control characters out,
    // and a secret has to be looked for before that too.
    let secrets: Vec<&str> = secrets.iter().map(String::as_str).collect();
    let message = without_secrets(&format!("sync: {e}"), &secrets);
    ApiError {
        message,
        ..remote_error(e)
    }
}

/// Where `tasqx-remote-r2` reads its secret instead of in the keyring (D199).
pub(super) const R2_SECRET_ENV: &str = "TASQX_R2_SECRET_ACCESS_KEY";

/// The secrets that a connector can repeat: those among `values`, whose keys
/// are `secret`, and the one that it inherits from the environment, also when
/// the field for it is left empty. tasqx takes its own out of what a connector
/// inherits.
pub(super) fn secrets_it_sees(
    secret: &[String],
    values: &remote::Values,
    env: &dyn Fn(&str) -> Option<String>,
) -> Vec<String> {
    let given = secret.iter().filter_map(|key| values.get(key).cloned());
    let all = given.chain(env(R2_SECRET_ENV));
    all.filter(|s| !s.trim().is_empty()).collect()
}

/// What the text of a connector is given in place of a secret.
const HIDDEN: &str = "[hidden]";

/// `text` that may quote a connector which was just sent `secrets`: without
/// them, on one line and without control characters. A connector is another program, and
/// its message is shown on a screen, printed, and put in `--json` (D323).
///
/// A secret is looked for as it was typed, as JSON and Rust quote it, and as
/// what is left of it where a long stderr was cut (`…`). It is looked for
/// before the control characters go and again after, since taking one out can
/// put a secret back together. One of under four characters is part of
/// ordinary words, so a message holding it is withheld whole.
pub(super) fn without_secrets(text: &str, secrets: &[&str]) -> String {
    use crate::render::san;
    let mut forms: Vec<String> = Vec::new();
    for s in secrets.iter().flat_map(|s| [*s, s.trim()]) {
        let json = serde_json::to_string(s).unwrap_or_default();
        let quoted = format!("{s:?}");
        for form in [
            s,
            json.get(1..json.len().saturating_sub(1))
                .unwrap_or_default(),
            &quoted[1..quoted.len() - 1],
        ] {
            for form in [form.to_string(), san(form)] {
                if !form.is_empty() && !forms.contains(&form) {
                    forms.push(form);
                }
            }
        }
    }
    // The longest first, so no form leaves the rest of a longer one behind.
    forms.sort_by_key(|f| std::cmp::Reverse(f.len()));
    let hide = |mut text: String| {
        for form in &forms {
            text = text.replace(form.as_str(), HIDDEN);
        }
        for form in &forms {
            for (at, _) in form.char_indices().skip(1) {
                let rest = &form[at..];
                if rest.chars().count() < 4 {
                    break;
                }
                text = text.replace(&format!("…{rest}"), &format!("…{HIDDEN}"));
            }
        }
        text
    };
    let bare = san(text);
    if forms
        .iter()
        .any(|f| f.chars().count() < 4 && (text.contains(f.as_str()) || bare.contains(f.as_str())))
    {
        return "its message repeats a secret it was given, so it is not shown".to_string();
    }
    hide(san(&hide(text.to_string())))
}

/// The first eight characters of a version, for a person to compare.
pub(crate) fn short_version(v: &str) -> String {
    crate::render::san(v)
        .trim_matches('"')
        .chars()
        .take(8)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A connector repeats what it was sent, in its refusal, its stderr or a
    /// panic: as it was, quoted, over lines, with escapes inside, or cut.
    #[test]
    fn a_connector_s_message_loses_the_secrets_it_was_sent() {
        let secret = "s3cr\"et\\key=";
        for said in [
            format!("bad key {secret}!"),
            format!("bad key {}!", serde_json::to_string(secret).unwrap()),
            format!("panicked: {secret:?}"),
            "bad s3cr\x1b\"et\\key= key".to_string(),
            format!("…{} and more", &secret[4..]),
        ] {
            let got = without_secrets(&said, &[secret]);
            assert!(got.contains(HIDDEN), "{said:?} -> {got:?}");
            assert!(!got.contains("et\\key") && !got.contains("s3cr"), "{got:?}");
        }
        assert_eq!(
            without_secrets("no such bucket", &[secret]),
            "no such bucket"
        );
        assert!(!without_secrets("a\x1b[2Jb\u{9b}", &[]).contains('\x1b'));
        // One line, whatever it was: a second one would stand on its own.
        assert_eq!(without_secrets("a\tb\r\nc", &[]), "a b c");
        let e = remote_error(remote::Error::Malformed {
            program: "x".into(),
            verb: "pull",
            detail: "a\tb\nc".into(),
        });
        assert!(!e.message.chars().any(char::is_control), "{:?}", e.message);
        // Too short to take out of a sentence: the sentence goes.
        let short = without_secrets("it is an ab", &["ab"]);
        assert!(
            !short.contains("ab") || short.contains("not shown"),
            "{short}"
        );
        assert_eq!(without_secrets("fine", &["ab"]), "fine");
        // Two secrets, one inside the other: nothing of the longer is left.
        let got = without_secrets("abcdefgh", &["abcd", "abcdefgh"]);
        assert_eq!(got, HIDDEN);
    }

    #[test]
    fn short_version_is_eight_characters_without_quotes() {
        assert_eq!(short_version("\"0123456789abcdef\""), "01234567");
        assert_eq!(short_version("abc"), "abc");
    }
}
