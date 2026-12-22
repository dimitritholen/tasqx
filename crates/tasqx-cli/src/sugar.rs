//! Inline capture sugar for `tasqx add` / `modify` (DESIGN.md §5, §10).
//!
//! Extracts structured fields from the free-text title, leaving the remaining
//! words as the title:
//!  * `+tag` — stored lowercased by the core; a tag containing whitespace
//!    (`+"needs paint"`) is split out whole here and then refused there (D172).
//!  * `project:<name>` / `proj:<name>`
//!  * `!<prio>` (`!high`, `!h`)
//!  * date keys `due:` / `scheduled:` / `wait:` — values are **natural-language
//!    date expressions** resolved later by [`tasqx_core::datetime`]; quote to
//!    include spaces, e.g. `due:"in 3 days"` or `due:friday`.
//!  * recurrence keys `repeat:` — a D2 rule string, e.g. `repeat:"every 3 days"`
//!    — and `every:`, which takes what follows `every`, e.g. `every:mon,wed,fri`.
//!  * reminder key `remind:` — either a `due`-anchored offset (`remind:-1h`,
//!    `remind:-30m`) or an absolute date expression (`remind:"friday 9am"`).
//!    §9's quiet-by-default rule means this key is the *only* thing that puts a
//!    task on the reminder heap.
//!  * estimate keys `est:` / `estimate:` — a human duration (`est:4h`,
//!    `est:1h30m`), resolved by [`tasqx_core::datetime::parse_duration`].
//!
//! Quoting is ONE rule, not a write-side dialect: this module splits with
//! [`tasqx_core::filter::split_words`], the scanner the read-side grammar
//! documents and owns. So `\"` is a literal quote and `\\` a literal backslash
//! here exactly as in a filter, an unterminated quote is refused here exactly as
//! there, and any value `filter::quote` can emit is a value `add` can type.
//! Before they shared a scanner they disagreed: `add '+say"hi'` stored the tag
//! `sayhi` under a zero exit code, and a value containing a quote could not be
//! written at all — which made the escape the read side documents unmatchable.
//!
//! Two spellings reach the same value, as on the read side: the shell-stripped
//! `project:"Home Renovation"` (the shell eats the quotes and the argument
//! boundary tells us it is one value) and the literal `project:"Home
//! Renovation"` passed through intact. The one value that cannot use the first
//! spelling is one containing a `"` — an element carrying a literal quote goes
//! to the scanner on both sides, so `project:'My "Big" Project'` is three tokens
//! on both. Its spelling is the escaped one, `project:"My \"Big\" Project"`, and
//! that is the same on both sides too.
//!
//! A key needs a value to be a key, and its colon must stand alone. `due:` with
//! nothing after it is the word `due:`, and `recur::advance_once` is a Rust
//! path, not the recurrence rule `:advance_once` — every one of these keys is
//! also a plausible first segment of a module path, which is the vocabulary this
//! project's own tasks are written in. A `+` naming no tag is likewise the
//! character `+`, as in `Display + Error`. Sugar that declines a token LEAVES
//! it, in the title, spelled as typed; it never consumes and discards one.
//!
//! Explicit flags win over inline sugar. Date/recurrence/reminder/estimate
//! *values* are carried out verbatim (unparsed); the caller resolves them through
//! the one core parser so sugar and flags share identical parsing.
//!
//! `add` and `modify` share this parser exactly (DESIGN.md §12-D13): the same
//! token means the same thing in both, and only the *absence* of a token differs
//! — for `add` it means "no value", for `modify` it means "leave this field
//! alone". Clearing is therefore not expressible here; it is `--clear <field>`.

mod parsed;
mod partial;
mod refusals;
mod tags;
mod tokenize;

use tasqx_core::sugar::{split_key, tag_of};
use tasqx_core::{ApiError, Priority};

use crate::sugar::refusals::{
    bad_priority, declined_key_shape, declined_key_warning, unrecognised_modify_field,
};
use crate::sugar::tokenize::{tokenize_argv, SugarTok};

pub(crate) use parsed::ParseContext;
pub use parsed::{AddFlags, ParsedAdd};
#[cfg(test)]
pub(crate) use partial::value_key_spellings;
pub(crate) use partial::{classify_partial, parsed_value_of, Partial};
pub use tags::tag_arguments;
pub(crate) use tasqx_core::sugar::ValueKey;

/// The clap positionals whose words reach [`parse_add`], as
/// `(command path, positional id)`.
///
/// A registry in the shape [`crate::argv::FILTER_COMMANDS`] uses, and for the
/// same reason: the set exists — `verbs` calls [`parse_add`] from `run_add` and
/// `run_modify` and nowhere else — but until now it was expressed only as two
/// call sites, which is a set nothing can iterate. Shell completion needs to
/// iterate it, because the sugar prefix dispatcher must be attached to every
/// member and a member with no dispatcher is `tasqx add +<TAB>` silently
/// offering nothing.
///
/// Kept honest in the direction that matters by
/// `complete::candidates::tests::every_sugar_positional_offers_sugar`, which
/// pairs this list against a SECOND, independent signal — the positionals whose
/// help text says `inline sugar` — and fails the build when they disagree. A
/// third verb taking sugar tomorrow lands in one of the two and is a red build
/// either way; adding it to both is the fix, and the guard says so.
///
/// The path, not the bare verb name: `memory add` is also called `add` and also
/// declares a positional called `title`, so a bare name is not an identity in
/// this tree.
///
/// `#[cfg(test)]` for the same reason [`value_key_spellings`] is, and it is
/// worth saying why that is not a dodge. Nothing on the command path iterates
/// this set — `verbs` reaches [`parse_add`] by calling it, twice, directly — so
/// compiling the constant into the binary would add a `dead_code` allow and no
/// behaviour. Its authority comes from WHERE it lives, next to the parser whose
/// call sites it names, which is where somebody adding a third one is already
/// looking. What must not be hand-kept is a list of verbs *inside the test*,
/// and that is precisely what this exists to avoid.
#[cfg(test)]
pub(crate) const SUGAR_POSITIONALS: [(&str, &str); 2] = [("add", "title"), ("modify", "rest")];

/// Parse argv words plus explicit flags into structured fields.
///
/// Taking the argv **slice** rather than a pre-joined string is load-bearing.
/// `tasqx modify 4 repeat:"every 3 days"` reaches us as the single argv element
/// `repeat:every 3 days` — the shell already consumed the quotes and told us,
/// by way of the argument boundary, that this is one value. Joining argv back
/// into a string and re-splitting on whitespace threw that away and silently
/// mis-parsed: `project:"my big project"` set the project to `my` and renamed
/// the task to `big project`, with no error at all.
///
/// So: an element that opens with a value key that OWNS a value — or with `+`,
/// which is a value key spelled without a colon (C2) — and carries spaces (and
/// no embedded quotes of its own) is honored whole. Everything else is tokenized
/// as before, which keeps the classic one-big-quoted-string capture form —
/// `add "Ship it due:friday +api"` — parsing exactly as it always has.
/// "Owns a value" is [`split_key`]'s judgement and not `starts_with`'s: an
/// element the loop will hand to the title must not first be honored whole here.
///
/// The trade: `add "due:friday Ship it"` (a value key opening a quoted title)
/// now reads the whole remainder as the date and fails with a clean
/// `could not parse date: "friday Ship it"`. Title-first is the documented and
/// universally exemplified form; a loud error on the rare inversion is a better
/// deal than silent corruption on the common quoted value.
///
/// C6: an unusable token is refused, never dropped. `!urgent` used to be
/// consumed by the `!` branch, fail `normalize_prio`, and vanish — not applied,
/// not reported, not even left in the title. See [`normalize_prio`].
///
/// C6 has a quieter twin, and every arm below now obeys it: a token a sugar arm
/// declines must reach the TITLE. The arms used to claim a token on its first
/// character and then drop it on failing their own inner check, so a bare `+`
/// and a valueless `due:` were deleted outright at exit 0. The claim and the
/// check are now one decision — [`tag_of`] and [`split_key`] — so there is no
/// longer a state between "claimed" and "used". Only `!` still refuses loudly
/// instead, because a bang-word has no escape into title text.
pub fn parse_add(
    args: &[String],
    flags: AddFlags,
    ctx: ParseContext,
) -> Result<ParsedAdd, ApiError> {
    let mut title_words: Vec<String> = Vec::new();
    let mut tags: Vec<String> = flags.tags;
    let mut project = flags.project;
    let mut priority = flags.priority;
    let mut due = flags.due;
    let mut scheduled = flags.scheduled;
    let mut wait = flags.wait;
    // `every:X` is a shorthand for the rule `every X`; `repeat:X` is the full rule.
    let mut recurrence = flags.repeat;
    let mut remind = flags.remind;
    let mut estimate = flags.estimate;
    let mut project_may_be_truncated = false;

    // Collected rather than streamed because the truncation hedge is a question
    // about POSITION: a `project:` token can only have been cut short if some
    // later token holds the rest of the name, and that is unknowable until the
    // end of the stream.
    let toks = tokenize_argv(args)?;
    let last_tok = toks.len().saturating_sub(1);

    for (i, SugarTok { text: tok, quoted }) in toks.into_iter().enumerate() {
        if let Some(lit) = escaped_sugar_char(&tok) {
            // `\!`/`\+` (audit-2026-09 #2): the one backslash is consumed and
            // the sugar character underneath reaches the title literally,
            // mirroring the `\"` the manual already documents for quotes.
            title_words.push(lit.to_string());
        } else if let Some(tag) = tag_of(&tok) {
            if !tags.iter().any(|t| t == tag) {
                tags.push(tag.to_string());
            }
        } else if let Some((key, v)) = split_key(&tok) {
            match key {
                ValueKey::Project => {
                    if project.is_none() {
                        project = Some(v.to_string());
                        // Unquoted AND something follows it: only then is there
                        // a word the tokenizer could have taken off the end of
                        // this name.
                        project_may_be_truncated = !quoted && i < last_tok;
                    }
                }
                ValueKey::Due => set_if_empty(&mut due, v),
                ValueKey::Scheduled => set_if_empty(&mut scheduled, v),
                ValueKey::Wait => set_if_empty(&mut wait, v),
                ValueKey::Repeat => set_if_empty(&mut recurrence, v),
                // `every:X` is the rule `every X`; the key carries the tail only.
                // Not routed through `set_if_empty`, which would build the rule
                // string before discovering an explicit `--repeat` already won.
                ValueKey::Every => {
                    if recurrence.is_none() {
                        recurrence = Some(format!("every {v}"));
                    }
                }
                ValueKey::Remind => set_if_empty(&mut remind, v),
                ValueKey::Estimate => set_if_empty(&mut estimate, v),
            }
        } else if let Some(p) = tok.strip_prefix('!') {
            // Validated even when an explicit --priority already won, so a typo
            // is never excused by the flag that happened to outrank it: the flag
            // decides which *valid* value applies, not whether the token parses.
            let v = normalize_prio(p).ok_or_else(|| bad_priority(p))?;
            if priority.is_none() {
                priority = Some(v);
            }
        } else {
            // #156: on `modify` a leftover word shaped exactly like a declined
            // sugar key does not get to become the title — see
            // `declined_key_shape` for what "exactly like" means.
            if ctx == ParseContext::Modify {
                if let Some(ident) = declined_key_shape(&tok) {
                    return Err(unrecognised_modify_field(&tok, ident));
                }
            } else if let Some(ident) = declined_key_shape(&tok) {
                // #139/D108: `add` keeps D45's fall-through — the same word is
                // harmless prose here (there is no prior title a typo could
                // destroy, unlike `modify`) — but silence cost nothing to fix:
                // a stderr warning names what looked like sugar without
                // refusing the command or changing its exit code, so
                // `recur::advance_once`, `note:`, a Windows path or a ratio
                // typed as a title word still store exactly as typed.
                eprintln!("{}", declined_key_warning(&tok, ident));
            }
            title_words.push(tok);
        }
    }

    Ok(ParsedAdd {
        title: title_words.join(" "),
        project,
        priority,
        tags,
        due,
        scheduled,
        wait,
        recurrence,
        remind,
        estimate,
        tracked: flags.tracked,
        budget_tokens: flags.budget_tokens,
        project_may_be_truncated,
    })
}

fn set_if_empty(slot: &mut Option<String>, v: &str) {
    if slot.is_none() && !v.is_empty() {
        *slot = Some(v.to_string());
    }
}

/// A token opening with `\!` or `\+` — an escaped sugar character — with the
/// one leading backslash consumed, or `None` if it names no escape.
///
/// The `!` and `+` sugar characters are otherwise unrepresentable at the start
/// of a title word (audit-2026-09 #2): `!important thing` opens the priority
/// sugar and refuses on the bad value, and the only workaround left the
/// backslash in the stored title. This mirrors the `\"` escape
/// `tasqx_core::filter::split_words` already documents, one level up: it fires
/// before `tag_of`/`split_key`/the priority prefix are consulted, so the
/// escaped token never reaches those branches at all.
fn escaped_sugar_char(tok: &str) -> Option<&str> {
    let rest = tok.strip_prefix('\\')?;
    rest.starts_with(['!', '+']).then_some(rest)
}

/// `None` is a *rejection*, not a shrug — the caller must turn it into
/// [`bad_priority`]. Returning the token to the title instead would be the
/// quieter failure: the user asked for a priority and would get a renamed task.
///
/// Delegates to `Priority::parse` rather than restating its table. It used to
/// carry its own copy of the vocabulary, which meant `!medium` and
/// `--priority medium` were two independent promises that happened to agree;
/// a spelling added to one and not the other would have been accepted here and
/// rejected by the engine one call later, or the reverse.
fn normalize_prio(s: &str) -> Option<String> {
    Priority::parse(s).map(|p| p.as_str().to_string())
}

#[cfg(test)]
mod tests;
