//! What `tasqx modify` refuses because of the tasks it is given.

use tasqx_core::{datetime, ApiError};

use super::Asked;
use crate::now_ts;
use crate::verbs::bulk::choose::{filter_of, Choice};
use crate::verbs::bulk::pick::{after_the_first, range, Picked};
use crate::verbs::bulk::suggest::{command, filtered, Flag};

/// The words of a `modify`, and what they came to.
pub(super) struct Typed<'a> {
    pub(super) words: &'a [String],
    pub(super) picked: &'a Picked,
    /// How many of `words` stand before the first flag.
    pub(super) together: usize,
}

impl Typed<'_> {
    /// Whether more than one task can be meant, the same one twice also.
    pub(super) fn several(&self) -> bool {
        self.picked.none || self.picked.has_range() || self.picked.typed.len() > 1
    }
}

/// Refuse what these tasks cannot take, or what may not have been meant as one.
/// `flags` are all that `asked` had before it was read. The answer is the filter,
/// when one chooses the tasks.
pub(super) fn refuse(
    typed: &Typed,
    asked: &Asked,
    flags: &[Flag],
) -> Result<Option<Choice>, ApiError> {
    if !typed.several() {
        return Ok(None);
    }
    if typed.picked.none {
        let filter = filter_of(typed.words)?;
        let mut flags = flags.to_vec();
        let why = for_one_task(&mut flags)?;
        let meant = filtered("modify", typed.words, &flags);
        return refuse_for(why, &flags, &meant).map(|()| Some(filter));
    }
    let title = asked.parsed.title.as_str();
    let tasks = typed.picked.tasks();
    if !title.is_empty() {
        let mut words = after_the_first(&typed.words[0]);
        words.extend_from_slice(&typed.words[1..typed.picked.taken]);
        words.push(title.to_string());
        let meant = match range(&tasks[0]) {
            Some(_) => String::new(),
            None => command("modify", &tasks[..1], &[words.join(" ")], flags),
        };
        return Err(ApiError::bad_request(format!(
            "a title is for one task, and more are named here — a title that starts with a \
             number goes in double quotes{meant}"
        )));
    }
    let mut why = reasons(typed);
    let mut flags = flags.to_vec();
    if tasks.len() > 1 || typed.picked.has_range() {
        why.extend(for_one_task(&mut flags)?);
    }
    let meant = command("modify", &tasks, &[], &flags);
    refuse_for(why, &flags, &meant).map(|()| None)
}

pub(super) fn nothing_to_change(filter: bool, several: bool) -> ApiError {
    ApiError::bad_request(match several {
        _ if filter => {
            "modify needs something to change — all these words are the filter, so that is a flag, \
             as `--priority H` or `--tag urgent`"
        }
        true => {
            "modify needs something to change — with several tasks that is a flag, as \
             `--priority H`. If the numbers after the first are its new title, add a word and put \
             it in quotes"
        }
        false => {
            "modify needs something to change — a title, inline sugar (due:friday, !high, \
             +tag, est:4h), a flag, or --clear <field>"
        }
    })
}

/// Refuse for the reasons in `why`. `flags` are those that stay in `meant`.
fn refuse_for(why: Vec<String>, flags: &[Flag], meant: &str) -> Result<(), ApiError> {
    if why.is_empty() {
        return Ok(());
    }
    let meant = match flags.iter().all(|(flag, _)| flag == "yes") {
        true => ". Without that nothing is left to change",
        false => meant,
    };
    Err(ApiError::bad_request(format!("{}{meant}", why.join("; "))))
}

/// What is wrong with the words themselves.
fn reasons(typed: &Typed) -> Vec<String> {
    let mut why = Vec::new();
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
fn for_one_task(flags: &mut Vec<Flag>) -> Result<Vec<String>, ApiError> {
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
             get the same one — `--move-due` moves each from its own date, or name the day \
             itself if one day for all is meant"
        ));
        let day = datetime::parse_when(due, now_ts())?;
        *due = day.trim_end_matches("T00:00:00Z").to_string();
    }
    if flags.iter().any(|(flag, _)| flag == "expected-rev") {
        why.push("one --expected-rev cannot fit several tasks, so leave it out".to_string());
    }
    if flags.iter().any(|(flag, _)| is_claim(flag)) {
        why.push("--holder and --force-claim are for one task, so leave them out".to_string());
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
        ("move-due", asked.move_due.clone()),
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
