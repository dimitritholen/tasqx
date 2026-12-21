//! Links that resolve: the README's own and those in the guides, whose tool
//! names are read in the same pass.

use super::support::{readme, root};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

/// Every relative link in the README must name a file that exists. The guides
/// list is the load-bearing case: a guide renamed or moved leaves the README
/// 404-ing on the repo's own landing page, and nothing else reads those paths.
/// This is also what pins `docs/guides/token-accounting.md`.
///
/// Since D162 the README sends readers into the wiki for everything it no
/// longer says (`Getting-Started.md#install-fine-print`, `Home.md#honest-edges`),
/// so every relative target is checked, not just the ones under `docs/`, and
/// an anchor must name a heading on the page it points at: the README's own
/// `#install` row and the wiki sections are exactly what a heading rename
/// would silently break.
#[test]
fn readme_relative_links_point_at_files_that_exist() {
    let readme = readme();
    let root = root();
    let mut guides = 0;
    let mut checked = 0;
    let mut anchors = 0;
    let mut rest = readme.as_str();
    while let Some(i) = rest.find("](") {
        let tail = &rest[i + 2..];
        let Some(end) = tail.find(')') else { break };
        let target = &tail[..end];
        rest = &tail[end..];
        // Relative repo paths and anchors only; http(s) is not this test's claim.
        if target.starts_with("http") || target.is_empty() {
            continue;
        }
        let (path, anchor) = match target.split_once('#') {
            Some((p, a)) => (p, Some(a)),
            None => (target, None),
        };
        let page = if path.is_empty() {
            readme.clone()
        } else {
            assert!(
                root.join(path).exists(),
                "the README links {target:?}, and {path:?} does not exist"
            );
            checked += 1;
            fs::read_to_string(root.join(path)).unwrap_or_default()
        };
        if let Some(anchor) = anchor {
            assert!(
                heading_slugs(&page).contains(anchor),
                "the README links {target:?}, and no heading on that page has the anchor {anchor:?}"
            );
            anchors += 1;
        }
        if path.is_empty() {
            continue;
        }
        if path.starts_with("docs/guides/") {
            guides += 1;
        }
    }
    // Floors: the seven worked guides plus the wiki, the license and the three
    // project documents. A scan that finds fewer has lost links, not gained
    // tidiness — move these on purpose or not at all, in either direction: a
    // floor left behind when a guide is added is a guide that can silently
    // vanish again.
    assert!(
        guides >= 7,
        "the README links only {guides} guides under docs/guides/"
    );
    assert!(checked >= 7, "the link scan checked only {checked} paths");
    assert!(anchors >= 4, "the link scan checked only {anchors} anchors");
}

/// GitHub's heading anchors: lowercased, punctuation other than `-` and `_`
/// dropped, spaces turned into hyphens. Lines inside code fences are skipped.
fn heading_slugs(page: &str) -> BTreeSet<String> {
    let mut in_fence = false;
    let mut slugs = BTreeSet::new();
    for line in page.lines() {
        if line.trim_start().starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        let Some(text) = line.strip_prefix('#') else {
            continue;
        };
        if in_fence {
            continue;
        }
        let slug: String = text
            .trim_start_matches('#')
            .trim()
            .to_lowercase()
            .chars()
            .filter_map(|c| match c {
                ' ' => Some('-'),
                c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
                _ => None,
            })
            .collect();
        slugs.insert(slug);
    }
    slugs
}

/// Every relative link in a guide under `docs/guides/` must resolve, and every
/// `tasqx_*` tool it tells an agent to call must exist.
///
/// The README link guard above covers only the README's own links, and the
/// starter-prompt guard in `wiki_claims.rs` covers only that one guide's
/// tool names. Between the two, a guide under `docs/guides/` can link a
/// renamed neighbour, or tell an agent to call a renamed tool, and nothing in
/// the build notices — the reader hits the 404, or the MCP server's `unknown
/// tool`, before either of those guards would.
///
/// Parsing is deliberately minimal, matching the two guards it generalises:
/// `](target)` spans for links and `tasqx_` runs for tool names, no markdown
/// model. Every scan pins a floor so an empty pass cannot read as a clean one.
#[test]
fn every_guide_links_files_that_exist_and_names_tools_that_exist() {
    let dir = root().join("docs/guides");
    let mut guides: Vec<PathBuf> = fs::read_dir(&dir)
        .expect("docs/guides is readable")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "md"))
        .collect();
    guides.sort();
    assert!(
        guides.len() >= 6,
        "found only {} guides under docs/guides/ — this guard is checking \
         almost nothing",
        guides.len()
    );

    let roster = tasqx_core::mcp::tool_roster();
    let mut checked_links = 0;
    let mut named: Vec<(String, String)> = Vec::new();

    for guide in &guides {
        let text = fs::read_to_string(guide)
            .unwrap_or_else(|e| panic!("{} is readable: {e}", guide.display()));
        let name = guide.file_name().unwrap().to_string_lossy();

        // Every `](target)` span. http(s) links, bare anchors and empty
        // targets are not this guard's business.
        let mut rest = text.as_str();
        while let Some(i) = rest.find("](") {
            let tail = &rest[i + 2..];
            let Some(end) = tail.find(')') else { break };
            let target = &tail[..end];
            rest = &tail[end..];
            if target.starts_with("http") || target.starts_with('#') || target.is_empty() {
                continue;
            }
            let target = target.split('#').next().unwrap_or(target);
            assert!(
                dir.join(target).exists(),
                "{name} links {target:?}, which does not exist — a reader \
                 following that link from the guide's page on the repo gets a \
                 404"
            );
            checked_links += 1;
        }

        // Every `tasqx_…` run, the same loop as the starter-prompt guard
        // in `wiki_claims.rs`.
        let mut rest = text.as_str();
        while let Some(i) = rest.find("tasqx_") {
            let tail = &rest[i..];
            let end = tail
                .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .unwrap_or(tail.len());
            let run = &tail[..end];
            rest = &tail[end..];
            // `tasqx_*` alone is the tool family, not a name to chase.
            if run == "tasqx_" {
                continue;
            }
            // `mcp__tasqx__tasqx_complete_task`, the hook matcher spelling in
            // self-improving-agent.md, names the real tool after the double
            // underscore, so the tool name is what follows it.
            let tool = run.strip_prefix("tasqx__").unwrap_or(run);
            named.push((name.to_string(), tool.to_string()));
        }
    }

    assert!(
        checked_links >= 5,
        "the link scan across docs/guides/ checked only {checked_links} paths \
         — an empty scan must not pass as a clean one"
    );

    named.sort();
    named.dedup();
    let distinct: BTreeSet<&str> = named.iter().map(|(_, tool)| tool.as_str()).collect();
    assert!(
        distinct.len() >= 10,
        "the tool-name scan across docs/guides/ found only {distinct:?} — an \
         empty scan must not pass as a clean one"
    );

    for (guide, tool) in &named {
        assert!(
            roster.iter().any(|(n, _)| *n == tool),
            "{guide} tells an agent to call {tool:?}, which is not in the MCP \
             roster: {:?}",
            roster.iter().map(|(n, _)| *n).collect::<Vec<_>>()
        );
    }
}
