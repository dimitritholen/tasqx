//! What the daemon asks: one line of JSON on stdin. DESIGN.md D381 has each
//! question and its answer.

use std::io::BufRead;

use serde::Deserialize;
use serde_json::Value;
use tasqx_core::remote::Values;
use tasqx_core::ApiError;

/// One step. None of it derives `Debug`: secrets are in it.
#[derive(Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub(super) enum Question {
    /// What there is at a place, with nothing saved.
    Look(To),
    /// Set the store up there.
    Save(To),
    /// The join code of this store, or where the one of another computer leads.
    Code(Code),
    /// Take the connection away.
    Disconnect(Disconnect),
}

/// A place, and what opens it: a connector with its settings, or a join code.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct To {
    pub(super) connector: Option<String>,
    #[serde(default)]
    pub(super) values: Values,
    pub(super) code: Option<String>,
    /// The connector's secret settings, and `passphrase`.
    #[serde(default)]
    pub(super) secrets: Values,
    /// For a save: what the person saw when they agreed to it.
    pub(super) shown: Option<Shown>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Shown {
    /// `now` of the look.
    pub(super) now: Value,
    /// `copy` of the look.
    pub(super) copy: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Code {
    pub(super) code: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Disconnect {
    /// The connection that the person was shown, when they were.
    pub(super) shown: Option<ShownNow>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ShownNow {
    pub(super) now: Value,
}

impl Question {
    /// The secrets that it brings, by the names of their settings.
    pub(super) fn secrets(&self) -> Values {
        match self {
            Question::Look(to) | Question::Save(to) => to.secrets.clone(),
            Question::Code(_) | Question::Disconnect(_) => Values::new(),
        }
    }
}

/// The question in the first line of `input`. No refusal repeats any of it, nor
/// what the parser says: that quotes the values.
pub(super) fn read(mut input: impl BufRead) -> Result<Question, ApiError> {
    let mut line = String::new();
    let read = input.read_line(&mut line);
    if read.is_err() || !line.ends_with('\n') {
        return Err(ApiError::bad_request(
            "sync setup: no whole question came in. Nothing was changed",
        ));
    }
    serde_json::from_str(&line).map_err(|_| {
        ApiError::bad_request(
            "sync setup: that is not a question that this tasqx knows. Nothing was changed",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refusal(line: &str) -> String {
        match read(line.as_bytes()) {
            Ok(_) => panic!("taken: {line}"),
            Err(e) => e.message,
        }
    }

    /// The parser names what it did not expect, and that can be a secret.
    #[test]
    fn a_question_that_is_none_is_refused_unrepeated() {
        for line in [
            "s3cret\n",
            "{\"step\":\"s3cret\"}\n",
            "{\"step\":\"look\",\"s3cret\":1}\n",
            "{\"step\":\"look\",\"secrets\":\"s3cret\"}\n",
            "{\"step\":\"save\",\"secrets\":{\"passphrase\":[\"s3cret\"]}}\n",
            "{\"step\":\"disconnect\",\"shown\":{}}\n",
            // Cut off: whoever asked is gone.
            "{\"step\":\"disconnect\"}",
            "",
        ] {
            let said = refusal(line);
            assert!(!said.contains("s3cret"), "{said}");
            assert!(said.contains("Nothing was changed"), "{said}");
        }
    }

    #[test]
    fn a_question_brings_its_secrets_by_name() {
        let line = r#"{"step":"look","connector":"r2","secrets":{"secret_access_key":"s"}}"#;
        let Ok(question) = read(format!("{line}\n").as_bytes()) else {
            panic!("refused");
        };
        assert_eq!(question.secrets()["secret_access_key"], "s");
    }
}
