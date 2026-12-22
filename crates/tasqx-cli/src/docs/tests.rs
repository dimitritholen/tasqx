//! What has to hold for the document as a whole.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use super::{generate, refs};

/// The whole document, rendered once: every test of the guide reads it.
pub(super) fn doc() -> &'static str {
    static DOC: LazyLock<String> = LazyLock::new(generate);
    &DOC
}

/// The markup of one page, without the pages after it.
pub(super) fn page(id: &str) -> &'static str {
    static PAGES: LazyLock<BTreeMap<&str, &str>> = LazyLock::new(|| {
        let pages = doc().split("<section class=\"page\" id=\"").skip(1);
        pages
            .map(|rest| {
                let id = rest.split('"').next().expect("an id is closed");
                (
                    id,
                    rest.split("</section>").next().expect("a page is closed"),
                )
            })
            .collect()
    });
    PAGES.get(id).unwrap_or_else(|| panic!("no page `{id}`"))
}

pub(super) fn ids_of(html: &str) -> Vec<&str> {
    attribute(html, " id=\"")
}

/// The values of one attribute, written as `open`: ` id="`.
pub(super) fn attribute<'a>(html: &'a str, open: &str) -> Vec<&'a str> {
    html.split(open)
        .skip(1)
        .map(|rest| rest.split('"').next().expect("a value is closed"))
        .collect()
}

/// The document's markup, without its stylesheet, its script and what is shown
/// in a terminal block. An address there is text for a shell.
fn markup() -> String {
    let body = doc().split_once("<body>").expect("a body").1;
    let body = body.split_once("<script>").expect("a script").0;
    without_blocks(body)
}

fn without_blocks(html: &str) -> String {
    html.split("<pre")
        .enumerate()
        .map(|(i, piece)| match i {
            0 => piece,
            _ => piece.split_once("</pre>").expect("a pre is closed").1,
        })
        .collect()
}

/// The pieces of text between the tags of `html`.
fn texts(html: &str) -> impl Iterator<Item = &str> {
    html.split('<')
        .filter_map(|piece| piece.split_once('>'))
        .map(|(_, text)| text)
}

#[test]
fn it_is_one_document_with_its_style_and_script_inside() {
    let doc = doc();
    assert!(doc.starts_with("<!doctype html>"));
    assert!(doc.trim_end().ends_with("</html>"));
    for once in [
        "<html",
        "<style>",
        "<script",
        "<main",
        "<title>tasqx documentation",
    ] {
        assert_eq!(doc.matches(once).count(), 1, "{once}");
    }
    assert!(doc.len() > 1_000_000, "only {} bytes", doc.len());
}

/// The file opens anywhere and forever, so nothing in it may make the browser
/// ask a server for something. A link is followed by the reader, not the page.
#[test]
fn it_asks_no_server_for_anything() {
    for asks in ["@import", "url(", "<iframe", "<object", "fetch(", "XMLHttp"] {
        assert!(!doc().contains(asks), "`{asks}` can start a request");
    }
    // A picture is in the file itself, as a `data:` address.
    for attr in ["src=", "srcset="] {
        let inline = format!("{attr}\"data:image/webp;base64,");
        assert_eq!(
            doc().matches(attr).count(),
            doc().matches(&inline).count(),
            "`{attr}` can start a request"
        );
    }
    let links = attribute(doc(), "<link rel=\"icon\" href=\"");
    assert_eq!(doc().matches("<link").count(), links.len());
    assert!(links.iter().all(|l| l.starts_with("data:image/svg+xml,")));

    let code = [super::style::css(), super::style::script()].concat();
    assert!(
        !code.contains("://"),
        "the style or the script names an address"
    );
    let namespace = " xmlns=\"http://www.w3.org/2000/svg\"";
    for tag in markup()
        .replace(namespace, "")
        .split('<')
        .filter(|t| t.contains("://"))
    {
        let (tag, text) = tag.split_once('>').expect("a closed tag");
        assert!(
            !tag.contains("://") || tag.starts_with("a href=\"https://"),
            "an address outside a link: <{tag}>"
        );
        let named = text
            .split("://")
            .skip(1)
            .any(|t| t.starts_with(char::is_alphanumeric));
        assert!(!named || tag.starts_with("code"), "{text}");
    }
}

#[test]
fn every_link_leads_somewhere() {
    let markup = markup();
    let ids: BTreeSet<&str> = ids_of(&markup).into_iter().collect();
    let links = attribute(&markup, "href=\"");
    let dead: Vec<&&str> = links
        .iter()
        .filter(|l| match l.strip_prefix('#') {
            Some(id) => !ids.contains(id),
            None => !l.starts_with("https://github.com/dimitritholen/"),
        })
        .collect();
    assert!(dead.is_empty(), "{dead:?}");
    assert!(links.len() > 1500, "only {} links read", links.len());
}

#[test]
fn every_id_is_given_once() {
    let markup = markup();
    let ids = ids_of(&markup);
    let mut seen = BTreeSet::new();
    let twice: Vec<&&str> = ids.iter().filter(|id| !seen.insert(**id)).collect();
    assert!(twice.is_empty(), "{twice:?}");
}

/// The numbers of decisions and issues are for who changes the code.
#[test]
fn the_text_names_no_decision_and_no_issue() {
    let markup = markup();
    let named: Vec<&str> = texts(&markup).filter(|t| refs::strip(t) != *t).collect();
    assert!(named.is_empty(), "{named:?}");
}

/// A builder that escapes markup it meant, or forgets to turn a backtick into
/// code, still gives valid HTML: only the text a reader sees shows it.
#[test]
fn no_markup_shows_as_text() {
    let markup = markup();
    for text in texts(&markup).filter(|t| !t.is_empty()) {
        for tag in ["&lt;code&gt;", "&lt;/", "&lt;em&gt;", "&lt;a href", "`"] {
            let quoted = text.contains("no `docs` section");
            assert!(!text.contains(tag) || quoted, "{tag} in {text:?}");
        }
    }
    assert!(
        doc().contains("&lt;addr&gt;"),
        "a placeholder stays escaped"
    );
}

#[test]
fn every_page_opens_with_one_title_and_a_lead() {
    let ids = attribute(doc(), "<section class=\"page\" id=\"");
    assert!(ids.len() > 150, "only {} pages", ids.len());
    for id in ids {
        let page = page(id);
        assert_eq!(page.matches("<h1").count(), 1, "`{id}`");
        assert_eq!(page.matches("class=\"lead\"").count(), 1, "`{id}`");
        let after = page.split_once("</h1>").expect("a title").1.trim_start();
        assert!(
            after.starts_with("<p class=\"lead\">"),
            "`{id}` opens with {after:.40}"
        );
    }
}

/// The store's place on this system, as `db_path()` builds it.
#[test]
fn the_store_is_where_the_guide_says() {
    let project = directories::ProjectDirs::from("dev", "tasqx", "tasqx").expect("a data dir");
    let store = project.data_dir().join("tasks.db");
    let written = if cfg!(windows) {
        "%APPDATA%\\tasqx\\tasqx\\data\\tasks.db"
    } else if cfg!(target_os = "macos") {
        "~/Library/Application Support/dev.tasqx.tasqx/tasks.db"
    } else {
        "~/.local/share/tasqx/tasks.db"
    };
    let data = directories::BaseDirs::new()
        .expect("a home")
        .data_dir()
        .to_path_buf();
    let data = if cfg!(windows) {
        std::env::var("APPDATA").expect("APPDATA").into()
    } else {
        data
    };
    let below = store
        .strip_prefix(&data)
        .expect("the store is below the data dir");
    assert!(written.ends_with(&*below.to_string_lossy()), "{below:?}");
    assert!(page("wiki-exit-codes-and-files").contains(written));
}

/// The home page's session is the four first commands as they were captured,
/// each with a note in words under it, so it cannot drift from the binary.
#[test]
fn the_home_page_plays_the_first_four_commands_from_their_captures() {
    let home = page("overview");
    let session = home
        .split_once("<div class=\"session\">")
        .expect("a session on the home page")
        .1;
    let steps: Vec<&str> = session.split("<li>").skip(1).take(4).collect();
    let commands = [
        ("tasqx init work", "first-init"),
        (
            "tasqx add 'Ship the pricing page due:friday !high +web'",
            "first-add",
        ),
        ("tasqx next", "first-next"),
        ("tasqx done 1", "first-done"),
    ];
    assert_eq!(steps.len(), commands.len(), "{session:.400}");
    for (step, (cmd, name)) in steps.iter().zip(commands) {
        let captured = super::term::term_screen(cmd, name);
        let (before, note) = step.split_once(&captured).expect("the captured screen");
        assert!(
            before.trim().is_empty(),
            "{name}: something above the screen"
        );
        let note = note.trim_start();
        assert!(
            note.starts_with("<p>") && note.contains("</p>"),
            "{name}: no note under the screen"
        );
    }
}
