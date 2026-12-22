//! The value parsers: closed vocabularies and bounded windows, refused at parse
//! time.

use clap::builder::{PossibleValue, PossibleValuesParser};
use tasqx_core::engine::{MEMORY_SCOPES, MEMORY_SEARCH_MODES};
use tasqx_core::Priority;

use crate::AGENDA_MAX_DAYS;

/// The `--priority` vocabulary, built from [`Priority::SPELLINGS`] so it is the
/// engine's list rather than a copy of it.
///
/// Declaring it to clap buys two things that are the same thing seen from two
/// sides. A shell can now complete `--priority <TAB>`, because a completion
/// engine can only offer values something has declared. And a bad value now
/// fails at parse time naming what would have worked, instead of travelling to
/// the engine and coming back as `invalid priority: bogus` — a message that
/// named the mistake and not the way out.
///
/// The long spellings are `hide`d, not omitted: they still parse (dropping them
/// would break `--priority high`, which the help text has always promised), but
/// a shell offering seven candidates for a three-valued field is worse than one
/// offering three. clap's completion engine marks hidden possible values
/// `hide(true)` and surfaces them only when nothing visible matches the partial
/// word, so `--priority hi<TAB>` still finds `high`. Which spellings are
/// canonical is read off `Priority::as_str` rather than listed again here.
///
/// Pair this with `ignore_case = true` on the arg: without it clap would reject
/// `--priority HIGH`, which parses today.
///
/// Wrapped in [`Trimmed`] for the same reason `ignore_case` is set: to keep the
/// declaration from narrowing what already worked. [`Priority::parse`] opens with
/// `s.trim()`, so `--priority " H"` and `--priority "high "` reached the engine
/// and parsed before this parser existed; `PossibleValuesParser` compares the
/// value as given and rejected them.
pub(super) fn priority_parser() -> Trimmed {
    Trimmed(PossibleValuesParser::new(
        Priority::SPELLINGS
            .iter()
            .map(|(spelling, p)| PossibleValue::new(*spelling).hide(*spelling != p.as_str()))
            .collect::<Vec<_>>(),
    ))
}

/// A [`PossibleValuesParser`] that trims surrounding whitespace before matching.
///
/// Declaring a closed vocabulary to clap is meant to be *additive* — better
/// errors, and values a shell can complete — and it is additive only if clap
/// accepts everything the engine accepts. It did not: [`Priority::parse`] trims
/// and `PossibleValuesParser` does not, so `--priority " H"` went from working to
/// `invalid value ' H'`. Nothing announced that, because a narrowing hidden
/// inside a "declare what we already accept" change looks like a no-op in the
/// diff.
///
/// Trimming here rather than dropping the parser, and here rather than in
/// [`Priority::parse`], because the two must agree and the engine is the one with
/// other callers: the JSON API and MCP reach `task.add` without passing through
/// clap at all, so relaxing the engine to match a stricter CLI would change a
/// contract, while relaxing the CLI to match the engine restores one.
///
/// `possible_values` is forwarded, not reimplemented. It is what the help text
/// lists and what `clap_complete` offers as candidates, so a wrapper that
/// swallowed it would silently un-complete the flag this whole parser exists to
/// make completable.
#[derive(Clone)]
pub(super) struct Trimmed(PossibleValuesParser);

impl clap::builder::TypedValueParser for Trimmed {
    type Value = String;

    fn parse_ref(
        &self,
        cmd: &clap::Command,
        arg: Option<&clap::Arg>,
        value: &std::ffi::OsStr,
    ) -> Result<Self::Value, clap::Error> {
        // A non-UTF-8 value is handed on untouched: it cannot match any spelling
        // anyway, and the inner parser's own error names the real problem better
        // than a lossy conversion of it would.
        match value.to_str() {
            Some(s) => self.0.parse_ref(cmd, arg, std::ffi::OsStr::new(s.trim())),
            None => self.0.parse_ref(cmd, arg, value),
        }
    }

    fn possible_values(&self) -> Option<Box<dyn Iterator<Item = PossibleValue> + '_>> {
        self.0.possible_values()
    }
}

/// The `memory search --scope` vocabulary, read out of the engine's own
/// [`MEMORY_SCOPES`] for the same reason as [`priority_parser`].
///
/// The engine keeps its runtime check — the JSON API and MCP reach
/// `memory.search` without passing through clap at all, so removing it would
/// open the surface this closes. Both sides read the one constant, so the
/// duplicated *check* cannot become a duplicated *vocabulary*.
pub(super) fn scope_parser() -> PossibleValuesParser {
    PossibleValuesParser::new(MEMORY_SCOPES)
}

/// `memory search --mode`, rendered from the engine's own vocabulary (D196).
pub(super) fn mode_parser() -> PossibleValuesParser {
    PossibleValuesParser::new(MEMORY_SEARCH_MODES)
}

/// `memory search --min-similarity`: a number from 0 to 1, refused here with
/// the range rather than sent to the engine to be refused there.
pub(super) fn similarity_parser(s: &str) -> Result<f64, String> {
    match s.parse::<f64>() {
        Ok(x) if (0.0..=1.0).contains(&x) => Ok(x),
        _ => Err(format!("`{s}` is not a number from 0 to 1")),
    }
}

/// The help of `dashboard --panels`, naming the panels `--json` has data for.
pub(super) fn panels_help() -> String {
    format!(
        "Which panels `--json` answers with, comma-separated: {}. Narrows `dashboard.panels` for \
         this call only; the interactive screen still reads that setting",
        crate::tui::dashboard::json::PAYLOAD_PANELS.join(", ")
    )
}

/// Widest chart window we will draw, in weeks (a decade). The ceiling is not
/// cosmetic: every window ends up inside `jiff`'s `ToSpan::days`, which PANICS
/// outside ±7,304,484 — an abort whose message names neither tasqx nor the flag.
/// Well below that threshold the same number is a hang instead, because
/// `chart::heatmap` sizes a `Vec` by `weeks * 7` and `chart::throughput`
/// allocates one `WeekBucket` per week.
///
/// Enforced here rather than clamped in `chart::default_weeks` for the reason
/// D17 gives for `--estimate`: silently rewriting `--weeks 100000` into 520
/// would answer a question the user did not ask, and label the chart as if it
/// had. The floor is 1 because a zero-wide window charts nothing; `weeks.max(1)`
/// downstream hid that request instead of refusing it.
pub(super) const MAX_CHART_WEEKS: u64 = 520;

/// Same reasoning for `burndown --days`, which never passes through
/// `default_weeks` at all — a decade of daily points.
pub(super) const MAX_CHART_DAYS: u64 = 3650;

/// `agenda --days`, bounded for the same reason as `chart` and by the same
/// arithmetic — see [`crate::AGENDA_MAX_DAYS`], which is where the value lives
/// and why. The floor is 1 because a zero-day window asks about no day at all.
///
/// Read from the crate root rather than written here, and still NOT shared with
/// `chart`'s: the agenda footer RECOMMENDS a `--days` that reaches a row it cut,
/// and it can only avoid recommending one this parser refuses if both read the
/// same number. A second copy is exactly how that footer came to print
/// `--days 12204` for a task due in 2060 and send the reader into an exit-2.
/// `chart`'s limit merely happens to agree today; a comment explaining why an
/// agenda is bounded by a chart's limit would be a comment about a coincidence.
pub(super) const MAX_AGENDA_DAYS: u64 = AGENDA_MAX_DAYS as u64;

/// Bound a window flag at parse time. Yields `RangedU64ValueParser<usize>` so
/// the fields stay `Option<usize>` and every call site keeps its type.
pub(super) fn window_parser(max: u64) -> clap::builder::RangedU64ValueParser<usize> {
    clap::builder::RangedU64ValueParser::<usize>::new().range(1..=max)
}
