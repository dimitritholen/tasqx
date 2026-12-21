//! Claims that moved from the README into a wiki page or a guide (D162).

use super::support::{readme, root, wiki, word};
use crate::common;
use std::fs;

/// The backtick-quoted spans of `s`, in order.
fn ticked(s: &str) -> Vec<String> {
    s.split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_string)
        .collect()
}

/// The wiki's AI Agents page restates the whole MCP roster: the total, the
/// read/write split, and every tool by name. All of it was free prose with
/// nothing behind it — the same state the HTML guide's tool table was in, on
/// the page the README's "Connect your agent" sends an agent operator to. The
/// roster lived in the README itself until D162 moved it there.
#[test]
fn the_agents_page_mcp_tool_roster_matches_the_server() {
    const PAGE: &str = "Connect-Your-Agent.md";
    let page = wiki(PAGE);
    let roster = tasqx_core::mcp::tool_roster();
    // Floor: fifteen tools shipped; a shrunken roster greening the loops below
    // would be a change worth failing on anyway.
    assert!(
        roster.len() >= 15,
        "the MCP roster shrank below the shipped tool set: {}",
        roster.len()
    );
    let mut reads: Vec<String> = roster
        .iter()
        .filter(|(_, write)| !write)
        .map(|(n, _)| n.to_string())
        .collect();
    let mut writes: Vec<String> = roster
        .iter()
        .filter(|(_, write)| *write)
        .map(|(n, _)| n.to_string())
        .collect();

    // The counts are counted, not trusted: "Fifteen tools", "Five reads:",
    // "Ten writes:" must all be the words the roster adds up to.
    let total_claim = format!("{} tools", word(roster.len()));
    let reads_claim = format!("{} reads:", word(reads.len()));
    let writes_claim = format!("{} writes:", word(writes.len()));
    for claim in [&total_claim, &reads_claim, &writes_claim] {
        assert!(
            page.contains(claim.as_str()),
            "{PAGE} no longer says {claim:?} — the roster moved and the prose did not"
        );
    }

    // The listed names, both directions. The page spells them unprefixed and
    // says "(all prefixed `tasqx_`)" once, so the prefix is restored before
    // comparing. The reads list runs from its claim to the writes claim; the
    // writes list runs to the prefix note that closes it.
    let r0 = page.find(&reads_claim).expect("a reads list") + reads_claim.len();
    let r1 = page[r0..]
        .find(&writes_claim)
        .expect("a writes list after the reads")
        + r0;
    let w1 = page[r1..]
        .find("(all prefixed")
        .expect("the prefix note that closes the writes list")
        + r1;
    let mut listed_reads: Vec<String> = ticked(&page[r0..r1])
        .into_iter()
        .map(|t| format!("tasqx_{t}"))
        .collect();
    let mut listed_writes: Vec<String> = ticked(&page[r1..w1])
        .into_iter()
        .map(|t| format!("tasqx_{t}"))
        .collect();
    listed_reads.sort();
    listed_writes.sort();
    reads.sort();
    writes.sort();
    assert_eq!(
        listed_reads, reads,
        "{PAGE}'s read-tool list has drifted from the roster"
    );
    assert_eq!(
        listed_writes, writes,
        "{PAGE}'s write-tool list has drifted from the roster"
    );

    // Anywhere else the page, or the README that sends readers to it, names a
    // tool by its full `tasqx_*` spelling, that tool must exist — a renamed
    // tool leaves its old name behind in running prose, which the list
    // comparison above cannot see.
    for (name, text) in [(PAGE, page), ("README", readme())] {
        for span in ticked(&text) {
            let Some(rest) = span.strip_prefix("tasqx_") else {
                continue;
            };
            if rest.is_empty() || !rest.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
                continue; // `tasqx_` itself (the prefix note), or not a tool name
            }
            assert!(
                roster.iter().any(|(n, _)| *n == span),
                "{name} names `{span}`, which the MCP server does not serve"
            );
        }
    }
}

/// The binary pointed at a scratch store, off the daemon. `manual` and
/// `completions` dispatch before the store opens, so the path is never created;
/// it is set so that a verb that does open one can never reach the real store.
fn isolated_tasqx() -> std::process::Command {
    common::bin_isolated()
}

/// The wiki's Shell Completion page prints an activation line per shell, by
/// hand, and that is the worst place in it for a hand-kept copy. (The README
/// carried the same lines until D162; the page is where they live now.)
///
/// The failure it invites is total and silent. A line carrying `clap_complete`'s
/// generic `COMPLETE` instead of `TASQX_COMPLETE` looks right, is what every
/// clap tutorial shows, and activates nothing at all — `complete::intercept`
/// reads `TASQX_COMPLETE` and returns immediately for anything else. The reader
/// pastes it into their startup file, opens a new shell, presses Tab, and gets
/// the shell's own filename completion, with no error printed anywhere and
/// nothing to search for. The same is true of a line that goes stale by one
/// character.
///
/// So the lines are not compared against a second copy kept in this test. They
/// are compared against what the BINARY prints, for every shell
/// `Shells::builtins()` names — the same registry `tasqx completions` resolves
/// its argument out of, and the same one `activation::ACTIVATIONS` is guarded
/// against. Upstream gaining a sixth shell, the activation shape changing, or a
/// wiki line edited by hand all fail here.
/// # Both documents, and both halves of each row
///
/// The first version of this guard checked the README only, and only the LINE.
/// Review measured both gaps and both were reachable with the whole suite green:
///
///  * `manual.rs`'s `Topic::Completion` keeps a SECOND hand-written copy of all
///    five lines and targets, and it is the copy `tasqx manual completion` and
///    `tasqx docs` render — the primary in-tool surface for this feature, since
///    `COMMAND_REF`'s `completions` entry points at that topic. A mutation
///    putting clap's generic `COMPLETE` into the manual's bash line left every
///    test passing.
///  * The TARGET file was unguarded in both. `~/.bashrc` drifting to
///    `~/.bash_profile` is the classic silent failure here: a non-login
///    interactive bash reads `.bashrc` and never the other, so the reader pastes
///    a correct line into a file their shell does not source and gets no error
///    anywhere. A mutation making exactly that edit also passed.
///
/// So one loop covers both documents and asserts both halves, out of the binary
/// rather than out of a list kept here. The target comes from `--json`, which is
/// `activation::target_path` — and is
/// `null` for PowerShell, which deliberately has no knowable target.
#[test]
fn both_documents_carry_the_activation_lines_and_targets_the_binary_prints() {
    let manual = isolated_tasqx()
        .args(["manual", "completion"])
        .output()
        .expect("render the manual's completion topic");
    assert!(manual.status.success(), "`tasqx manual completion` failed");
    let manual = String::from_utf8_lossy(&manual.stdout).into_owned();

    let mut checked = 0;
    for shell in clap_complete::env::Shells::builtins().names() {
        let out = isolated_tasqx()
            .args(["--json", "completions", shell])
            .output()
            .unwrap_or_else(|e| panic!("run `tasqx completions {shell}`: {e}"));
        assert!(
            out.status.success(),
            "`tasqx completions {shell}` failed: {:?}",
            String::from_utf8_lossy(&out.stderr)
        );
        let printed: serde_json::Value =
            serde_json::from_slice(&out.stdout).expect("completions prints one JSON object");
        let line = printed["line"].as_str().unwrap_or_default();
        assert!(
            !line.is_empty(),
            "`tasqx completions {shell}` reported no line to compare against"
        );

        let page = wiki("Settings-and-Themes.md");
        for (name, text) in [("Settings-and-Themes.md", &page), ("the manual", &manual)] {
            assert!(
                text.contains(line),
                "{name} does not carry the {shell} activation line the binary \
                 prints, so a reader who pastes what it says gets a shell that \
                 completes nothing and says nothing. Expected to find:\n  {line}"
            );
            // `null` for PowerShell, which refuses to guess `$PROFILE`; both
            // documents say `$PROFILE` in prose instead and there is nothing to
            // compare that against.
            if let Some(target) = printed["target"].as_str() {
                // Compared on the `~`-relative tail rather than the absolute
                // path: the documents write `~/.bashrc`, which is what a reader
                // needs, while the binary reports this machine's home.
                let tail = target.replace('\\', "/");
                let tail = tail.rsplit_once("/.").map(|(_, t)| format!(".{t}"));
                let Some(tail) = tail else { continue };
                assert!(
                    text.contains(&tail),
                    "{name} does not name the file the {shell} line belongs in. \
                     The binary installs to {target}, whose tail is {tail:?}. A \
                     document naming a different file sends the reader to one \
                     their shell never reads — no error, no completion, nothing \
                     to search for."
                );
            }
        }
        checked += 1;
    }
    // Floor: the five shells this feature ships for. An empty registry would
    // otherwise make the loop above a clean pass over nothing.
    assert!(
        checked >= 5,
        "only {checked} shells were checked; `Shells::builtins()` shrank and \
         this guard is covering less than the documents claim"
    );
}

/// Neither the README nor the dashboard page may tell a reader that a bare
/// `tasqx` prints the table.
///
/// D58 gave that invocation a second meaning, and the README is the surface a
/// visitor reads first. It is pinned here because NOTHING else looks at prose:
/// mutating any sentence in README.md or under `docs/` leaves the whole suite
/// green — measured, by rewriting four of them in a scratch clone. That is the
/// class of drift this repo otherwise has no answer to, and rather than pretend
/// the general case is covered, this guard pins the one claim that just became
/// wrong and the one word that makes it conditional.
///
/// The condition used to be stated in the README's own dashboard section. D162
/// moved that detail to the wiki's dashboard page, so the condition is read
/// there, and the stale spellings are refused in both files.
#[test]
fn the_dashboard_page_does_not_promise_a_table_from_a_bare_tasqx() {
    const PAGE: &str = "Dashboard-and-Live-View.md";
    const HEADING: &str = "## tasqx dashboard";
    let page = wiki(PAGE);

    // The dashboard must be documented at all.
    assert!(
        page.contains(HEADING),
        "{PAGE} must tell a reader what a bare `tasqx` now opens"
    );

    // And the condition must be stated as the streams, not as a guess about
    // intent: nothing reads a `CI` variable, so a caller with a pty is on the
    // interactive side however unattended it is.
    let dashboard = page
        .split(HEADING)
        .nth(1)
        .expect("checked above")
        .split("\n## ")
        .next()
        .expect("a section has a body");
    for needed in ["stdin", "stdout", "pty", "tasqx list"] {
        assert!(
            dashboard.contains(needed),
            "{PAGE}'s dashboard section must mention {needed:?} — a reader who \
             skips it and shells out from an agent gets a hang, not a table"
        );
    }

    // The old sentence, in any of its spellings, is now false.
    for (name, text) in [("README", readme()), (PAGE, page)] {
        for stale in [
            "bare `tasqx` lists your working set",
            "Bare `tasqx` is the working set",
            "bare `tasqx` shows your working set",
        ] {
            assert!(
                !text.contains(stale),
                "{name} still says {stale:?}, which is only true off a terminal"
            );
        }
    }
}

/// Every `tasqx_*` tool the agent starter prompt tells an agent to call must
/// exist, and the two halves it splits on must have the scopes it claims.
///
/// That guide is a block of text a reader pastes into a client's instructions
/// file, where it becomes the only thing telling an agent to use memory at all.
/// Nothing downstream validates it: a renamed tool leaves the paste naming a
/// method the server answers `unknown tool` to, and the reader finds out when an
/// agent stops storing anything — which looks exactly like an agent that chose
/// not to. Prose is the one surface in this repo with no generator behind it,
/// so it gets a gate instead.
///
/// The scope halves are pinned as well as the names, because the guide's whole
/// structure rests on them: it promises the searching half works under a
/// read-only server and that the storing half is what `--scope write` buys. If
/// `tasqx_search_memory` ever became a write tool, the advice to run read-only
/// first would quietly stop working while every name in the file still resolved.
#[test]
fn the_agent_starter_prompt_names_tools_that_exist() {
    let guide = fs::read_to_string(root().join("docs/guides/agent-starter-prompt.md"))
        .expect("docs/guides/agent-starter-prompt.md is readable");

    let roster = tasqx_core::mcp::tool_roster();
    let scope_of = |name: &str| roster.iter().find(|(n, _)| *n == name).map(|(_, w)| *w);

    // Every `tasqx_…` run in the prose, however it is punctuated around.
    let mut named: Vec<String> = Vec::new();
    let mut rest = guide.as_str();
    while let Some(i) = rest.find("tasqx_") {
        let tail = &rest[i..];
        let end = tail
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .unwrap_or(tail.len());
        let run = &tail[..end];
        // The guide writes `tasqx_*` for "the tool family", which stops the run
        // at the underscore and is not a tool name. Anything with nothing after
        // the prefix is that, not a rename to chase.
        if run.len() > "tasqx_".len() {
            named.push(run.to_string());
        }
        rest = &tail[end..];
    }
    named.sort();
    named.dedup();
    assert!(
        named.len() >= 5,
        "the scan found only {named:?} — an empty scan must not pass as a clean one"
    );

    for name in &named {
        assert!(
            scope_of(name).is_some(),
            "the starter prompt tells an agent to call {name:?}, which is not in \
             the MCP roster: {:?}",
            roster.iter().map(|(n, _)| *n).collect::<Vec<_>>()
        );
    }

    assert_eq!(
        scope_of("tasqx_search_memory"),
        Some(false),
        "the guide promises the searching half works under a read-only server"
    );
    for w in ["tasqx_memory", "tasqx_annotate_task"] {
        assert_eq!(
            scope_of(w),
            Some(true),
            "the guide promises {w} is what `--scope write` buys"
        );
    }
}
