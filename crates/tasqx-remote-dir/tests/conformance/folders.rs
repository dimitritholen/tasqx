//! Folders, and what each holds. `tasqx-remote-dir` reads a folder when it
//! syncs, `tasqx sync setup` before that, and the two share no code: a
//! connector is a program of its own (D198). They share this table, so that
//! setup calls no copy complete that the first sync refuses.

/// The SHA-256 of `a` and of `b`, the snapshots of the table.
pub const A: &str = "ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb";
pub const B: &str = "3e23e8160039594a33894f6564e1b1348bbd7a0088d42c4acb73eeaed59c009d";
const CUT: &str = "ca978112ca1bbdca";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holds {
    /// A new folder: a first push may write to it.
    Nothing,
    /// A complete copy, at this version.
    Copy(&'static str),
    /// A copy that is not all here.
    Part,
    /// A file that is not tasqx's, under a name tasqx needs.
    Foreign,
}

pub struct Folder {
    pub label: &'static str,
    pub files: &'static [(&'static str, &'static str)],
    /// The snapshots by name, and what is in each.
    pub snapshots: &'static [(&'static str, &'static str)],
    pub holds: Holds,
}

const fn folder(
    label: &'static str,
    files: &'static [(&'static str, &'static str)],
    snapshots: &'static [(&'static str, &'static str)],
    holds: Holds,
) -> Folder {
    Folder {
        label,
        files,
        snapshots,
        holds,
    }
}

const BOTH: &[(&str, &str)] = &[(A, "a"), (B, "b")];
const DROPBOX: &str = "HEAD (pc's conflicted copy 2026-12-22)";
const SYNCTHING: &str = "HEAD.sync-conflict-20261222-101530-ABCDEF7";

pub const FOLDERS: &[Folder] = &[
    folder("empty", &[], &[], Holds::Nothing),
    folder("head", &[("HEAD", A), ("history", A)], BOTH, Holds::Copy(A)),
    folder("head-cut-off", &[("HEAD", CUT)], BOTH, Holds::Part),
    folder("head-empty", &[("HEAD", "")], BOTH, Holds::Part),
    folder("head-of-git", &[("HEAD", "ref: x")], &[], Holds::Foreign),
    folder("head-alone", &[("HEAD", A)], &[], Holds::Part),
    folder("snapshot-empty", &[("HEAD", A)], &[(A, "")], Holds::Part),
    // HEAD is what a push compares with, so with one nothing stands in for it.
    folder(
        "head-alone-beside-a-whole-copy",
        &[("HEAD", A), ("HEAD 2", B)],
        &[(B, "b")],
        Holds::Part,
    ),
    folder("dropbox", &[(DROPBOX, B)], BOTH, Holds::Copy(B)),
    folder("syncthing", &[(SYNCTHING, B)], BOTH, Holds::Copy(B)),
    folder("icloud", &[("HEAD 2", B)], BOTH, Holds::Copy(B)),
    folder("onedrive", &[("HEAD-PC", B)], BOTH, Holds::Copy(B)),
    folder(
        "first-copy-without-its-snapshot",
        &[("HEAD 2", A), ("HEAD 3", B)],
        &[(B, "b")],
        Holds::Copy(B),
    ),
    folder(
        "first-copy-with-an-empty-snapshot",
        &[("HEAD 2", A), ("HEAD 3", B)],
        &[(A, ""), (B, "b")],
        Holds::Copy(B),
    ),
    folder("no-copy-whole", &[("HEAD 2", A)], &[], Holds::Part),
    folder(
        "history-on-its-way-beside-a-copy",
        &[("HEAD 2", B), (".history.icloud", "x")],
        BOTH,
        Holds::Copy(B),
    ),
    folder(
        "head-on-its-way-beside-a-copy",
        &[("HEAD 2", B), (".HEAD.icloud", "x")],
        BOTH,
        Holds::Part,
    ),
    folder("copy-cut-off", &[("HEAD-PC", CUT)], &[], Holds::Part),
    folder("copy-empty", &[("HEAD 2", "")], &[], Holds::Part),
    folder("history", &[("history", A)], &[], Holds::Part),
    folder("history-cut-off", &[("history", CUT)], &[], Holds::Part),
    folder(
        "history-coming",
        &[(".history.icloud", "x")],
        &[],
        Holds::Part,
    ),
    folder(
        "history-foreign",
        &[("history", "ls -la")],
        &[],
        Holds::Foreign,
    ),
    folder(
        "history-foreign-beside-a-copy",
        &[("HEAD 2", B), ("history", "ls -la")],
        BOTH,
        Holds::Foreign,
    ),
];
