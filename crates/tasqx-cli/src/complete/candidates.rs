//! What the shell offers, as opposed to how it is fetched.
//!
//! [`super::lookup`] owns the safety — the budget, the read-only open, the
//! caught panic, the silence. This module owns the answer to "what could come
//! next here?", and every provider in it is a thin map from one JSON API result
//! to a list of `CompletionCandidate`s. It adds no API method: a shell
//! callback is not a reason to widen a contract surface D50 has been narrowing.

mod capture_sugar;
mod filter_grammar;
mod project_names;
mod report_words;
mod shell_word;
mod tag_names;
mod task_ids;
#[cfg(test)]
mod tests;

pub(crate) use capture_sugar::sugar_words;
pub(crate) use filter_grammar::filter_words;
pub(crate) use project_names::{projects, projects_including_archived};
pub(crate) use report_words::report_words;
pub(crate) use tag_names::tags;
pub(crate) use task_ids::task_ids;

// What the providers below reach their parent through, as `super::`.
use super::{escaped_word_completer, escaped_word_completer_at, lookup, shell_is_powershell};

/// Most project or tag names one Tab press will offer.
///
/// Same reasoning as `MAX_TASK_CANDIDATES` and a different failure mode, which
/// is why it is a second constant rather than the same one reused: task ids are
/// capped where the ENGINE can also be asked to cap (`task.list` takes `limit`),
/// while `project.list` takes no limit and the tag vocabulary is derived rather
/// than paged. So this cap is purely about the size of the menu, and it is the
/// only one there is.
///
/// It bites differently on the two attachment shapes, and the difference is
/// worth knowing before raising or lowering it. In [`sugar_words`] the partial
/// word is filtered FIRST and the cap applies to what survives (`prefixed`),
/// so it only matters when two hundred names share a prefix. On [`projects`] the
/// engine does the filtering after `project_candidates` has returned, so a
/// store with more than this many projects would have some of them cut off
/// before the user's prefix was ever consulted. Two hundred projects is not a
/// store this tool has seen; the asymmetry is recorded because it is invisible
/// at the call site.
///
/// That paragraph described the intended design and, for one commit, not the
/// code: the cap sat in `tags_from` and `project_names_from` — before the
/// prefix on BOTH shapes — so on a store with 251 tags `+api<TAB>` answered
/// nothing while an api-tagged task sat in the store. A doc asserting a
/// protection the code does not have is the same defect shape as the bug it
/// describes, which is why `the_cap_applies_after_the_prefix_not_before_it` in
/// `capture_sugar/tests.rs` now measures the ordering instead of this text
/// promising it.
const MAX_VALUE_CANDIDATES: usize = 200;
