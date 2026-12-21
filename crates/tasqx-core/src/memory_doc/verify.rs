//! Whether the code a doc cites is still in a checkout.

use std::path::Path;

use super::import_source::{git_toplevel, repo_dir};
use super::refs::{extract_refs, has_code_ext, DocRefs, MAX_REFS};

/// The bytes of a file a symbol is looked for in (D235). A larger file is
/// not read, and its symbol counts as present: unverified, never missing.
pub(crate) const SYMBOL_SCAN_CAP: u64 = 4 * 1024 * 1024;

/// The working tree cited code is checked against (D235): a git toplevel and
/// the names a doc's repo may go by there — the toplevel's own and its main
/// checkout's (`repo_dir`). Resolved once per request, not per doc.
#[derive(Debug, Clone)]
pub struct RefRoot {
    toplevel: std::path::PathBuf,
    names: Vec<String>,
    /// Top-level entries the root `.gitignore` ignores (`target`,
    /// `node_modules`): build artifacts a doc may cite that a fresh checkout
    /// lacks, so a ref into one gets no verdict.
    ignored: Vec<String>,
    /// Each cited file's text for a symbol search, read at most once per
    /// root, so a request's docs citing one file read it once. `None` is a
    /// file that cannot prove a symbol absent ([`scannable_text`]).
    texts:
        std::cell::RefCell<std::collections::HashMap<std::path::PathBuf, Option<std::rc::Rc<str>>>>,
    /// How many files were actually read, for the test that pins the cache.
    #[cfg(test)]
    pub(super) reads: std::cell::Cell<usize>,
}

impl RefRoot {
    /// The git toplevel at or above `workdir`, or `None` outside a work tree.
    pub fn at(workdir: &Path) -> Option<RefRoot> {
        // `git_toplevel` takes a FILE and starts at its parent.
        let toplevel = git_toplevel(&workdir.join("_"))?;
        let mut names = Vec::new();
        for dir in [toplevel.clone(), repo_dir(&toplevel)] {
            if let Some(n) = dir.file_name().and_then(|n| n.to_str()) {
                if !names.iter().any(|x| x == n) {
                    names.push(n.to_string());
                }
            }
        }
        let ignored = std::fs::read_to_string(toplevel.join(".gitignore"))
            .map(|t| ignored_top_level(&t))
            .unwrap_or_default();
        Some(RefRoot {
            toplevel,
            names,
            ignored,
            texts: Default::default(),
            #[cfg(test)]
            reads: Default::default(),
        })
    }

    /// `file`'s text, read on first ask and kept for the root's lifetime.
    fn text(&self, file: &Path) -> Option<std::rc::Rc<str>> {
        if let Some(t) = self.texts.borrow().get(file) {
            return t.clone();
        }
        #[cfg(test)]
        self.reads.set(self.reads.get() + 1);
        let t = scannable_text(file).map(std::rc::Rc::from);
        self.texts
            .borrow_mut()
            .insert(file.to_path_buf(), t.clone());
        t
    }

    /// The toplevel directory.
    pub fn toplevel(&self) -> &Path {
        &self.toplevel
    }

    /// The names a doc's repo may go by here: the toplevel's own, then its
    /// main checkout's (`repo_dir`) when that differs.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// Forget the files read so far: a `memory verify` sweep clears it
    /// between docs, so a whole store's cited files are never held at once.
    pub fn clear_cache(&self) {
        self.texts.borrow_mut().clear();
    }
}

/// The top-level names a root `.gitignore` ignores: a pattern naming one
/// entry, with or without a leading or trailing `/` (`/target`, `target/`,
/// `node_modules`). Comments, negations and anything with an inner `/` or a
/// glob character are passed over.
// ponytail: root .gitignore, plain names only. Nested .gitignore files,
// globs and .git/info/exclude are not parsed; a ref into what they ignore
// is still checked. Shell out to `git check-ignore` if that ever matters.
pub(super) fn ignored_top_level(gitignore: &str) -> Vec<String> {
    gitignore
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with('!'))
        .map(|l| l.trim_start_matches('/').trim_end_matches('/'))
        .filter(|l| !l.is_empty() && !l.contains(['/', '*', '?', '[', '\\']))
        .map(String::from)
        .collect()
}

/// A doc's verdict from [`verify_refs`] (D235).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefStatus {
    /// Every checked ref is there.
    Ok,
    /// A cited path is gone.
    MissingPath,
    /// Every path is there, but a cited symbol is not in its file.
    MissingSymbol,
    /// Nothing could be checked: no refs, no toplevel, or another repo.
    Unverifiable,
}

impl RefStatus {
    /// The status as `memory verify` spells it.
    pub fn as_str(self) -> &'static str {
        match self {
            RefStatus::Ok => "ok",
            RefStatus::MissingPath => "missing_path",
            RefStatus::MissingSymbol => "missing_symbol",
            RefStatus::Unverifiable => "unverifiable",
        }
    }
}

/// [`verify_refs`]'s answer: the verdict and the refs that failed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefCheck {
    /// The verdict.
    pub status: RefStatus,
    /// The failing refs, missing paths first, each as `CodeRef::label`.
    pub stale_refs: Vec<String>,
}

/// Check a doc's refs against `root`'s working tree (D235).
///
/// Existence and text checks only, nothing indexed (D182): a path is
/// `exists()`; a symbol is a word-boundary match of every one of its `::`
/// segments in the named file (`mentions`), each file read at most once per
/// root. Segments are matched apart, so a symbol whose parts all survive
/// elsewhere in the file (`Engine` still there, its `open` moved to another
/// type that also has one) is not flagged. `root` is `None` outside a git
/// work tree. The doc's repo is the one its D203 source names, else its
/// `project`; a doc naming neither (a global doc with no repo source) is
/// `unverifiable`, never checked against whichever repo the reader is in,
/// and so is one naming another repo than `root`'s, or with nothing left to
/// check. Never a bare `ok`. A body ref whose first segment is absent at the
/// toplevel is skipped without a verdict or a count (`CodeRef::anchored`):
/// a crate-relative citation cannot be told from one about another tree, so
/// a file renamed under such a citation goes unflagged. At most `MAX_REFS`
/// refs are checked.
pub fn verify_refs(
    source: Option<&str>,
    body: &str,
    project: Option<&str>,
    root: Option<&RefRoot>,
) -> RefCheck {
    let unverifiable = RefCheck {
        status: RefStatus::Unverifiable,
        stale_refs: Vec::new(),
    };
    let Some(root) = root else {
        return unverifiable;
    };
    verify_doc_refs(&extract_refs(source, body), project, root)
}

/// [`verify_refs`] over refs already extracted, against a work tree: what a
/// search stages for its page, so a doc's body need not be kept to check it
/// later (#93).
pub(crate) fn verify_doc_refs(doc: &DocRefs, project: Option<&str>, root: &RefRoot) -> RefCheck {
    let unverifiable = RefCheck {
        status: RefStatus::Unverifiable,
        stale_refs: Vec::new(),
    };
    match doc.repo.as_deref().or(project) {
        Some(repo) if root.names.iter().any(|n| n == repo) => {}
        _ => return unverifiable,
    }
    let top = root.toplevel();
    let (mut checked, mut missing_path, mut missing_symbol) = (0, Vec::new(), Vec::new());
    for r in &doc.refs {
        if checked == MAX_REFS {
            break;
        }
        let first = r.path.split('/').next().unwrap_or_default();
        // A source key with no known extension that is not there is no
        // claim about a file (`hubq/ORC-01/intake`, a `memory add` key): no
        // verdict. It still named the doc's repo above.
        let file_less_key = r.anchored && !has_code_ext(&r.path) && !top.join(&r.path).exists();
        if (!r.anchored && !top.join(first).exists())
            || file_less_key
            || root.ignored.iter().any(|i| i == first)
        {
            continue;
        }
        checked += 1;
        let file = top.join(&r.path);
        if !file.exists() {
            missing_path.push(r.label());
        } else if let (Some(sym), Some(text)) = (&r.symbol, root.text(&file)) {
            // Every segment must be there: a removed `Engine` is caught even
            // while an unrelated `open` survives.
            if sym.split("::").any(|seg| !mentions(&text, seg)) {
                missing_symbol.push(r.label());
            }
        }
    }
    let status = if checked == 0 {
        RefStatus::Unverifiable
    } else if !missing_path.is_empty() {
        RefStatus::MissingPath
    } else if !missing_symbol.is_empty() {
        RefStatus::MissingSymbol
    } else {
        RefStatus::Ok
    };
    missing_path.extend(missing_symbol);
    RefCheck {
        status,
        stale_refs: missing_path,
    }
}

/// `file`'s text when it can prove a symbol absent: a regular file of at
/// most [`SYMBOL_SCAN_CAP`] bytes that reads cleanly. A directory, a FIFO, a
/// larger file or a read error is `None`, its symbols present-unverified, so
/// the check never reads a pipe or a huge file and never cries missing for
/// what it could not look at.
fn scannable_text(file: &Path) -> Option<String> {
    use std::io::Read;
    let meta = std::fs::metadata(file).ok()?;
    if !meta.is_file() || meta.len() > SYMBOL_SCAN_CAP {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(file)
        .and_then(|f| f.take(SYMBOL_SCAN_CAP + 1).read_to_end(&mut bytes))
        .ok()?;
    (bytes.len() as u64 <= SYMBOL_SCAN_CAP).then(|| String::from_utf8_lossy(&bytes).into_owned())
}

/// Does `text` hold `word` with no identifier character on either side?
fn mentions(text: &str, word: &str) -> bool {
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(word).any(|(i, _)| {
        !text[..i].chars().next_back().is_some_and(ident)
            && !text[i + word.len()..].chars().next().is_some_and(ident)
    })
}
