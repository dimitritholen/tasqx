//! The standing rulings of the handshake (D157): which docs are shown, in what
//! order, under which heading, and how one that does not fit is named.

use crate::common::{engine, is_error};
use crate::instructions::{instructions_from, tool_names_in};
use crate::session_project::temp_repo;
use crate::tool_text;
use serde_json::{json, Value};
use tasqx_core::{Engine, McpServer, Scope};

/// The rulings section alone: what leads the D141 text and its blank line
/// (D252: rulings first).
pub(super) fn rulings_of(server: &McpServer) -> String {
    let text = instructions_from(server);
    let base = format!("\n\n{}", tasqx_core::mcp::instructions(server.scope()));
    text.strip_suffix(&base)
        .unwrap_or_else(|| panic!("no rulings section before the D141 text:\n{text}"))
        .to_string()
}

pub(super) fn add_doc(
    engine: &Engine,
    title: &str,
    body: &str,
    project: Option<&str>,
    standing: bool,
) {
    engine
        .memory_add(&json!({
            "title": title, "body": body, "project": project, "standing": standing
        }))
        .expect("memory.add");
}

/// D235: a standing ruling citing code that is gone from the session's
/// working tree says so in the handshake, naming what is missing; one whose
/// citations all hold carries no marker.
#[test]
fn a_standing_ruling_citing_missing_code_is_marked_stale_refs() {
    let engine = engine();
    let repo = temp_repo("stale-refs/stalerepo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/live.rs"), "fn kept() {}").unwrap();
    engine
        .project_create(&json!({ "name": "stalerepo" }))
        .unwrap();
    add_doc(
        &engine,
        "gone rule",
        "see `src/gone.rs`",
        Some("stalerepo"),
        true,
    );
    add_doc(
        &engine,
        "live rule",
        "see `src/live.rs::kept`",
        Some("stalerepo"),
        true,
    );
    // Global, naming no repo: never checked against the session's checkout.
    add_doc(&engine, "global rule", "see `src/gone.rs`", None, true);
    let server = McpServer::new(&engine, Scope::Write).with_workdir(Some(repo.clone()));
    let text = rulings_of(&server);
    let line = |t: &str| {
        text.lines()
            .find(|l| l.contains(t))
            .unwrap_or_default()
            .to_string()
    };
    assert!(
        line("gone rule").contains("[stale_refs: src/gone.rs]"),
        "{text}"
    );
    assert!(!line("live rule").contains("stale_refs"), "{text}");
    assert!(!line("global rule").contains("stale_refs"), "{text}");

    // `tasqx_get_memory` is checked in the server's own workdir, which the
    // server supplies; a server launched with none checks nothing.
    let id = engine.memory_list(&json!({ "standing": true })).unwrap()["docs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["title"] == "gone rule")
        .unwrap()["id"]
        .clone();
    let get = |server: &McpServer| {
        let out = server
            .handle_message(&json!({
                "jsonrpc": "2.0", "id": 2, "method": "tools/call",
                "params": { "name": "tasqx_get_memory", "arguments": { "id": id } }
            }))
            .expect("a request");
        tool_text(&out)["stale_refs"].clone()
    };
    assert_eq!(get(&server), json!(["src/gone.rs"]));
    assert!(get(&McpServer::new(&engine, Scope::Write)).is_null());
    // The workdir is pinned: a caller cannot point the check elsewhere.
    let out = server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": { "name": "tasqx_get_memory",
                        "arguments": { "id": id, "workdir": "/" } }
        }))
        .expect("a request");
    assert!(is_error(&out), "{out}");
}

/// D235: when the standing gists overflow the budget, the title-only
/// fallback counts each ruling's stale refs instead of naming them, so many
/// gone paths cannot push the list of titles past the budget.
#[test]
fn the_title_only_fallback_counts_stale_refs_and_stays_in_budget() {
    let engine = engine();
    let repo = temp_repo("stale-refs-budget/budgetrepo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    engine
        .project_create(&json!({ "name": "budgetrepo" }))
        .unwrap();
    let gone: String = (0..20)
        .map(|i| format!("`src/a_rather_long_module_name_{i}.rs` "))
        .collect();
    for i in 0..12 {
        let body = format!("{} {gone}", "a long gist word ".repeat(15));
        add_doc(
            &engine,
            &format!("rule {i}"),
            &body,
            Some("budgetrepo"),
            true,
        );
    }
    let text = McpServer::rulings_section(&engine, Some(&repo), None)
        .unwrap()
        .expect("a section");
    // D246: the oldest rule falls past the gists, so it counts its refs.
    assert!(text.contains("the rest only their title"), "{text}");
    assert!(text.contains("- rule 0 [stale_refs: 20]"), "{text}");
    assert!(
        text.len() <= tasqx_core::mcp::STANDING_RULINGS_BUDGET,
        "{} bytes:\n{text}",
        text.len()
    );
}

/// #96/D157: topical fill is the project's own docs only — `memory import`
/// stores ADRs unscoped, so the newest unscoped docs are an arbitrary slice —
/// and the whole section stays inside the per-prompt budget.
#[test]
fn topical_fill_uses_only_the_projects_own_docs_and_stays_within_the_budget() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    add_doc(&engine, "the one rule", "short", Some("alpha"), true);
    let long = "word ".repeat(80);
    for i in 0..40 {
        add_doc(
            &engine,
            &format!("topical {i}"),
            &long,
            Some("alpha"),
            false,
        );
        add_doc(&engine, &format!("stray {i}"), "unscoped", None, false);
    }

    let text = rulings_of(&McpServer::new(&engine, Scope::Write));
    assert!(
        text.len() <= tasqx_core::mcp::STANDING_RULINGS_BUDGET,
        "{} bytes:\n{text}",
        text.len()
    );
    assert!(text.contains("- the one rule: short"), "{text}");
    assert!(!text.contains("stray"), "{text}");
    assert!(text.contains("- topical 39: word"), "newest first:\n{text}");
    let shown = text.matches("\n- topical ").count();
    assert!(shown > 0 && shown < 40, "{shown} shown:\n{text}");
    assert!(
        text.ends_with(&format!(
            "\n{} more docs for project alpha; tasqx_search_memory reaches them.",
            40 - shown
        )),
        "{text}"
    );
}

/// PR #48 review: topical fill reads as context, not as a ruling to follow
/// — it sits under its own heading, after every standing entry.
#[test]
fn topical_entries_sit_under_their_own_heading_after_standing_entries() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    add_doc(&engine, "alpha rule", "scoped", Some("alpha"), true);
    add_doc(
        &engine,
        "alpha note",
        "unscoped context",
        Some("alpha"),
        false,
    );

    let text = rulings_of(&McpServer::new(&engine, Scope::Write));
    let heading = text
        .find("Recent notes for project alpha (context, not rulings):")
        .unwrap_or_else(|| panic!("no topical heading:\n{text}"));
    let standing_at = text.find("alpha rule").expect("standing title present");
    let topical_at = text.find("alpha note").expect("topical title present");
    assert!(standing_at < heading, "{text}");
    assert!(topical_at > heading, "{text}");
}

/// PR #48 review: with nothing standing, the section must not announce
/// rulings it does not have — only the "Recent notes" heading appears.
#[test]
fn with_only_topical_docs_the_section_carries_no_standing_rulings_heading() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    add_doc(
        &engine,
        "alpha note",
        "unscoped context",
        Some("alpha"),
        false,
    );

    let text = rulings_of(&McpServer::new(&engine, Scope::Write));
    assert!(!text.contains("Standing rulings"), "{text}");
    assert!(
        text.starts_with("Recent notes for project alpha (default project; context, not rulings):"),
        "{text}"
    );
    assert!(text.contains("alpha note"), "{text}");
}

/// #686: with no standing docs the notes heading is the section's first, so it
/// names how the project was inferred, as the standing header does; with
/// standing docs above it the header already says so and the heading stays.
#[test]
fn the_notes_heading_names_the_source_when_it_opens_the_section() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    engine.project_create(&json!({ "name": "beta" })).unwrap();
    add_doc(&engine, "alpha note", "alpha context", Some("alpha"), false);
    add_doc(&engine, "beta note", "beta context", Some("beta"), false);

    let by_dir = McpServer::new(&engine, Scope::Write).with_workdir(Some(temp_repo("beta")));
    let text = rulings_of(&by_dir);
    assert!(
        text.starts_with(
            "Recent notes for project beta (working directory; context, not rulings):"
        ),
        "{text}"
    );

    let text = rulings_of(&McpServer::new(&engine, Scope::Write));
    assert!(
        text.starts_with("Recent notes for project alpha (default project; context, not rulings):"),
        "{text}"
    );

    add_doc(&engine, "alpha rule", "alpha only", Some("alpha"), true);
    let text = rulings_of(&McpServer::new(&engine, Scope::Write));
    assert!(
        text.contains("\n\nRecent notes for project alpha (context, not rulings):"),
        "{text}"
    );
}

/// PR #48 review: `session_rulings` bounds what one session reads with
/// `LIMIT 256`, so the footer's count must come from a separate `COUNT(*)`
/// (`topical_total`) rather than the length of what was actually fetched,
/// once a project holds more than that.
#[test]
fn the_footer_counts_every_topical_doc_not_only_the_ones_read() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    for i in 0..300 {
        add_doc(
            &engine,
            &format!("topical {i}"),
            "short body",
            Some("alpha"),
            false,
        );
    }

    let text = rulings_of(&McpServer::new(&engine, Scope::Write));
    let shown = text.matches("\n- topical ").count();
    assert!(shown > 0 && shown < 300, "{shown} shown:\n{text}");
    assert!(
        text.ends_with(&format!(
            "\n{} more docs for project alpha; tasqx_search_memory reaches them.",
            300 - shown
        )),
        "{text}"
    );
}

/// #96/D157, amended by D246: standing docs are never dropped. When their
/// gists overflow the budget, the top-ranked ones keep their gist until the
/// budget is full, every other title is still listed, and the section says
/// how many got a gist and to consolidate.
#[test]
fn an_oversized_standing_set_gives_the_top_rulings_their_gist_and_lists_the_rest() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    let long = "gisttext ".repeat(40);
    // The oldest gist is short enough to fit where the long ones stopped:
    // the gists are still the first ones, not whichever fit.
    add_doc(&engine, "ruling 0", "brief", Some("alpha"), true);
    for i in 1..20 {
        add_doc(&engine, &format!("ruling {i}"), &long, Some("alpha"), true);
    }
    add_doc(&engine, "topical doc", "fill", Some("alpha"), false);

    // D246 is the task-aware path's contract; the handshake is D252's.
    let text = section_for(&engine, None);
    assert!(text.contains("\n- ruling 0\n"), "{text}");
    let with_gist = text.matches(": gisttext").count();
    assert!(
        with_gist > 0 && with_gist < 19,
        "{with_gist} gists:\n{text}"
    );
    // D157's order is newest first, so the gists are the newest rulings'
    // and nothing past the first title-only entry carries one.
    for i in 1..20 {
        let gist = text.contains(&format!("\n- ruling {i}: gisttext"));
        let bare = text.contains(&format!("\n- ruling {i}\n"));
        assert!(gist != bare, "ruling {i}:\n{text}");
        assert_eq!(gist, i >= 20 - with_gist, "ruling {i}:\n{text}");
    }
    assert!(!text.contains("topical doc"), "{text}");
    assert!(
        text.ends_with(&format!(
            "\n20 standing rulings exceed the {}-byte session budget, so the first \
             {with_gist} carry their gist and the rest only their title; list them with \
             `tasqx memory list --standing` and merge or clear some.",
            tasqx_core::mcp::STANDING_RULINGS_BUDGET
        )),
        "{text}"
    );
    assert!(
        text.len() <= tasqx_core::mcp::STANDING_RULINGS_BUDGET,
        "{} bytes:\n{text}",
        text.len()
    );
}

/// The overflowing store the D246 task tests share: twenty newer rulings on
/// nothing in particular, and the oldest one, about signing keys, last in
/// D157's order. Task 1 is about signing keys, task 2 about nothing in it.
fn signing_store() -> Engine {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    add_doc(
        &engine,
        "signing ruling",
        "Release signing keys rotate every quarter.",
        Some("alpha"),
        true,
    );
    let long = "gisttext ".repeat(40);
    for i in 0..20 {
        add_doc(&engine, &format!("ruling {i}"), &long, Some("alpha"), true);
    }
    for title in ["rotate the release signing keys", "tidy the changelog"] {
        engine
            .task_add(&json!({ "title": title, "project": "alpha" }))
            .unwrap();
    }
    engine
}

fn section_for(engine: &Engine, task: Option<Value>) -> String {
    McpServer::rulings_section(engine, None, task.as_ref())
        .unwrap()
        .expect("a section")
}

/// D246: with a task known, a ruling relevant to it outranks newer irrelevant
/// ones and keeps its gist; without one, D157's order leaves it a title.
#[test]
fn with_a_task_a_relevant_ruling_outranks_newer_irrelevant_ones() {
    let engine = signing_store();
    let gist = "\n- signing ruling: Release signing keys rotate every quarter.";

    let plain = section_for(&engine, None);
    assert!(plain.contains("\n- signing ruling\n"), "{plain}");

    let text = section_for(&engine, Some(json!(1)));
    assert!(text.contains(gist), "{text}");
    assert!(
        text.len() <= tasqx_core::mcp::STANDING_RULINGS_BUDGET,
        "{text}"
    );
    // A task the ruling has nothing to do with leaves D157's order alone.
    assert_eq!(section_for(&engine, Some(json!(2))), plain);
}

/// D246: a ruling pinned on a task (a `pins` link from the task to the doc)
/// arrives in full, first, in every section for that task, and only for it,
/// even when the pins alone outgrow the budget.
#[test]
fn a_ruling_pinned_on_a_task_arrives_in_full_ahead_of_ranking() {
    let engine = signing_store();
    let docs = engine
        .memory_list(&json!({ "standing": true, "limit": 50 }))
        .unwrap();
    let pinned: Vec<String> = (0..14).map(|i| format!("ruling {i}")).collect();
    for d in docs["docs"].as_array().unwrap() {
        if pinned.iter().any(|t| d["title"] == t.as_str()) {
            let to = format!("memory:{}", d["id"].as_str().unwrap());
            engine
                .link_add(&json!({ "from": 2, "to": to, "relation": "pins" }))
                .unwrap();
        }
    }

    let text = section_for(&engine, Some(json!(2)));
    assert!(
        text.len() > tasqx_core::mcp::STANDING_RULINGS_BUDGET,
        "{text}"
    );
    let entries: Vec<&str> = text.lines().filter(|l| l.starts_with("- ")).collect();
    for (i, line) in entries[..14].iter().enumerate() {
        assert!(line.contains(": gisttext"), "entry {i}:\n{text}");
        let title = line[2..].split(':').next().unwrap();
        assert!(pinned.iter().any(|t| t == title), "entry {i}:\n{text}");
    }
    assert_eq!(entries.len(), 21, "each ruling once:\n{text}");
    // Per task: the other task and the plain handshake do not carry the pin.
    for other in [
        section_for(&engine, Some(json!(1))),
        section_for(&engine, None),
    ] {
        assert!(other.contains("\n- ruling 0\n"), "{other}");
    }
}

/// D246: a pinned doc that is not standing is shown once, among the pins,
/// never again as topical fill, and is not counted as a doc left out.
#[test]
fn a_pinned_project_note_is_not_repeated_as_topical_fill() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    add_doc(&engine, "a ruling", "Rule body.", Some("alpha"), true);
    add_doc(&engine, "pinned note", "Note body.", Some("alpha"), false);
    add_doc(&engine, "other note", "Other body.", Some("alpha"), false);
    engine
        .task_add(&json!({ "title": "unrelated work", "project": "alpha" }))
        .unwrap();
    let docs = engine.memory_list(&json!({ "limit": 50 })).unwrap();
    let id = docs["docs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["title"] == "pinned note")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    engine
        .link_add(&json!({ "from": 1, "to": format!("memory:{id}"), "relation": "pins" }))
        .unwrap();

    let text = section_for(&engine, Some(json!(1)));
    assert_eq!(text.matches("pinned note").count(), 1, "{text}");
    assert!(text.contains("\n- other note: Other body."), "{text}");
    assert!(!text.contains("more docs"), "{text}");
}

#[test]
fn the_gist_is_the_first_paragraph_without_frontmatter() {
    let engine = engine();
    add_doc(
        &engine,
        "fm rule",
        "---\nstatus: accepted\n---\n\nFirst   paragraph\nwraps here.\n\nSecond paragraph.",
        None,
        true,
    );
    // A body that is frontmatter alone has no gist: the entry is its title.
    add_doc(
        &engine,
        "bare rule",
        "---\nstatus: accepted\n---\n",
        None,
        true,
    );
    let text = rulings_of(&McpServer::new(&engine, Scope::Write));
    // Newest first: the bare rule was written last.
    assert!(
        text.ends_with("\n- fm rule: First paragraph wraps here."),
        "{text}"
    );
    assert!(text.contains("\n- bare rule\n"), "{text}");
    assert!(!text.contains("---") && !text.contains("Second"), "{text}");
}

/// Read-only sessions get the rulings too: they are what an earlier session
/// decided, and a read-only agent must follow them as much as any other. The
/// section's own prose (here with its footer) names no tool this scope lacks.
#[test]
fn initialize_instructions_under_read_scope_carry_standing_rulings() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    add_doc(&engine, "global rule", "everywhere", None, true);
    for i in 0..40 {
        add_doc(
            &engine,
            &format!("topical {i}"),
            &"word ".repeat(80),
            Some("alpha"),
            false,
        );
    }
    let text = rulings_of(&McpServer::new(&engine, Scope::Read));
    assert!(text.contains("- global rule: everywhere"), "{text}");
    assert!(text.contains("more docs for project alpha"), "{text}");
    let roster = tasqx_core::mcp::tool_roster();
    for name in tool_names_in(&text) {
        assert!(
            roster.iter().any(|(n, w)| *n == name && !*w),
            "the read-scope rulings name {name:?}, not a read tool:\n{text}"
        );
    }
}
