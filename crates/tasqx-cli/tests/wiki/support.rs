//! The pages these guards read, and how a page is cut into chunks and code.

use std::fs;
use std::path::{Path, PathBuf};

/// The wiki directory, two levels above this crate's manifest.
pub(super) fn wiki_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/wiki")
}

/// Every wiki page, as `(file name, content)`.
pub(super) fn pages() -> Vec<(String, String)> {
    let mut pages: Vec<(String, String)> = fs::read_dir(wiki_dir())
        .expect("docs/wiki exists")
        .map(|e| e.expect("readable dir entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "md"))
        .map(|p| {
            let name = p
                .file_name()
                .expect("a file has a name")
                .to_string_lossy()
                .into_owned();
            (name, read_text(&p))
        })
        .collect();
    pages.sort();
    // Floor: the wiki shipped with Home plus thirteen topic pages. Fewer means
    // pages were lost, not that the scans over them may quietly cover less.
    assert!(
        pages.len() >= 14,
        "docs/wiki holds only {} .md pages — where did the rest go?",
        pages.len()
    );
    pages
}

/// Every wiki page, plus the workspace README.
///
/// For the prose guards whose README twin D162 retired: the README stopped
/// carrying an exit-code roster and the dashboard's panel history, and a guard
/// that insisted on finding them there would have had to be deleted with them.
/// Scanning the README beside the wiki keeps the rule on it — a roster or a
/// retired panel that creeps back is judged exactly like one on a page — while
/// the floors stay the wiki's.
pub(super) fn pages_and_readme() -> Vec<(String, String)> {
    let mut all = pages();
    let readme = wiki_dir().join("../../README.md");
    all.push(("README.md".to_string(), read_text(&readme)));
    all
}

/// A docs file's text with CRLF line endings turned into LF.
///
/// A Windows checkout under `core.autocrlf=true` hands the tests CRLF, and
/// [`chunks`] splits on `"\n\n"`, which `"\r\n\r\n"` never matches: a page
/// becomes one chunk per bullet run, kilobytes long, and the retired-panel
/// guard read a `DUE` column header in a `watch` capture as a panel named in
/// a `[dashboard]` bullet. Every reader goes through here so the checks see
/// the same text on every platform.
pub(super) fn read_text(p: &Path) -> String {
    fs::read_to_string(p)
        .unwrap_or_else(|e| panic!("{} is readable: {e}", p.display()))
        .replace("\r\n", "\n")
}

/// A CRLF checkout of a page chunks exactly like the LF one.
///
/// The CRLF copy lives in a directory of its own. A fixed path under
/// `CARGO_TARGET_TMPDIR` was one file for every concurrent `cargo test` of the
/// same target dir, and one run truncating it to rewrite it handed another
/// run an empty page to read (#87).
#[test]
fn a_crlf_page_chunks_like_its_lf_original() {
    let lf = read_text(&wiki_dir().join("Dashboard-and-Live-View.md"));
    assert!(!lf.contains('\r'), "the LF page already carries a CR");
    let dir = tempfile::tempdir().expect("a scratch dir can be made");
    let crlf = dir.path().join("Dashboard-and-Live-View.md");
    fs::write(&crlf, lf.replace('\n', "\r\n")).expect("scratch file is writable");
    assert_eq!(chunks(&read_text(&crlf)), chunks(&lf));
}

/// Paragraph-ish chunks: blank-line blocks, split again at bullet starts.
///
/// Without the second split a bullet list is one paragraph, and a claim made
/// in one bullet satisfies a check aimed at another — which is how a roster
/// guard passes over a roster that is missing an entry.
pub(super) fn chunks(text: &str) -> Vec<String> {
    text.split("\n\n")
        .flat_map(|para| para.split("\n- "))
        .map(str::to_string)
        .collect()
}

// ---- Every `tasqx …` command the docs show parses (#705) -------------------

/// Every wiki page and every guide, as (`wiki/<page>` or `guides/<page>`,
/// content) — the two folders a reader copies commands out of.
pub(super) fn wiki_and_guides() -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = pages()
        .into_iter()
        .map(|(name, text)| (format!("wiki/{name}"), text))
        .collect();
    let dir = wiki_dir().join("../guides");
    let mut guides: Vec<PathBuf> = fs::read_dir(&dir)
        .expect("docs/guides exists")
        .map(|e| e.expect("readable dir entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "md"))
        .collect();
    guides.sort();
    // Floor: the worked guides became one page of examples (D335).
    assert!(
        guides.len() >= 6,
        "docs/guides holds only {} .md pages",
        guides.len()
    );
    for p in guides {
        let name = p.file_name().expect("a file has a name").to_string_lossy();
        all.push((format!("guides/{name}"), read_text(&p)));
    }
    all
}

/// One piece of code a page shows a reader.
pub(super) struct Code {
    /// 1-based line in the page.
    pub(super) line: usize,
    /// Which fenced block of the page it is in (0 for an inline span).
    pub(super) block: usize,
    pub(super) text: String,
    /// `Some(info string)` for a line of a fenced block, `None` for an inline
    /// code span.
    pub(super) fence: Option<String>,
}

/// Every fenced-block line and every inline code span on a page.
///
/// Deliberately small, like the rest of this file: a line opening with
/// three backticks toggles a fence and its remainder is the info string;
/// inline spans are the odd-numbered pieces of a line split on single
/// backticks, so a span never crosses a line. Inline spans are read in prose
/// and inside `markdown` fences (a page quoting a prompt is still markdown);
/// indented code blocks are not read at all. #707 reads the same spans for API
/// methods, MCP tools and config keys.
pub(super) fn code_in(text: &str) -> Vec<Code> {
    let mut out = Vec::new();
    let mut fence: Option<String> = None;
    let mut block = 0;
    for (i, raw) in text.lines().enumerate() {
        let line = i + 1;
        if let Some(info) = raw.trim_start().strip_prefix("```") {
            fence = match fence {
                None => {
                    block += 1;
                    Some(info.trim().to_string())
                }
                Some(_) => None,
            };
            continue;
        }
        if let Some(info) = &fence {
            out.push(Code {
                line,
                block,
                text: raw.to_string(),
                fence: Some(info.clone()),
            });
            if info != "markdown" {
                continue;
            }
        }
        for span in raw.split('`').skip(1).step_by(2) {
            out.push(Code {
                line,
                block: 0,
                text: span.to_string(),
                fence: None,
            });
        }
    }
    out
}
