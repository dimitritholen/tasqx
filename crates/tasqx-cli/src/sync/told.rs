//! The words that a sync which nobody watches ends in: they are kept in a file
//! and sent to clients, so no secret may be in them (D366, D379).

use std::path::Path;

use serde_json::Value;
use tasqx_core::ApiError;

use super::connector::{without_secrets, R2_SECRET_ENV};
use super::state::{key_path, read_key, read_state, state_path};
use crate::render::san;

/// A file of settings is small. What is larger is something else.
const SETTINGS_AT_MOST: u64 = 64 * 1024;

/// A shorter word of a setting is as likely part of an ordinary sentence.
const WORD_AT_LEAST: usize = 12;

/// `error` without the secrets that can be in its text.
pub(super) fn error_told(store: &Path, error: ApiError) -> ApiError {
    let message = told(store, &error.message);
    ApiError { message, ..error }
}

/// `message` without them, line by line: the way out of two passphrases is a
/// list.
pub(super) fn told(store: &Path, message: &str) -> String {
    let secrets = secrets(store);
    let secrets: Vec<&str> = secrets.iter().map(String::as_str).collect();
    let lines = message.lines().map(|line| {
        let indent = line.len() - line.trim_start().len();
        format!(
            "{}{}",
            &line[..indent],
            without_secrets(line.trim(), &secrets)
        )
    });
    lines.map(|line| san(&line)).collect::<Vec<_>>().join("\n")
}

/// The secrets that this process can know: the one of R2 in the environment,
/// the passphrase, and what another connector than ours keeps in its folder.
fn secrets(store: &Path) -> Vec<String> {
    let secret = std::env::var(R2_SECRET_ENV).ok();
    let passphrase = read_key(&key_path(store)).ok().flatten();
    let known = secret.into_iter().chain(passphrase);
    let known = known.filter(|s| !s.trim().is_empty());
    known.chain(settings_of_a_stranger(store)).collect()
}

/// Every setting of a connector that is not one of ours, whole and its longer
/// words. Which of them is secret only that connector knows, and one like it can
/// have a token in an address. `dir` and `r2` keep none there (D199).
fn settings_of_a_stranger(store: &Path) -> Vec<String> {
    let Ok(Some(state)) = read_state(&state_path(store)) else {
        return Vec::new();
    };
    if [super::asking::DIR, super::asking::R2].contains(&state.connector.as_str()) {
        return Vec::new();
    }
    let Ok(files) = state.dir(store).map(std::fs::read_dir) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for file in files.into_iter().flatten().flatten() {
        let is_small = |file: std::fs::Metadata| file.is_file() && file.len() <= SETTINGS_AT_MOST;
        if !file.metadata().is_ok_and(is_small) {
            continue;
        }
        let text = std::fs::read_to_string(file.path()).unwrap_or_default();
        match serde_json::from_str(&text) {
            Ok(json) => texts(&json, &mut found),
            Err(_) => found.extend(text.lines().map(str::to_string)),
        }
    }
    let words = found.iter().flat_map(|text| words(text));
    let words: Vec<String> = words.map(str::to_string).collect();
    found.retain(|text| text.chars().count() >= 4);
    found.extend(words);
    found
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    let ends = |c: char| c.is_whitespace() || "\"',;:/\\@?&=".contains(c);
    text.split(ends)
        .filter(|word| word.chars().count() >= WORD_AT_LEAST)
}

fn texts(json: &Value, found: &mut Vec<String>) {
    match json {
        Value::String(text) => found.push(text.clone()),
        Value::Array(all) => all.iter().for_each(|one| texts(one, found)),
        Value::Object(all) => all.values().for_each(|one| texts(one, found)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::tests::scratch;

    /// Task #121: tasqx cannot know which setting of a connector is a secret.
    #[test]
    fn a_connector_that_tasqx_does_not_know_has_all_its_settings_hidden() {
        let store = scratch("told-stranger").join("tasks.db");
        let dir = store.with_file_name("tasks.db.sync.remotes").join("git");
        std::fs::create_dir_all(&dir).unwrap();
        let state = r#"{"own_connector":"git","setup":"an id"}"#;
        std::fs::write(state_path(&store), state).unwrap();
        let config =
            r#"{"url":"https://me:glpat-0123456789ab@host/x.git","deep":[{"pin":"9x7y"}]}"#;
        std::fs::write(dir.join("config.json"), config).unwrap();
        std::fs::write(dir.join("credentials"), "password=hunter2hunter2\n").unwrap();
        let said = "cannot reach https://me:glpat-0123456789ab@host/x.git (glpat-0123456789ab, \
                    hunter2hunter2, 9x7y) on host";
        assert_eq!(
            told(&store, said),
            "cannot reach [hidden] ([hidden], [hidden], [hidden]) on host"
        );
    }
}
