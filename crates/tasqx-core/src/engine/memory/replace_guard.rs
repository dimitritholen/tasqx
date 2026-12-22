//! D203: which file may replace a doc, looked at while the store is free
//! (D370).

use super::source_identity::Existing;
use super::*;

/// A stored origin and the other file an import read under the same source.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct TwoFiles {
    pub(super) stored: String,
    pub(super) incoming: String,
}

/// What the stored file of [`TwoFiles`] turned out to be.
enum Rival {
    /// Not there: the repository moved, or the store came from elsewhere.
    Gone,
    /// The same file in another checkout of its repository.
    SameRepository,
    Another,
    /// Whether it is there cannot be told, and this is why.
    Unknown(String),
}

/// Which doc an entry met, as far as it says whether it is still that one. With
/// its text: `store.import` can put another one back at the same revision.
#[derive(PartialEq, Eq)]
pub(super) struct Met {
    id: String,
    rev: i64,
    title: String,
    body: String,
    source: Option<String>,
    origin_path: Option<String>,
}

impl Met {
    pub(super) fn of(doc: &Existing) -> Self {
        Self {
            id: doc.id.clone(),
            rev: doc.rev,
            title: doc.title.clone(),
            body: doc.body.clone(),
            source: doc.source.clone(),
            origin_path: doc.origin_path.clone(),
        }
    }
}

/// What an attempt at an import came to.
pub(crate) enum Attempt {
    Stored(Value),
    /// Nothing was written: these files have to be looked at first, with the
    /// store free.
    Unlooked(Unlooked),
}

/// The files an attempt has no answer for, and the doc each entry met.
pub(crate) struct Unlooked {
    pub(super) files: Vec<TwoFiles>,
    pub(super) met: Vec<Option<Met>>,
}

/// What is known of the files behind the docs an import would replace.
#[derive(Default)]
pub(crate) struct Looked {
    rivals: HashMap<TwoFiles, Rival>,
    /// The doc each entry met at the first attempt.
    met: Option<Vec<Option<Met>>>,
}

/// Make `attempt` until it has all it needs to know of the files (D370). It
/// takes the store and lets go of it again; the files are looked at between.
///
/// An answer is about two paths, so a doc that got another origin meanwhile
/// has none, and its new file is looked at in turn.
pub(crate) fn import_looking_between(
    attempt: impl Fn(&Looked) -> Result<Attempt, ApiError>,
) -> Result<Value, ApiError> {
    let mut looked = Looked::default();
    loop {
        match attempt(&looked)? {
            Attempt::Stored(answer) => return Ok(answer),
            Attempt::Unlooked(unlooked) => looked.look_at(unlooked),
        }
    }
}

impl Looked {
    fn look_at(&mut self, unlooked: Unlooked) {
        for files in unlooked.files {
            let rival = look(&files);
            self.rivals.insert(files, rival);
        }
        self.met.get_or_insert(unlooked.met);
    }

    /// Refuse entry `at` when the doc it is about to replace is not the one it
    /// met before the files were looked at.
    pub(super) fn refuse_if_changed(&self, at: usize, doc: &Existing) -> Result<(), ApiError> {
        let Some(met) = &self.met else {
            return Ok(());
        };
        if met.get(at).and_then(Option::as_ref) == Some(&Met::of(doc)) {
            return Ok(());
        }
        Err(ApiError::conflict(format!(
            "memory doc {} ({:?}) changed while this import was looking at files — nothing \
             was imported; run the import again to replace it",
            doc.id,
            doc.source.as_deref().unwrap_or_default()
        )))
    }

    /// #972/D203: a `memory.import` replace keyed on a `source` whose stored doc
    /// was read from a DIFFERENT file than this one is two files sharing one key
    /// — two clones under the same directory name — not a re-import, and going
    /// ahead would overwrite the other file's doc beyond `undo`. A `conflict`
    /// naming the doc, its source and both files refuses it.
    ///
    /// Only when both files are known and the stored one still exists here: an
    /// incoming doc with no origin (a JSON-API caller) carries no claim, and a
    /// stored file that is gone (the repo moved, or the store was synced from
    /// another machine whose paths these are) is not a competing file, so both
    /// replace as they always did. Legacy rows with no origin never reach here.
    ///
    /// `Some` names the files nobody looked at yet, for which there is no
    /// answer.
    pub(super) fn refuse_another_file(
        &self,
        doc: &Existing,
        source: &str,
        incoming: Option<&str>,
    ) -> Result<Option<TwoFiles>, ApiError> {
        let (Some(stored), Some(incoming)) = (doc.origin_path.as_deref(), incoming) else {
            return Ok(None);
        };
        if stored == incoming {
            return Ok(None);
        }
        let files = TwoFiles {
            stored: stored.to_string(),
            incoming: incoming.to_string(),
        };
        let id = &doc.id;
        match self.rivals.get(&files) {
            None => Ok(Some(files)),
            Some(Rival::Gone | Rival::SameRepository) => Ok(None),
            Some(Rival::Unknown(e)) => Err(ApiError::bad_request(format!(
                "source {source:?} already belongs to memory doc {id}, read from {stored}, and \
                 that file cannot be checked ({e}); this import read {incoming} — nothing \
                 was imported, so the stored doc is not overwritten"
            ))),
            Some(Rival::Another) => Err(ApiError::conflict(format!(
                "source {source:?} already belongs to memory doc {id}, read from {stored}; \
                 this import read {incoming}, a different file under the same key — \
                 nothing was imported. Rename one checkout's directory, or `tasqx memory rm \
                 {id}` if the stored doc is obsolete"
            ))),
        }
    }
}

/// "Gone" is `try_exists` answering `Ok(false)`, not `exists()`: that one
/// says `false` on a metadata error too, and a present-but-unreadable file
/// would then lose its doc. An error refuses with `bad_request`, the code
/// `memory_doc::read_doc` gives a file it cannot read. Two files in one
/// repository — a linked worktree and its main checkout, which share keys
/// by design (D203) — are a re-import, not a competitor.
fn look(files: &TwoFiles) -> Rival {
    #[cfg(test)]
    crate::memory_doc::held_file::look(&files.stored);
    match std::path::Path::new(&files.stored).try_exists() {
        Ok(false) => Rival::Gone,
        Err(e) => Rival::Unknown(e.to_string()),
        Ok(true) if same_repository(&files.stored, &files.incoming) => Rival::SameRepository,
        Ok(true) => Rival::Another,
    }
}

/// Whether `a` and `b` sit in one git repository: their toplevels resolve,
/// through a linked worktree's `commondir`, to the same main checkout — the
/// resolution `import_source` keys on (`memory_doc::repo_dir`). Outside a
/// git work tree, or where the chain cannot be read, there is no shared
/// repository to claim, so the answer is `false` and the guard stands.
fn same_repository(a: &str, b: &str) -> bool {
    let repo = |file: &str| {
        let toplevel = crate::memory_doc::git_toplevel(std::path::Path::new(file))?;
        let dir = crate::memory_doc::repo_dir(&toplevel);
        Some(std::fs::canonicalize(&dir).unwrap_or(dir))
    };
    matches!((repo(a), repo(b)), (Some(a), Some(b)) if a == b)
}
