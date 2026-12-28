//! Which of the words of a command are tasks. `done`, `cancel`, `tag`, `untag`
//! and `modify` all read them here.

use serde_json::{json, Value};
use tasqx_core::ApiError;

use crate::backend::Backend;
use crate::render::is_uuid;

/// The tasks at the front of a command's words.
pub(crate) struct Picked {
    /// Every task as it was named, so one named twice is here twice.
    pub(crate) typed: Vec<String>,
    /// How many words that were.
    pub(crate) taken: usize,
    /// The first word is no task.
    pub(crate) none: bool,
}

impl Picked {
    pub(crate) fn has_range(&self) -> bool {
        self.typed.iter().any(|task| range(task).is_some())
    }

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
/// or a full id. The first word always stands for a task, whatever it holds: the
/// core refuses it when it names none. An id in any other place, or only the
/// beginning of one, is refused: it would become a tag or a title. With `ranges`,
/// `3-6` is read too, and stays one entry.
pub(crate) fn pick(be: &mut Backend, words: &[String], ranges: bool) -> Result<Picked, ApiError> {
    let mut picked = Picked {
        typed: Vec::new(),
        taken: 0,
        none: false,
    };
    let mut others = Vec::new();
    for (i, word) in words.iter().enumerate() {
        let plain = match i {
            // `+2` names a task here and a tag everywhere after it.
            0 => word
                .strip_prefix('+')
                .filter(|n| is_number(n))
                .unwrap_or(word),
            _ => word,
        };
        match named(plain) {
            Some(named)
                if picked.taken == i
                    && (ranges || !named.iter().any(|one| range(one).is_some())) =>
            {
                picked.typed.extend(named);
                picked.taken += 1;
            }
            _ => others.push(word.as_str()),
        }
        if i == 0 && picked.taken == 0 {
            picked.typed.push(word.clone());
            picked.taken = 1;
            picked.none = true;
        }
    }
    no_id_in(be, &others)?;
    let mut read = picked.typed.iter().filter_map(|task| range(task));
    if read.any(|(from, to)| from > to) {
        return Err(ApiError::bad_request(
            "a range goes from the lowest number to the highest, as `3-6`",
        ));
    }
    Ok(picked)
}

/// How many of `words` are tasks by themselves, without a look in the store.
pub(crate) fn tasks_in_front(words: &[String]) -> usize {
    words.iter().take_while(|w| named(w).is_some()).count()
}

/// The numbers in `word`, but for the first.
pub(crate) fn after_the_first(word: &str) -> Vec<String> {
    named(word).map_or(Vec::new(), |all| all[1..].to_vec())
}

/// The tasks one word names by itself.
fn named(word: &str) -> Option<Vec<String>> {
    // One with a space in it was quoted, so it is a title.
    if word.contains(char::is_whitespace) {
        return None;
    }
    let one = |part: &str| match part.strip_prefix('#').unwrap_or(part) {
        number if is_number(number) => Some(
            number
                .parse::<i64>()
                .map_or(number.into(), |n| n.to_string()),
        ),
        id if is_uuid(id) => Some(id.to_string()),
        other => {
            let (from, to) = range(&other.replace('#', ""))?;
            Some(format!("{from}-{to}"))
        }
    };
    let parts = word.split(',').filter(|part| !part.is_empty());
    let tasks = parts.map(one).collect::<Option<Vec<_>>>()?;
    (!tasks.is_empty()).then_some(tasks)
}

/// The first and the last number of a `task` that is a range. Eight digits before
/// a dash are how an id begins.
pub(crate) fn range(task: &str) -> Option<(i64, i64)> {
    let (from, to) = task.split_once('-')?;
    let plain = is_number(from) && is_number(to) && from.len() < 8;
    plain.then_some((from.parse().ok()?, to.parse().ok()?))
}

pub(crate) fn is_task(word: &str) -> bool {
    named(word).is_some()
}

fn is_number(word: &str) -> bool {
    !word.is_empty() && word.chars().all(|c| c.is_ascii_digit())
}

/// Refuse `words` when an id of a task is in one of them, or the beginning of
/// one. One with a space in it was quoted, so it is a title.
fn no_id_in(be: &mut Backend, words: &[&str]) -> Result<(), ApiError> {
    let words = words.iter().filter(|w| !w.contains(char::is_whitespace));
    let parts = words.flat_map(|word| word.split(','));
    let parts = parts.map(|part| part.trim_start_matches(['+', '#']));
    let ids: Vec<_> = parts.filter_map(|p| Some((p, id_digits(p)?))).collect();
    if ids.is_empty() {
        return Ok(());
    }
    let tasks = every_task(be)?;
    for (part, digits) in ids {
        let mut found = tasks.iter().filter(|(id, _)| id.starts_with(&digits));
        let Some((_, number)) = found.next() else {
            continue;
        };
        let what = match (digits.len(), found.count()) {
            (32, _) => format!("`{part}` is the id of task #{number}"),
            (_, 0) => format!("`{part}` is the beginning of the id of task #{number}"),
            (_, more) => format!(
                "the ids of {} tasks begin with `{part}`, #{number} is one of them",
                more + 1
            ),
        };
        return Err(ApiError::bad_request(format!(
            "{what} — name a task by its number, together with the others at the front"
        )));
    }
    Ok(())
}

/// The digits of `part` when it is an id or the beginning of one: eight or more,
/// with no dashes or with them where an id has them.
fn id_digits(part: &str) -> Option<String> {
    let dashes = |(i, c): (usize, char)| (c == '-') == [8, 13, 18, 23].contains(&i);
    let shaped = !part.contains('-') || part.char_indices().all(dashes);
    let digits = part.replace('-', "").to_ascii_lowercase();
    let hex = digits.chars().all(|c| c.is_ascii_hexdigit());
    (shaped && hex && (8..=32).contains(&digits.len())).then_some(digits)
}

/// The digits of the id of every task, and its number.
fn every_task(be: &mut Backend) -> Result<Vec<(String, i64)>, ApiError> {
    const PAGE: usize = 10_000;
    let mut all = Vec::new();
    for page in 0.. {
        let ask = json!({ "fields": ["id", "short_id"], "limit": PAGE, "offset": page * PAGE });
        let listed = be.call("task.list", &ask)?;
        let rows = listed["tasks"].as_array().map_or(&[][..], Vec::as_slice);
        let task = |row: &Value| {
            let id = row["id"].as_str()?.replace('-', "");
            Some((id.to_ascii_lowercase(), row["short_id"].as_i64()?))
        };
        all.extend(rows.iter().filter_map(task));
        if rows.len() < PAGE {
            break;
        }
    }
    Ok(all)
}
