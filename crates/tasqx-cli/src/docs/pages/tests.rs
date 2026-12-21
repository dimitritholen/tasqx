use super::*;
use crate::docs::cli_ref::screen_cmd;
use crate::docs::tests::{doc, page};

/// The text of a page's terminal blocks, as `(command, output)`.
fn blocks(html: &str) -> Vec<(String, String)> {
    let text = |part: &str| -> String {
        let shown = part.split("</pre>").next().unwrap_or_default();
        let shown = shown
            .split('<')
            .filter_map(|p| p.split_once('>'))
            .map(|(_, t)| t);
        let text: String = shown.collect();
        text.replace("&quot;", "\"")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&")
    };
    html.split("<pre class=\"cmd\"")
        .skip(1)
        .map(|block| {
            let output = block
                .split_once("<pre class=\"out")
                .map_or("", |(_, out)| out);
            (text(block), text(output))
        })
        .collect()
}

#[test]
fn every_page_is_in_a_group_and_every_group_has_pages() {
    for group in GROUPS {
        assert!(
            PAGES.iter().any(|p| p.group == group.id),
            "{} is empty",
            group.id
        );
    }
    for page in PAGES.iter() {
        assert!(!group_title(page.group).is_empty());
    }
}

/// A task's number is its place in the order of adding, so the second `add` of
/// the page has to show `#2` or a reader who follows it is lost at step three.
#[test]
fn the_first_tasks_get_the_numbers_a_reader_gets() {
    let blocks = blocks(page("wiki-first-tasks"));
    let adds = blocks
        .iter()
        .filter(|(cmd, out)| cmd.starts_with("tasqx add ") && !out.is_empty());
    let mut seen = 0;
    for (cmd, out) in adds {
        seen += 1;
        assert!(
            out.trim_start().starts_with(&format!("▌ #{seen}  ")),
            "{cmd}: {out}"
        );
    }
    assert!(seen >= 2, "the page adds {seen} tasks");
}

/// A command that files a task in a project nobody made exits 4 for whoever
/// types it.
#[test]
fn every_project_in_a_command_is_one_the_guide_creates() {
    let commands: Vec<String> = blocks(doc())
        .into_iter()
        .flat_map(|(cmd, _)| cmd.lines().map(str::to_string).collect::<Vec<_>>())
        .collect();
    let created: Vec<&str> = commands
        .iter()
        .filter_map(|c| c.strip_prefix("tasqx init ")?.split_whitespace().next())
        .collect();
    // A captured screen ran against the demo store, which has its own projects.
    let names = crate::docs::fixtures::names().iter();
    let captured: Vec<String> = names.map(|n| screen_cmd(n)).collect();
    let writes = |c: &&String| {
        !captured.contains(c)
            && ["add ", "a ", "new ", "modify "]
                .iter()
                .any(|v| c.strip_prefix("tasqx ").is_some_and(|c| c.starts_with(v)))
    };
    let mut named = 0;
    for command in commands.iter().filter(writes) {
        for project in projects_of(command) {
            named += 1;
            assert!(
                created.contains(&project.as_str()),
                "{command}: no `tasqx init {project}`"
            );
        }
    }
    assert!(named > 3, "only {named} projects named");
}

/// The values of `project:`, `proj:` and `--project` in a command.
fn projects_of(command: &str) -> Vec<String> {
    let words: Vec<&str> = command
        .split_whitespace()
        .map(|w| w.trim_matches(['"', '\'']))
        .collect();
    let after_flag = words
        .windows(2)
        .filter(|w| w[0] == "--project")
        .map(|w| w[1]);
    let inline = words.iter().filter_map(|w| {
        w.strip_prefix("project:")
            .or_else(|| w.strip_prefix("proj:"))
    });
    after_flag.chain(inline).map(str::to_string).collect()
}

/// A count that looks too low is what a reader opens this part for.
#[test]
fn the_reports_page_says_which_statuses_count() {
    let page = page("wiki-reports-and-charts");
    let part = page.split_once("id=\"wiki-reports-and-charts--grouping-and-what-counts\"");
    let part = part
        .expect("the section")
        .1
        .split("<h2")
        .next()
        .unwrap_or_default();
    assert!(
        part.contains("cancelled") && part.contains("--all"),
        "{part}"
    );
}

#[test]
fn the_dashboard_page_names_every_key() {
    for key in crate::tui::dashboard::KEYS {
        let shown = format!("<code>{}</code>", crate::html::esc(key.keys));
        assert!(page("cli-dashboard").contains(&shown), "{}", key.keys);
    }
}
