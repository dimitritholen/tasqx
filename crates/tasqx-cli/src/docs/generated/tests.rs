use super::*;
use crate::docs::tests::page;

mod env;

/// The table is written by hand, with a sentence per setting. So it is held to
/// the registry: every setting is a row, with its default, and every row is a
/// setting.
#[test]
fn the_settings_table_is_the_registry() {
    let page = page("wiki-settings-and-themes");
    let table = page.split_once("id=\"wiki-settings-and-themes--every-setting\"");
    let table = table
        .expect("the section")
        .1
        .split("</table>")
        .next()
        .unwrap_or_default();
    for s in crate::config::SETTINGS {
        let row = table
            .split("<tr>")
            .find(|r| r.contains(&format!("<code>{}</code>", s.key)));
        let row = row.unwrap_or_else(|| panic!("no row for `{}`", s.key));
        assert!(
            row.contains(s.default),
            "`{}` defaults to {}: {row}",
            s.key,
            s.default
        );
    }
    assert_eq!(
        table.matches("<tr>").count(),
        crate::config::SETTINGS.len() + 1
    );
}

/// The Errors table's Exit column is `ErrorCode::exit_code`. It once gave none
/// for `unsupported_version`, while the program exits 6.
#[test]
fn the_errors_table_exit_column_matches_the_code_mapping() {
    for code in tasqx_core::ErrorCode::all() {
        let (name, exit) = (code.as_str(), code.exit_code());
        let row = format!("<tr><td><code>{name}</code></td><td data-label=\"Exit\">{exit}</td>");
        assert!(page("api").contains(&row), "`{name}` exits {exit}");
        let row = page("wiki-exit-codes-and-files")
            .split("<tr>")
            .find(|r| r.contains(&format!("<code>{name}</code>")));
        assert!(
            row.is_some_and(|r| r.contains(&format!("<td><code>{exit}</code></td>"))),
            "`{name}`"
        );
    }
}

/// A copy of the grammar rotted once: it still said a tag was a bare word after
/// quoted tags shipped.
#[test]
fn the_filter_grammar_on_the_page_is_the_parsers_own() {
    let grammar = crate::html::esc(&refs::strip(tasqx_core::filter::GRAMMAR));
    assert!(page("filters").contains(&grammar));
}

/// The page listed four of the five statuses once, so a reader found no way to
/// see the tasks that wait for a date.
#[test]
fn the_filter_page_documents_every_status_value() {
    for status in tasqx_core::types::Status::ALL {
        let name = format!("<code>{}</code>", status.as_str());
        assert!(page("filters").contains(&name), "{name}");
    }
}

/// The picture does not fit a phone at a size one can read, so it scrolls, and
/// says so: a phone draws no scrollbar.
#[test]
fn the_architecture_figure_says_it_scrolls_on_a_phone() {
    assert!(ARCH_SVG.starts_with("<figure class=\"arch\"><figcaption class=\"scrollhint\">"));
    assert!(page("api").contains(ARCH_SVG));
}
