use super::arguments::forwarded;
use super::*;
use crate::docs::tests::{doc, page};

/// The pages are the roster `tools/list` serves, and the counts in the prose
/// are counted.
#[test]
fn every_tool_has_a_page_and_every_page_is_a_tool() {
    let roster = tasqx_core::mcp::tool_roster();
    assert!(roster.len() >= 15, "the roster shrank to {}", roster.len());
    for (name, write) in &roster {
        let page = page(&format!("mcp-{name}"));
        assert!(
            page.contains(&format!("It needs {} scope.", scope_word(*write))),
            "`{name}`"
        );
    }
    let pages = doc()
        .matches("<section class=\"page\" id=\"mcp-tasqx_")
        .count();
    assert_eq!(pages, roster.len());

    let reads = roster.iter().filter(|(_, write)| !write).count();
    let counted = format!(
        "lists {reads} tools. The {} that write",
        roster.len() - reads
    );
    assert!(page("mcp").contains(&counted), "{counted}");
}

#[test]
fn every_tool_links_the_methods_it_calls() {
    for tool in TOOLS.iter() {
        let page = page(&format!("mcp-{}", tool.name));
        for a in &tool.actions {
            let link = format!("href=\"#api-{}\"", a.method);
            assert!(
                page.contains(&link),
                "`{}` does not link `{}`",
                tool.name,
                a.method
            );
        }
    }
}

/// An argument the method itself would refuse is labelled, and no other is. A
/// caller who copies an unlabelled one to the JSON API gets a `bad_request`.
#[test]
fn arguments_are_described_and_only_the_transports_own_are_labelled() {
    for tool in TOOLS.iter() {
        for row in arguments(tool) {
            let name = format!("`{}.{}`", tool.name, row.name);
            assert!(row.html_desc.len() > 8, "{name} has no description");
            assert!(!row.ty.is_empty(), "{name} has no type");
            let labelled = row.html_desc.contains("MCP only");
            let reaches = forwarded(tool, &row.name).is_some() || tool.is_group(&row.name);
            assert_eq!(labelled, !reaches, "{name}");
        }
    }
}

#[test]
fn the_methods_without_a_tool_are_named_with_their_reasons() {
    let unexposed = tasqx_core::mcp::unexposed_methods();
    assert!(
        unexposed.len() >= 10,
        "the table shrank to {}",
        unexposed.len()
    );
    for (method, why) in unexposed {
        let row = format!(
            "<tr><td>{}</td><td>{}",
            code_link(&format!("api-{method}"), method),
            describe(why)
        );
        let shown = crate::docs::refs::strip(&row);
        assert!(
            page("mcp").contains(&shown) || page("mcp").contains(&row),
            "{row}"
        );
    }
}
