//! What a verb's notes promise, held to the code they describe.

use crate::docs::cmddoc::find;

/// `agenda`'s prose may promise a count only for something the footer
/// actually counts.
///
/// The shipped note read "Tasks with no date at all, tasks past the horizon
/// and done/cancelled tasks are each COUNTED under the table" — and
/// `render::Agenda` has no done/cancelled counter at all, because those rows
/// are excluded on the wire by the composed filter and never reach the
/// renderer. A reader with 500 done tasks looked for that count, found
/// nothing, and could not tell an empty store from broken accounting: the
/// exact ambiguity the counters exist to remove. The note even contradicted
/// the next note in its own array, which correctly says done and cancelled
/// are *left out* by the filter.
///
/// Asserted over both prose surfaces at once, because they are separate
/// strings that drifted together: this array and `command::Agenda`'s
/// doc comment (clap's long help). The rule is narrow on purpose — the
/// counting sentence must not name the statuses — so rewording the promise
/// keeps passing while re-adding the false claim does not.
#[test]
fn the_agenda_counting_promise_names_only_reasons_the_footer_counts() {
    let clap_about = include_str!("../../../command/list.rs");
    let agenda_about = clap_about
        .split("What is coming up, when (maps to task.list)")
        .nth(1)
        .expect("Agenda's doc comment")
        .split("#[command(alias = \"ag\"")
        .next()
        .expect("the doc comment ends at the attribute");

    let notes = find("agenda").expect("agenda is documented").notes.concat();
    for (name, surface) in [
        ("cmddoc notes", notes.as_str()),
        ("clap help", agenda_about),
    ] {
        let mut checked = 0;
        for sentence in surface.split('.') {
            let lower = sentence.to_lowercase();
            if !lower.contains("counted") {
                continue;
            }
            checked += 1;
            for status in ["done", "cancelled"] {
                assert!(
                    !lower.contains(status),
                    "{name}: the agenda counts undated rows and rows past the horizon, \
                     and nothing else — a sentence promising a count for {status:?} \
                     sends the reader looking for a number that is not there: \
                     {sentence:?}"
                );
            }
        }
        // Without this the guard passes vacuously the moment someone drops
        // the promise entirely, which is its own regression: D53's whole
        // claim is that nothing is dropped in silence.
        assert!(
            checked > 0,
            "{name} no longer promises anything is counted, so this guard is \
             asserting nothing"
        );
    }
}

/// The `dashboard` page states how many panel names D80 retired, and that
/// count belongs to `RETIRED_PANEL_NAMES`, not to a sentence.
///
/// It said "The four panel names D80 retired" and then listed five of them
/// in the same clause. Nothing could see it: the names were right, the
/// array was right, and only the number between them was wrong — the exact
/// shape a reader trusts and no gate reads.
#[test]
fn the_dashboard_note_counts_the_panel_names_d80_retired() {
    let retired = crate::tui::dashboard::model::RETIRED_PANEL_NAMES;
    let note = find("dashboard")
        .expect("dashboard is documented")
        .notes
        .iter()
        .find(|n| n.contains("panel names of an older screen"))
        .expect("the dashboard page says which panel names D80 retired");

    let word = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight",
    ][retired.len()];
    assert!(
        note.contains(&format!("The {word} panel names of an older screen")),
        "the note miscounts the retired panels — there are {} ({retired:?}):\n{note}",
        retired.len()
    );
    for name in retired {
        assert!(
            note.contains(&format!("`{name}`")),
            "the note never names `{name}`, so the count and the list disagree:\n{note}"
        );
    }
}

/// tasqx audit 2026-09 #226.1: `add -h` (rendered from these notes) taught
/// seven of the nine working sugar tokens and silently dropped `wait:`
/// and `scheduled:`/`sched:` — the two with the largest behavioural
/// consequence, since both park a new task in `backlog`. Bound to the
/// parser the same way `docs/verbs/tests.rs`'s `documented_sugar_keys_match_the_parser`
/// binds the HTML page, so a future alias the parser gains and this note
/// does not name fails the build instead of rotting quietly a second time.
#[test]
fn add_notes_sugar_keys_match_the_parser() {
    let d = find("add").expect("add is documented");
    let mut documented: Vec<String> = Vec::new();
    for note in d.notes {
        for chunk in note.split('`').skip(1).step_by(2) {
            // A backtick span names a key by starting with it and then
            // trailing off (`due:…`) or naming an example value
            // (`project:p`) — the key is everything up to and including
            // the first colon, whichever spelling follows it.
            if let Some(i) = chunk.find(':') {
                documented.push(chunk[..=i].to_string());
            }
        }
    }
    documented.sort();
    documented.dedup();
    let mut real: Vec<String> = crate::sugar::value_key_spellings()
        .iter()
        .map(|k| k.to_string())
        .collect();
    real.sort();
    assert_eq!(
        documented, real,
        "`add`'s cmddoc notes (what `add -h` and `tasqx manual capturing` \
         both render) have drifted from sugar::VALUE_KEYS"
    );
}

/// tasqx audit 2026-09 #226.3: the archive NOTE said "No verb may name an
/// archived project, this one included" — but `list`, `report` and
/// `agenda` all still show it and its tasks (verified against the
/// binary); only WRITES are refused. The overbroad absolute is the first
/// thing a user reads when deciding whether archiving is safe.
#[test]
fn archive_notes_scope_the_refusal_to_writes_and_mention_reads() {
    let d = find("archive").expect("archive is documented");
    let joined = d.notes.join(" ");
    assert!(
        !joined.contains("No verb may name an archived project"),
        "the archive NOTE must not claim every verb refuses an archived \
         project — list/report/agenda still show it: {joined}"
    );
    assert!(
        joined.contains("No write may name an archived project")
            || (joined.to_lowercase().contains("write") && joined.contains("archived")),
        "the archive NOTE must scope the refusal to writes: {joined}"
    );
    assert!(
        joined.contains("list") || joined.contains("read"),
        "the archive NOTE must say that reads (list/report/agenda) still \
         see an archived project and its tasks: {joined}"
    );
}

/// tasqx audit 2026-09 #226.6: neither `tasqx manual dashboard` nor the
/// generated `tasqx docs` guide named a single one of the dashboard's key
/// bindings beyond `p`/enter/q/esc/ctrl-c — the rest (`1-8`, `tab`/`S-tab`,
/// `j`/`k`, `g`/`G`, `r`/`R`, `w`, `l`) lived only behind the in-screen `?`
/// overlay. Checked against the live `KEYS` table, not retyped, so a
/// binding added to the overlay and not to this note fails the build —
/// the same docs-drift idiom `docs.rs` already applies to verbs.
#[test]
fn dashboard_notes_mention_every_key_binding() {
    let d = find("dashboard").expect("dashboard is documented");
    let joined = d.notes.join(" ");
    for key in crate::tui::dashboard::KEYS {
        let spelling = key.keys.split(" / ").next().unwrap_or(key.keys);
        assert!(
            joined.contains(spelling),
            "`tasqx manual dashboard` never mentions the `{}` binding \
             (help: {:?}): {joined}",
            key.keys,
            key.help
        );
    }
}

/// tasqx audit 2026-09 #223: `tasqx manual config` never mentioned
/// `tokens.*`/`otlp.*` — a reader who saw `otlp.enabled false default` in
/// `config list` had nowhere in the manual to learn what it turns on.
#[test]
fn config_notes_mention_tokens_and_otlp() {
    let d = find("config").expect("config is documented");
    let joined = d.notes.join(" ");
    for token in ["tokens.enabled", "otlp.enabled"] {
        assert!(
            joined.contains(token),
            "`tasqx manual config` must mention `{token}`: {joined}"
        );
    }
}

/// D124: both pages that describe `pick`'s keys say `s` starts and Enter
/// reads. Enter used to start, and a page nobody re-read after the change
/// is a page telling the reader to press the key that no longer does it.
#[test]
fn pick_and_dashboard_notes_say_s_starts_and_enter_reads() {
    // Positive, per page: each must say what Enter and `s` DO, in the
    // words the screen's own key table uses, rather than merely avoid two
    // old phrasings.
    for (verb, enter) in [
        ("pick", "Enter opens the task under its own row"),
        ("dashboard", "Enter there reads a task"),
    ] {
        let joined = find(verb).expect("documented").notes.join(" ");
        assert!(joined.contains(enter), "`tasqx manual {verb}`: {joined}");
        assert!(
            joined.contains("`s` start"),
            "`tasqx manual {verb}`: {joined}"
        );
        let lower = joined.to_lowercase();
        assert!(
            !lower.contains("enter starts") && !lower.contains("enter there starts"),
            "`tasqx manual {verb}` still says Enter starts: {joined}"
        );
    }
}

/// D128: `tasqx manual pick` renders from these notes, and they carried
/// D55's rule — that leaving exits 4 — for the whole life of the browser
/// D124 made. Both halves are asserted, because saying only "exit 0" would
/// let the refusal quietly go with it.
#[test]
fn pick_notes_say_leaving_exits_0_and_a_refusal_still_does_not() {
    let joined = find("pick").expect("pick is documented").notes.join(" ");
    assert!(
        joined.contains("exits 0"),
        "`tasqx manual pick` must say leaving is exit 0: {joined}"
    );
    assert!(
        !joined.contains("both exit 4"),
        "`tasqx manual pick` still states D55's rule: {joined}"
    );
    assert!(
        joined.contains("still exits 4"),
        "`tasqx manual pick` must keep the empty-set refusal non-zero: {joined}"
    );
}

/// `pick --help`'s own clap doc comment already documents ctrl-n/ctrl-p
/// navigation; `tasqx manual pick` (rendered from these notes, not from
/// clap's doc comment) did not.
#[test]
fn pick_notes_mention_ctrl_navigation() {
    let d = find("pick").expect("pick is documented");
    let joined = d.notes.join(" ");
    for token in ["ctrl-n", "ctrl-p"] {
        assert!(
            joined.contains(token),
            "`tasqx manual pick` must mention `{token}`: {joined}"
        );
    }
}
