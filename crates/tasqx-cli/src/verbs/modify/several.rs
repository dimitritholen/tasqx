//! What `tasqx modify` refuses because of the tasks it is given, each time with
//! the whole command that does what was meant.

use tasqx_core::{datetime, ApiError};

use super::Asked;
use crate::now_ts;
use crate::verbs::bulk::pick::{after_the_first, Picked};
use crate::verbs::bulk::suggest::{command, Flag};

/// The words of a `modify`, and what they came to.
pub(super) struct Typed<'a> {
    pub(super) words: &'a [String],
    pub(super) picked: &'a Picked,
    /// How many of `words` stand before the first flag.
    pub(super) together: usize,
}

impl Typed<'_> {
    /// Whether more than one task is named, the same one twice also.
    pub(super) fn several(&self) -> bool {
        self.picked.typed.len() > 1
    }
}

/// Refuse what these tasks cannot take, or what may not have been meant as one.
/// `flags` are all that `asked` had before it was read.
pub(super) fn refuse(typed: &Typed, asked: &Asked, flags: &[Flag]) -> Result<(), ApiError> {
    let title = asked.parsed.title.as_str();
    let tasks = typed.picked.tasks();
    if typed.several() && !title.is_empty() {
        let first = &tasks[..1];
        let mut words = after_the_first(&typed.words[0]);
        words.extend_from_slice(&typed.words[1..typed.picked.taken]);
        words.push(title.to_string());
        return Err(ApiError::bad_request(format!(
            "a title is for one task, and more are named here — to give #{} this one, put it in \
             quotes: `{}`",
            first[0],
            command("modify", first, &[words.join(" ")], flags)
        )));
    }
    let mut why = reasons(typed);
    let mut flags = flags.to_vec();
    if tasks.len() > 1 {
        why.extend(for_one_task(&mut flags)?);
    }
    if why.is_empty() {
        return Ok(());
    }
    let why = why.join("; ");
    if flags.is_empty() && title.is_empty() {
        return Err(ApiError::bad_request(format!(
            "{why}. Without that nothing is left to change — name the tasks by their numbers, and \
             make the change with a flag"
        )));
    }
    let title: Vec<_> = (!title.is_empty())
        .then(|| title.to_string())
        .into_iter()
        .collect();
    let meant = command("modify", &tasks, &title, &flags);
    Err(ApiError::bad_request(format!("{why}: `{meant}`")))
}

/// What is wrong with the words themselves.
fn reasons(typed: &Typed) -> Vec<String> {
    let mut why = Vec::new();
    if let Some(word) = &typed.picked.short_id {
        why.push(format!(
            "`{word}` is the beginning of the id of a task — name the task by its number"
        ));
    }
    if !typed.several() {
        return why;
    }
    if typed.picked.taken > typed.together {
        why.push(
            "a number after a flag can be a task or a slip — put the numbers together".to_string(),
        );
    }
    if typed.picked.taken < typed.words.len() {
        why.push("with several tasks the change is made with flags".to_string());
    }
    why
}

/// Take out of `flags` what only one task can have, and say why.
pub(super) fn for_one_task(flags: &mut Vec<Flag>) -> Result<Vec<String>, ApiError> {
    let mut why = Vec::new();
    for (flag, value) in flags.iter_mut() {
        let Some(due) = value
            .as_mut()
            .filter(|d| flag == "due" && datetime::has_sign(d))
        else {
            continue;
        };
        why.push(format!(
            "`{due}` counts from today and not from the date of each task, so all of them would \
             get the same one"
        ));
        let day = datetime::parse_when(due, now_ts())?;
        *due = day.trim_end_matches("T00:00:00Z").to_string();
    }
    if flags.iter().any(|(flag, _)| flag == "expected-rev") {
        why.push("one --expected-rev cannot fit several tasks".to_string());
    }
    if flags.iter().any(|(flag, _)| is_claim(flag)) {
        why.push("--holder and --force-claim are for one task".to_string());
    }
    flags.retain(|(flag, _)| flag != "expected-rev" && !is_claim(flag));
    Ok(why)
}

fn is_claim(flag: &str) -> bool {
    matches!(flag, "holder" | "force-claim")
}

/// Everything `asked` has but its title, as flags.
pub(super) fn flags_of(asked: &Asked) -> Vec<Flag> {
    let p = &asked.parsed;
    let number = |n: Option<i64>| n.map(|n| n.to_string());
    let fields = [
        ("project", p.project.clone()),
        ("priority", p.priority.clone()),
        ("due", p.due.clone()),
        ("scheduled", p.scheduled.clone()),
        ("wait", p.wait.clone()),
        ("repeat", p.recurrence.clone()),
        ("remind", p.remind.clone()),
        ("estimate", p.estimate.clone()),
        ("tracked", p.tracked.clone()),
        ("budget-tokens", number(p.budget_tokens)),
        ("expected-rev", number(asked.expected_rev)),
        ("holder", asked.holder.clone()),
    ];
    let tags = p.tags.iter().map(|t| ("tag", Some(t.clone())));
    let clear = asked.clear.iter().map(|f| ("clear", Some(f.clone())));
    let given = fields.into_iter().filter(|(_, value)| value.is_some());
    let force = asked.force_claim.then_some(("force-claim", None));
    let all = given.chain(tags).chain(clear).chain(force);
    all.map(|(flag, value)| (flag.to_string(), value)).collect()
}
