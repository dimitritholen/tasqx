//! The command that a refusal names. It is only written when every part of it is
//! so plain that each shell and tasqx itself read it back as it stands. The
//! refusal says in words what to do, with or without it.

use serde_json::Value;
use tasqx_core::ApiError;

use crate::sugar::{self, ParseContext};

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

/// `: `tasqx <verb> <tasks> <texts> <flags>``, or nothing when a part of it is
/// not plain. `texts` are tags or a title.
pub(crate) fn command(verb: &str, tasks: &[String], texts: &[String], flags: &[Flag]) -> String {
    let number = |task: &String| task.chars().all(|c| c.is_ascii_digit());
    let tasks = tasks.iter().map(|t| number(t).then(|| t.clone()));
    let texts = texts.iter().map(|text| plain_text(text));
    written(verb, tasks.chain(texts), flags)
}

/// [`command`] with a filter for the tasks.
pub(crate) fn filtered(verb: &str, filter: &[String], flags: &[Flag]) -> String {
    let words = filter.iter();
    let words = words.map(|word| is_plain(word).then(|| word.clone()));
    written(verb, words, flags)
}

fn written(verb: &str, words: impl Iterator<Item = Option<String>>, flags: &[Flag]) -> String {
    let flags = flags.iter().map(|(flag, value)| match value {
        None => Some(format!("--{flag}")),
        Some(value) => is_plain(value).then(|| format!("--{flag} {value}")),
    });
    let parts: Option<Vec<String>> = words.chain(flags).collect();
    match parts.filter(|_| same_store(std::env::args())) {
        Some(parts) => format!(": `tasqx {verb} {}`", parts.join(" ")),
        None => String::new(),
    }
}

/// Whether a command without the globals of this one goes to the same store, and
/// reads its words alike: after `--` a flag is a word.
fn same_store(mut args: impl Iterator<Item = String>) -> bool {
    !args.any(|arg| arg == "--" || arg == "--no-daemon" || arg.starts_with("--socket"))
}

fn is_plain(value: &str) -> bool {
    let plain = |c: char| c.is_alphanumeric() || "._:-+/".contains(c);
    !value.is_empty() && !value.starts_with('-') && value.chars().all(plain)
}

/// `text` as it is typed, when nothing in it means something else to a shell or
/// to tasqx.
fn plain_text(text: &str) -> Option<String> {
    let digits = text.strip_prefix('+').unwrap_or_default();
    if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
        return Some(text.to_string());
    }
    let plain = |c: char| c.is_alphanumeric() || " ,.:?_-".contains(c);
    if text.trim().is_empty() || text.starts_with('-') || !text.chars().all(plain) {
        return None;
    }
    let words = [text.to_string()];
    let read = sugar::parse_add(&words, sugar::AddFlags::default(), ParseContext::Modify);
    let same = read.is_ok_and(|read| read.title == text);
    same.then(|| match text.contains(|c: char| " ,?".contains(c)) {
        true => format!("\"{text}\""),
        false => text.to_string(),
    })
}

/// A filter where the tasks belong.
pub(crate) fn no_filter(filter: &[String]) -> ApiError {
    let list = match filter.iter().all(|word| is_plain(word)) && same_store(std::env::args()) {
        true => format!(", which `tasqx list {}` shows", filter.join(" ")),
        false => String::new(),
    };
    ApiError::bad_request(format!(
        "a filter cannot choose the tasks here — put their numbers in its place{list}"
    ))
}

pub(crate) fn is_filter(word: &str) -> bool {
    word.contains(':') || word.starts_with(['+', '@'])
}

#[cfg(test)]
mod tests;
