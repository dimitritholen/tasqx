//! The screens the wiki describes in prose: the dashboard's panels, its JSON and
//! the `why` sample.

use super::support::{chunks, pages, pages_and_readme};

/// The dashboard page must say what `--json` actually carries.
///
/// The screen has seven panels and the document writes a payload for four:
/// `pulse`, `effort` and `activity` have no `want(…)` block in `json::document`, so
/// `--panels pulse,effort` answers with an envelope and nothing else. A page
/// that calls the document "all panels" sends a script author looking for two
/// keys that are never written.
#[test]
fn the_dashboard_page_says_what_the_json_document_carries() {
    let payload = tasqx_cli::dashboard_json_panel_names();
    assert!(
        payload.len() >= 3,
        "only {} payload panels — the derivation broke",
        payload.len()
    );

    let (name, text) = pages()
        .into_iter()
        .find(|(n, _)| n == "Dashboard-and-Live-View.md")
        .expect("docs/wiki/Dashboard-and-Live-View.md exists");

    assert!(
        !text.contains("all panels as one JSON document"),
        "{name} still calls the document \"all panels\" — it carries {payload:?}"
    );

    // The claim lives in ONE chunk, and that chunk has to carry it whole.
    // Asserting the names appear somewhere on the page passed with the entire
    // bullet deleted, because the seven-panel sentence above already names all
    // four — the page said nothing about `--json` and the guard was green.
    let claim = chunks(&text)
        .into_iter()
        .find(|c| c.contains("--json") && c.to_lowercase().contains("payload"))
        .unwrap_or_else(|| {
            panic!("{name} never states what the `--json` document carries:\n{text}")
        });

    for p in &payload {
        assert!(
            claim.contains(&format!("`{p}`")),
            "{name} states what `--json` carries without naming `{p}`:\n{claim}"
        );
    }

    // Both counts, in the one sentence that contrasts them: the screen's and
    // the document's are different numbers, and the claim is the contrast.
    let screen = tasqx_cli::dashboard_panel_names();
    const WORDS: [&str; 9] = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight",
    ];
    for (count, which) in [(payload.len(), "payload"), (screen.len(), "screen")] {
        assert!(
            claim.contains(WORDS[count]),
            "{name}'s `--json` claim never says {:?}, the {which} panel count:\n{claim}",
            WORDS[count]
        );
    }
}

/// No wiki (or README) chunk may present a panel D80 retired as a panel that
/// ships.
///
/// Two pages sent readers hunting for a BLOCKED panel that D80 folded into
/// TASKS. Naming one of the retired panels is fine — saying what happened to
/// it is the point — so the rule is that the chunk which calls it a panel must
/// also say it was retired.
#[test]
fn no_wiki_chunk_presents_a_retired_panel_as_current() {
    let retired = tasqx_cli::retired_dashboard_panel_names();
    assert!(
        retired.len() >= 5,
        "only {} retired panel names — the derivation broke",
        retired.len()
    );

    let mut mentions = 0;
    for (name, text) in pages_and_readme() {
        for chunk in chunks(&text) {
            let lower = chunk.to_lowercase();
            if !lower.contains("panel") {
                continue;
            }
            for upper in retired.iter().map(|n| n.to_uppercase()) {
                if !chunk.contains(&upper) {
                    continue;
                }
                mentions += 1;
                assert!(
                    lower.contains("d80") || lower.contains("retired") || lower.contains("folded"),
                    "{name} calls {upper} a panel without saying D80 folded it into \
                     TASKS, so a reader goes looking for a panel that does not \
                     ship:\n{chunk}"
                );
            }
        }
    }
    assert!(
        mentions >= 1,
        "no wiki chunk names a retired panel beside the word panel — this guard \
         is checking nothing"
    );
}

/// The dashboard page's panel roster must be the shipped one, count included.
///
/// It said "eight panels" and named what the pre-D80 screen had. The count is
/// `PANEL_NAMES.len()`; the names are `PANEL_NAMES`.
#[test]
fn the_dashboard_page_names_every_panel_that_ships() {
    let panels = tasqx_cli::dashboard_panel_names();
    assert!(
        panels.len() >= 4,
        "only {} panels — the derivation broke",
        panels.len()
    );

    let (name, text) = pages()
        .into_iter()
        .find(|(n, _)| n == "Dashboard-and-Live-View.md")
        .expect("docs/wiki/Dashboard-and-Live-View.md exists");

    let word = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight",
    ][panels.len()];
    assert!(
        text.contains(&format!("{word} panels")),
        "{name} must say {:?} — `tasqx --json dashboard` answers {panels:?}",
        format!("{word} panels")
    );
    for p in &panels {
        assert!(
            text.contains(&format!("`{p}`")),
            "{name} never names the `{p}` panel, though the screen ships it"
        );
    }
}

/// The `why` sample must be what `why` prints, not what it printed before D122.
///
/// The page showed a "Why #42 has urgency" header, a `due_proximity` row and a
/// `= total` footer. The command prints no header, spells the row `deadline`,
/// and closes with `urgency` — so a reader matching the page against their own
/// terminal finds three differences and no explanation for any of them.
#[test]
fn the_why_sample_uses_the_rows_the_command_prints() {
    let (name, text) = pages()
        .into_iter()
        .find(|(_, t)| t.contains("$ tasqx why"))
        .expect("some wiki page shows a `tasqx why` sample");

    for gone in ["Why #", "due_proximity", "= total"] {
        assert!(
            !text.contains(gone),
            "{name} still shows {gone:?}, which `tasqx why` stopped printing at D122"
        );
    }
    // Same reason as the README's twin: the figures move with the clock, so
    // the page says so rather than printing a number that is wrong by
    // teatime.
    assert!(
        text.contains("are an illustration; the rows are the contract"),
        "{name} prints urgency figures from a capture without saying they move \
         with the clock — the numbers are wrong within hours"
    );
    for row in ["priority", "deadline", "age", "urgency"] {
        assert!(
            text.contains(row),
            "{name}'s `why` sample is missing the {row:?} row the command prints"
        );
    }
}
