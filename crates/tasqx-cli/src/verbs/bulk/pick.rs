//! Which of the words of a command are tasks. `done`, `cancel`, `tag`, `untag`
//! and `modify` all read them here.

use serde_json::{json, Value};
use tasqx_core::ApiError;

use crate::backend::Backend;
use crate::render::is_uuid;
use crate::sugar;

/// The tasks at the front of a command's words.
pub(crate) struct Picked {
    /// Every task as it was named, so one named twice is here twice.
    pub(crate) typed: Vec<String>,
    /// How many words that were.
    pub(crate) taken: usize,
    /// The first word that is only the beginning of an id. `typed` has the
    /// number of its task.
    pub(crate) short_id: Option<String>,
}

impl Picked {
    pub(crate) fn tasks(&self) -> Vec<String> {
        let mut tasks: Vec<String> = Vec::new();
        for one in &self.typed {
            if !tasks.contains(one) {
                tasks.push(one.clone());
            }
        }
        tasks
    }
}

/// Read tasks until the first word that names none: a number, several as `1,3`,
/// or an id. The first word always stands for a task, whatever it holds: the
/// core refuses it when it names none.
pub(crate) fn pick(be: &mut Backend, words: &[String]) -> Result<Picked, ApiError> {
    let mut picked = Picked {
        typed: Vec::new(),
        taken: 0,
        short_id: None,
    };
    for (i, word) in words.iter().enumerate() {
        let plain = match i {
            // `+2` names a task here and a tag everywhere after it.
            0 => word
                .strip_prefix('+')
                .filter(|n| is_number(n))
                .unwrap_or(word),
            _ => word,
        };
        if let Some(named) = named(plain) {
            picked.typed.extend(named);
        } else if let Some(number) = task_beginning_with(be, word)? {
            picked.typed.push(number.to_string());
            picked.short_id.get_or_insert_with(|| word.clone());
        } else if i == 0 {
            picked.typed.push(word.clone());
        } else {
            break;
        }
        picked.taken += 1;
    }
    Ok(picked)
}

/// The tasks one word names by itself.
fn named(word: &str) -> Option<Vec<String>> {
    // One with a space in it was quoted, so it is a title.
    if word.contains(char::is_whitespace) {
        return None;
    }
    if is_uuid(word) {
        return Some(vec![word.to_string()]);
    }
    let bare = |n: &str| n.parse::<i64>().map_or(n.to_string(), |n| n.to_string());
    let numbers = sugar::task_numbers(word)?;
    Some(numbers.into_iter().map(bare).collect())
}

fn is_number(word: &str) -> bool {
    !word.is_empty() && word.chars().all(|c| c.is_ascii_digit())
}

/// The task whose id begins with `word`, when `word` can be such a beginning.
fn task_beginning_with(be: &mut Backend, word: &str) -> Result<Option<i64>, ApiError> {
    const PAGE: usize = 10_000;
    let hex = |text: &str| text.replace('-', "").to_ascii_lowercase();
    let start = hex(word);
    if start.len() < 8 || !start.chars().all(|c| c.is_ascii_hexdigit()) {
        return Ok(None);
    }
    let mut found = Vec::new();
    for page in 0.. {
        let ask = json!({ "fields": ["id", "short_id"], "limit": PAGE, "offset": page * PAGE });
        let listed = be.call("task.list", &ask)?;
        let rows = listed["tasks"].as_array().map_or(&[][..], Vec::as_slice);
        let is_it = |row: &&Value| {
            row["id"]
                .as_str()
                .is_some_and(|id| hex(id).starts_with(&start))
        };
        found.extend(
            rows.iter()
                .filter(is_it)
                .filter_map(|row| row["short_id"].as_i64()),
        );
        if rows.len() < PAGE {
            break;
        }
    }
    match found[..] {
        [] => Ok(None),
        [one] => Ok(Some(one)),
        // Tasks made in the same minute have ids that begin alike.
        _ => Err(ApiError::bad_request(format!(
            "the ids of {} tasks begin with `{word}`, one of them #{} — name the task by its \
             number",
            found.len(),
            found[0]
        ))),
    }
}
