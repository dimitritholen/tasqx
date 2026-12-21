use crate::docs::generate;

/// The MCP page against the roster `tools/list` actually serves.
///
/// This used to compare a hand-written `MCP_TOOLS` table with the server's
/// roster. The table is gone (#647): the page is GENERATED from
/// `mcp::tool_docs()`, so the name and the read/write fence cannot
/// disagree with the server by construction, and the per-tool guards live
/// beside the generator in [`mcp_ref`]. What is left here is what only the
/// whole document can answer — that every tool really reaches the rendered
/// page, and that the counted split sentence is counted from the roster
/// rather than typed.
///
/// Both halves have failed before. The split sentence was prose for three
/// releases while the roster grew, and a tool could be added, renamed or
/// moved across the scope fence with every gate green.
#[test]
fn documented_mcp_tools_match_the_servers_roster() {
    let real = tasqx_core::mcp::tool_roster();
    // Floor: an empty roster would green both loops below while guarding
    // nothing. Fifteen tools shipped; going below that is a decision.
    assert!(
        real.len() >= 15,
        "the MCP roster shrank below the shipped tool set: {}",
        real.len()
    );

    let doc = generate();
    for (name, _) in &real {
        assert!(
            doc.contains(&format!("<code>{name}</code>")),
            "tool `{name}` is served and never rendered onto the page"
        );
        assert!(
            doc.contains(&format!("id=\"mcp-{name}\"")),
            "tool `{name}` has no section to link to"
        );
    }
    let reads = real.iter().filter(|(_, write)| !write).count();
    assert!(
        doc.contains(&format!(
            "{reads} read tools always; {} write tools",
            real.len() - reads
        )),
        "the MCP page's read/write split sentence is not counted from the roster"
    );
}

/// A smoke test on the settings section, and deliberately not more.
///
/// Read this before trusting it: the table is GENERATED from
/// `config::SETTINGS`, so both sides of the assertion come from one
/// constant through one format string and a new setting can never be
/// "missing". Proven by mutation — adding a fourth Setting with no guide
/// entry leaves this green; deleting the `table_owned` call turns it red.
///
/// That is the right state (generated docs cannot drift) but it makes this
/// a check that the section still renders, NOT a coverage guard. An earlier
/// version of this comment invoked the flags guard that "found eleven real
/// gaps" as its peer, which presented a structurally impossible result as
/// evidence of health. The real coverage guard for this area is
/// `every_env_var_is_either_a_registered_setting_or_a_named_exception`,
/// which is mutation-proven load-bearing.
#[test]
fn the_settings_section_renders_every_registered_setting() {
    let doc = generate();
    let missing: Vec<&str> = crate::config::SETTINGS
        .iter()
        .map(|s| s.key)
        .filter(|k| !doc.contains(&format!("<code>{k}</code>")))
        .collect();
    assert!(
        missing.is_empty(),
        "settings the guide never names: {missing:?}"
    );
}

/// The text of every `.rs` file under `dir`, but tests and `skip`.
fn scan_sources(dir: &std::path::Path, skip: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).expect("read the source folder") {
        let path = entry.expect("read a folder entry").path();
        let stem = path.file_stem().unwrap_or_default();
        let skipped = stem == "tests" || skip.iter().any(|s| stem == *s);
        if path.is_dir() && !skipped {
            out.extend(scan_sources(&path, skip));
        } else if !skipped && path.extension().is_some_and(|e| e == "rs") {
            out.push(std::fs::read_to_string(&path).expect("read a source file"));
        }
    }
    out
}

/// Every `TASQX_*` variable the code reads must be declared in SETTINGS or
/// listed here as a deliberate exception. Without this, an env var that
/// overrides behaviour can exist with nothing documenting it — which is
/// exactly the state TASQX_FORCE_COLOR was in when this guard was written.
///
/// Widened since, because the prefix was doing the guarding and the prefix
/// is not the property that matters: `NO_COLOR` and `CLICOLOR_FORCE`
/// override behaviour with exactly the same force as any `TASQX_*`
/// variable, and both escaped this scan for the sole reason that they do
/// not spell `TASQX_` — the guide documented them only after a human
/// noticed. A non-prefixed variable the code reads must now be documented
/// on the page or named an exception here.
#[test]
fn every_env_var_is_either_a_registered_setting_or_a_named_exception() {
    // Not settings: these select a whole store/transport rather than tuning
    // behaviour, and giving them a config layer is a separate decision
    // (see the spec's "out of scope").
    const EXCEPTIONS: &[&str] = &[
        "TASQX_DB",
        "TASQX_SOCK",
        "TASQX_CONFIG_DIR",
        "TASQX_FORCE_COLOR",
        // Different in kind from the rest of this list: set by `build.rs`
        // and read by `env!` at compile time, so it is baked into the
        // binary and cannot be set by a user at all. A config layer for it
        // is not "out of scope" but meaningless.
        "TASQX_BUILD_ID",
        // The shell-completion pair, and neither can be a setting.
        //
        // `TASQX_COMPLETE` selects a transport in the same sense TASQX_SOCK
        // does — it is written by the activation line a shell sources, not
        // by a human tuning behaviour, and `complete::intercept` reads it
        // before argv exists, let alone a config file.
        //
        // `TASQX_NO_COMPLETE_LOOKUP` looks like a setting and deliberately
        // is not: it disables opening the store on a keystroke, and reading
        // `config.toml` to discover that would do the very work being
        // disabled. A switch that can only be honoured after performing the
        // thing it turns off is a switch that does not work. Both are
        // user-facing and belong on the guide page — Task 10 of the
        // completion plan owns that; this list is about the SETTINGS
        // registry, which is a different question.
        "TASQX_COMPLETE",
        "TASQX_NO_COMPLETE_LOOKUP",
        // Test scaffolding of the same kind as TASQX_PANIC_PROBE_CHILD
        // below, and for a related reason: the completion suite drives the
        // shipped binary and asks what it OFFERS, while the lookup budget
        // is a latency property with its own guard. Left alone, the content
        // tests race the machine, and losing that race is spelled as zero
        // candidates at exit 0 — the same output as a broken completer.
        // Documenting it as a switch would invite a user to lengthen the
        // budget, which is the stall it exists to prevent.
        "TASQX_COMPLETE_BUDGET_MS",
        // Test scaffolding, not a switch: `complete.rs`'s panic-silencing
        // guard re-runs itself as a child process and this is how the child
        // knows which side of the fork it is on. Named here rather than
        // spelled without the prefix to dodge the scan, because dodging a
        // drift guard is how the things it hunts get in.
        "TASQX_PANIC_PROBE_CHILD",
        // The same fork marker for `in_config_child`, which
        // re-runs a config test in a process of its own (#94).
        "TASQX_CONFIG_CHILD",
        // The capture pin (D149): an RFC 3339 instant that both
        // `clock::now` doors answer with instead of the wall clock, so a
        // documentation screen rendered today and rendered next month is
        // the same text — writes included, since the engine stamps
        // `created` and `completed` from the same door.
        //
        // Emphatically not a setting, and not on the page. A user who
        // pinned it in `config.toml` would have `list` insist it is still
        // September while their tasks went overdue, which is the one
        // reading of a task list that must never be wrong — and every task
        // they added would be stamped with that day. It belongs with the
        // capture tooling that sets it for one process (`CONTRIBUTING.md`,
        // `scripts/demo-store.py`), is documented in both `clock.rs`
        // modules, and `tasqx about` states it whenever it is in effect.
        "TASQX_NOW",
    ];
    // Read by the capability detector but deliberately not documented as
    // switches: they describe what the terminal IS (set by the terminal,
    // not by a user aiming at tasqx), so a row for them in the override
    // table would invite exactly the hand-tuning the detector exists to
    // make unnecessary.
    // `WT_SESSION` is Windows Terminal saying it is the terminal (task
    // #153), set by it for every tab.
    const TERMINAL_IDENTITY: &[&str] = &["TERM", "COLORTERM", "WT_SESSION"];
    // Read by `complete/activation.rs` to find the user's OWN files, and
    // deliberately not switches. Neither one changes what tasqx does: they
    // answer "which shell are you running" and "where did you put your
    // config", questions whose answers belong to the operating system and
    // to fish respectively. Documenting them in the override table would
    // invite a user to set `SHELL=fish` where `tasqx completions fish` is
    // the spelling.
    //
    // `XDG_CONFIG_HOME` is honoured rather than merely tolerated: fish
    // honours it, and naming `~/.config/fish` for a user who moved their
    // fish config points them at a file fish never reads.
    const USER_ENVIRONMENT: &[&str] = &["SHELL", "XDG_CONFIG_HOME"];
    // clap_complete's bash protocol: the index of the word under the
    // cursor, set by the registration script on every Tab and read by the
    // note-line rewrite in `complete::prepassed` (D241). No person sets it.
    const SHELL_PROTOCOL: &[&str] = &["_CLAP_COMPLETE_INDEX"];
    // They read variables no page lists yet. The rest of `src/` is walked.
    const NOT_SCANNED: &[&str] = &[
        "command",
        "config_cmd",
        "docs",
        "selftest",
        "setup",
        "sync",
        "work",
    ];
    let sources = scan_sources(std::path::Path::new("src"), NOT_SCANNED);
    assert!(!sources.is_empty(), "the walk found no source under src/");

    // TASQX_* rule: a textual scan, comments included — a prefixed mention
    // is either a real variable or documentation of one, and both must
    // resolve to something registered or excepted.
    let mut found: Vec<String> = Vec::new();
    for src in &sources {
        let mut rest = src.as_str();
        while let Some(i) = rest.find("TASQX_") {
            let tail = &rest[i..];
            let end = tail
                .find(|c: char| !(c.is_ascii_uppercase() || c == '_'))
                .unwrap_or(tail.len());
            // `TASQX_` with nothing after it is prose, not a variable —
            // doc comments write `TASQX_*` and the `*` ends the scan.
            if end > "TASQX_".len() {
                found.push(tail[..end].to_string());
            }
            rest = &tail[end..];
        }
    }
    found.sort();
    found.dedup();
    let registered: Vec<&str> = crate::config::SETTINGS
        .iter()
        .filter_map(|s| s.env)
        .collect();
    let orphans: Vec<&String> = found
        .iter()
        .filter(|v| !registered.contains(&v.as_str()) && !EXCEPTIONS.contains(&v.as_str()))
        .collect();
    assert!(
        orphans.is_empty(),
        "env vars with no setting and no exception: {orphans:?}"
    );

    // Non-prefixed rule: only real reads count — `env::var("X")` /
    // `env::var_os("X")` with a literal — because prose mentions a
    // variable in order to explain it, and comments are where NO_COLOR
    // appears most.
    let mut read_vars: Vec<String> = Vec::new();
    for src in &sources {
        for pat in ["env::var(\"", "env::var_os(\""] {
            let mut rest = src.as_str();
            while let Some(i) = rest.find(pat) {
                let tail = &rest[i + pat.len()..];
                if let Some(end) = tail.find('"') {
                    read_vars.push(tail[..end].to_string());
                }
                rest = tail;
            }
        }
    }
    read_vars.sort();
    read_vars.dedup();
    // Floor: the scan must actually see the colour pair, or an edit to the
    // read pattern leaves this half of the guard green and empty.
    for known in ["NO_COLOR", "CLICOLOR_FORCE"] {
        assert!(
            read_vars.iter().any(|v| v == known),
            "the env-read scan no longer finds {known} — pattern rot in this test"
        );
    }
    let doc = generate();
    let undocumented: Vec<&String> = read_vars
        .iter()
        // Prefixed vars answer to the registered-or-excepted rule above.
        .filter(|v| !v.starts_with("TASQX_"))
        .filter(|v| !TERMINAL_IDENTITY.contains(&v.as_str()))
        .filter(|v| !USER_ENVIRONMENT.contains(&v.as_str()))
        .filter(|v| !SHELL_PROTOCOL.contains(&v.as_str()))
        .filter(|v| !doc.contains(&format!("<code>{v}</code>")))
        .collect();
    assert!(
        undocumented.is_empty(),
        "non-TASQX env vars the code reads but the guide never documents: {undocumented:?}"
    );
}

/// The Errors table's Exit column must be `ErrorCode::exit_code`.
///
/// It printed `—` for `unsupported_version` — "this code has no exit
/// status" — while the binary exits 6:
///
/// ```console
/// $ echo '{"tasqx":"2","method":"task.list","params":{}}' | tasqx api ; echo $?
/// 6
/// ```
///
/// Every other row carried a real number, so the dash read as a documented
/// fact rather than a gap. The column is now compared against the mapping
/// that decides it, cell by cell, so renumbering a code reddens here
/// instead of leaving the page asserting a stale literal.
#[test]
fn the_errors_table_exit_column_matches_the_code_mapping() {
    use tasqx_core::ErrorCode;
    // The `headers` attribute `table_owned` now stamps on every `<td>`
    // carries a table-generation-order id, which this test does not
    // predict — strip it so the adjacency check below still pins the two
    // cells next to each other regardless of that id (PR #61 review).
    fn strip_headers_attr(html: &str) -> String {
        let mut out = String::with_capacity(html.len());
        let mut rest = html;
        while let Some(idx) = rest.find(" headers=\"") {
            out.push_str(&rest[..idx]);
            let after = &rest[idx + " headers=\"".len()..];
            let end = after.find('"').expect("a closed headers attribute");
            rest = &after[end + 1..];
        }
        out.push_str(rest);
        out
    }
    let doc = strip_headers_attr(&generate());
    // Membership from the enum. Retyped here, a sixth variant reached this
    // page with the guard green and no row to show for it.
    for code in ErrorCode::all() {
        // The row as `table_owned` renders it: the code cell, then the
        // exit cell. Pinning them ADJACENTLY is the point — asserting the
        // number appears somewhere on the page would pass on any table.
        let want = format!(
            "<td data-label=\"Code\"><code>{}</code></td><td data-label=\"Exit\">{}</td>",
            code.as_str(),
            code.exit_code()
        );
        assert!(
            doc.contains(&want),
            "the Errors table does not give `{}` exit {} — the CLI does",
            code.as_str(),
            code.exit_code()
        );
    }
}

/// The Filters page must show the parser's grammar, not a copy of it.
///
/// It used to show a copy, and the copy rotted exactly as copies do: it still
/// claimed a tag took a bare word after quoted tags shipped, and it named a
/// `WORD` symbol it never defined. Rendering the const removes the second
/// copy; this asserts nobody quietly reintroduces one.
#[test]
fn the_filter_grammar_on_the_page_is_the_parsers_own() {
    let doc = generate();
    let rendered = crate::html::esc(tasqx_core::filter::GRAMMAR);
    assert!(
        doc.contains(&rendered),
        "the Filters page is not rendering `tasqx_core::filter::GRAMMAR` verbatim"
    );
}

/// The filter page tells the reader which values `status:` accepts, and it
/// listed four of the five — `backlog` was missing. That is not a drift risk,
/// it was already wrong in shipped output: DESIGN.md defines `backlog` as a
/// status and documents `tasqx ls status:backlog`, so the guide taught a
/// reader there was no way to find work parked behind a future `wait:` or
/// `scheduled:`. None of the twenty-odd docs guards enumerated statuses, so
/// nothing noticed.
///
/// Derived from `Status::ALL` rather than restating the names: a guard that
/// hand-lists what it checks is the same parallel list it exists to police.
#[test]
fn the_filter_page_documents_every_status_value() {
    let doc = generate();
    let missing: Vec<&str> = tasqx_core::types::Status::ALL
        .into_iter()
        .map(|s| s.as_str())
        .filter(|name| !doc.contains(&format!("<code>{name}</code>")))
        .collect();
    assert!(
        missing.is_empty(),
        "statuses a user can filter on but the guide never names: {missing:?}"
    );
}

/// The architecture figure does not fit a phone at a legible size, so it
/// scrolls — and says so, since a phone draws no scrollbar to hint at it.
#[test]
fn the_architecture_figure_says_it_scrolls_on_a_phone() {
    let doc = generate();
    assert!(doc.contains("<figure class=\"arch\"><figcaption class=\"scrollhint\">"));
    assert!(doc.contains(".scrollhint { display: none;"));
    let (_, narrow) = doc
        .split_once("@media (max-width: 40rem) {")
        .expect("no figure breakpoint");
    assert!(narrow.contains(".scrollhint { display: block;"));
}
