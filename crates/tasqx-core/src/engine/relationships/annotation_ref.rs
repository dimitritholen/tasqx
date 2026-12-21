//! Which annotation a call names: a full id, a prefix of one or a position.

use super::*;

/// The first few words of a body, for naming a row in a refusal.
pub(super) fn first_words(body: &str) -> String {
    let words: Vec<&str> = body.split_whitespace().collect();
    match words.len() {
        0..=6 => words.join(" "),
        _ => format!("{} …", words[..6].join(" ")),
    }
}

/// The shortest id prefix `annotation_id_on` accepts (D211). Shorter hex is
/// refused rather than guessed at: a position is the short form.
const MIN_ANNOTATION_PREFIX: usize = 8;

/// Resolve the `annotation_id` param (D211) to a full annotation id on `task`.
///
/// Three spellings: the full id, a unique prefix of at least
/// [`MIN_ANNOTATION_PREFIX`] hex characters, or a 1-based position among the
/// task's live notes, oldest first, as `tasqx show` numbers them (a JSON
/// integer or a string of fewer than eight digits). Anything else is returned
/// as given, so the caller's own not-found message (and the "already removed"
/// one, which needs the tombstone row) still speaks for it.
///
/// UUIDv7 ids lead with a millisecond clock, so two notes written within about
/// a minute share their first eight characters; the conflict lists the
/// candidates with their positions for exactly that case.
pub(super) fn annotation_id_on(
    conn: &Connection,
    task: &Task,
    p: &Value,
) -> Result<String, ApiError> {
    let given = match p.get("annotation_id") {
        Some(Value::Number(n)) => n.to_string(),
        _ => req_str(p, "annotation_id")?,
    };
    let is_position =
        given.len() < MIN_ANNOTATION_PREFIX && given.bytes().all(|b| b.is_ascii_digit());
    let mut live = conn.prepare(
        "SELECT id, body FROM annotations WHERE task_id = ?1 AND removed IS NULL ORDER BY id",
    )?;
    let live: Vec<(String, String)> = live
        .query_map(params![task.id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    if is_position {
        let n: usize = given.parse().unwrap_or(0);
        if n == 0 {
            return Err(ApiError::bad_request(
                "an annotation position is 1-based, as `tasqx show` numbers the notes",
            ));
        }
        return live.get(n - 1).map(|(id, _)| id.clone()).ok_or_else(|| {
            ApiError::not_found(
                format!(
                    "#{} has no annotation at position {n}; it has {} — nothing was changed.",
                    task.short_id,
                    live.len()
                ),
                None,
            )
        });
    }
    let hexish = given.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
    if !hexish || given.len() >= 36 {
        return Ok(given);
    }
    if given.len() < MIN_ANNOTATION_PREFIX {
        return Err(ApiError::bad_request(format!(
            "an annotation id prefix needs at least {MIN_ANNOTATION_PREFIX} characters (got {}); \
             use the full id or the note's position on #{}",
            given.len(),
            task.short_id
        )));
    }
    // Removed notes count too, so a prefix of a scrubbed note reaches the
    // "already removed" answer instead of reading as a typo.
    let mut all = conn.prepare(
        "SELECT id FROM annotations WHERE task_id = ?1 AND substr(id, 1, ?2) = ?3 ORDER BY id",
    )?;
    let hits: Vec<String> = all
        .query_map(params![task.id, given.len() as i64, given], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    match hits.as_slice() {
        [] => Ok(given),
        [one] => Ok(one.clone()),
        many => {
            let listed: Vec<String> = many
                .iter()
                .map(|id| match live.iter().position(|(l, _)| l == id) {
                    Some(i) => format!("[{}] {id} \"{}\"", i + 1, first_words(&live[i].1)),
                    None => format!("{id} (removed)"),
                })
                .collect();
            Err(ApiError::conflict(format!(
                "{given} is the start of {} annotations on #{}: {} — name one by its full id \
                 or its position.",
                many.len(),
                task.short_id,
                listed.join(", ")
            )))
        }
    }
}
