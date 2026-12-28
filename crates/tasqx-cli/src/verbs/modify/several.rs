//! What `tasqx modify` refuses when it is given several tasks, each time with
//! the whole command that does what was meant.

use tasqx_core::{datetime, ApiError};

use super::Asked;
use crate::now_ts;
use crate::verbs::bulk::quoted;

/// Refuse what several tasks cannot take. `extra` is what stood after the first
/// number: numbers, and then words that are a title or inline changes.
pub(super) fn refuse_for_several(
    asked: &Asked,
    tasks: &[String],
    extra: (&[String], &[String]),
) -> Result<(), ApiError> {
    let (numbers, words) = extra;
    let refs = tasks.join(" ");
    let flags = flags_of(asked);
    if !asked.parsed.title.is_empty() {
        let title = format!("{} {}", numbers.join(" "), asked.parsed.title);
        return Err(ApiError::bad_request(format!(
            "several tasks cannot get the same title — to give #{} this one, put it in quotes: \
             `tasqx modify {} {}{flags}`",
            tasks[0],
            tasks[0],
            quoted(&title)
        )));
    }
    if let Some(due) = asked.parsed.due.as_deref().filter(|d| is_signed(d)) {
        let day = datetime::parse_when(due, now_ts())?;
        let day = day.trim_end_matches("T00:00:00Z");
        let same = flags.replacen(
            &format!("--due {}", quoted(due)),
            &format!("--due {day}"),
            1,
        );
        return Err(ApiError::bad_request(format!(
            "`{due}` counts from today and not from the date of each task, so all of them would \
             get the same one — if that is what you want: `tasqx modify {refs}{same}`"
        )));
    }
    if let Some(rev) = asked.expected_rev {
        let flags = flags.replacen(&format!(" --expected-rev {rev}"), "", 1);
        return Err(ApiError::bad_request(format!(
            "one --expected-rev cannot fit several tasks — leave it out: \
             `tasqx modify {refs}{flags}`, or change the tasks one at a time"
        )));
    }
    if !words.is_empty() {
        return Err(ApiError::bad_request(format!(
            "with several tasks the change is made with flags: `tasqx modify {refs}{flags}`"
        )));
    }
    Ok(())
}

fn is_signed(due: &str) -> bool {
    due.trim().starts_with(['+', '-'])
}

/// Everything `asked` changes, as flags with a space before each.
pub(super) fn flags_of(asked: &Asked) -> String {
    let p = &asked.parsed;
    let number = |n: Option<i64>| n.map(|n| n.to_string());
    let tags = p.tags.iter().map(|t| ("tag", Some(t.clone())));
    let clear = asked.clear.iter().map(|f| ("clear", Some(f.clone())));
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
    let mut out = String::new();
    for (flag, value) in fields.into_iter().chain(tags).chain(clear) {
        if let Some(value) = value {
            out.push_str(&format!(" --{flag} {}", quoted(&value)));
        }
    }
    if asked.force_claim {
        out.push_str(" --force-claim");
    }
    out
}
