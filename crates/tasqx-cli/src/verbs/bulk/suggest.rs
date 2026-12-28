//! The command that a refusal names. It is always whole: what somebody copies
//! from it runs, with everything they typed that can stay.

use serde_json::Value;
use tasqx_core::ApiError;

use super::pick::Picked;

/// A flag as it was typed, with its value if it has one.
pub(crate) type Flag = (String, Option<String>);

/// The flags that made these `params`, which have their names but for `--holder`.
pub(crate) fn flags_of(params: &Value) -> Vec<Flag> {
    let named = |key: &String| match key.as_str() {
        "actor" => "holder".to_string(),
        key => key.replace('_', "-"),
    };
    let value = |value: &Value| match value {
        Value::Bool(_) => None,
        Value::String(text) => Some(text.clone()),
        other => Some(other.to_string()),
    };
    let params = params.as_object().into_iter().flatten();
    params.map(|(k, v)| (named(k), value(v))).collect()
}

/// The one place that writes a command: `tasqx <verb> <tasks> <words> <flags>`.
pub(crate) fn command(verb: &str, tasks: &[String], words: &[String], flags: &[Flag]) -> String {
    let mut out = format!("tasqx {verb}");
    for word in tasks.iter().chain(words) {
        out.push_str(&format!(" {}", quoted(word)));
    }
    out + &flags_text(flags)
}

/// `flags` with a space before each.
pub(crate) fn flags_text(flags: &[Flag]) -> String {
    let one = |(flag, value): &Flag| match value {
        // Without the `=`, clap can read `-1d` as a flag.
        Some(value) if value.starts_with('-') => format!(" --{flag}={}", quoted(value)),
        Some(value) => format!(" --{flag} {}", quoted(value)),
        None => format!(" --{flag}"),
    };
    flags.iter().map(one).collect()
}

/// `word` as a shell takes it back.
fn quoted(word: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "-_./:@+,".contains(c);
    if !word.is_empty() && word.chars().all(plain) {
        return word.to_string();
    }
    // Inside double quotes a shell still reads these.
    match word.contains(['"', '$', '`', '!', '\\']) {
        true => format!("'{}'", word.replace('\'', r"'\''")),
        false => format!("\"{word}\""),
    }
}

pub(crate) fn is_filter(word: &str) -> bool {
    word.contains(':') || word.starts_with(['+', '@'])
}

/// A filter where the tasks belong. The command after it needs the numbers that
/// only the list can give, so that part is in words.
pub(crate) fn no_filter(filter: &[String], change: &[Flag]) -> ApiError {
    let change = match change {
        [] => String::new(),
        flags => format!(", and make the change with{}", flags_text(flags)),
    };
    ApiError::bad_request(format!(
        "a filter cannot choose the tasks here — `{}` shows their numbers. Put those in its \
         place{change}",
        command("list", &[], filter, &[])
    ))
}

/// A word that is only the beginning of an id. It could be a tag or a title, so
/// it is not taken for the task without asking.
pub(crate) fn whole_id(picked: &Picked, meant: &str) -> Result<(), ApiError> {
    match &picked.short_id {
        Some(word) => Err(ApiError::bad_request(format!(
            "`{word}` is the beginning of the id of a task — name the task by its number: \
             `{meant}`"
        ))),
        None => Ok(()),
    }
}
