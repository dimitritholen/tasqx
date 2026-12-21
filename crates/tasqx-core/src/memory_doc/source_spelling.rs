//! Which document a `source` names when it is an absolute Windows path
//! (D340). Imports before D340 stored `//?/C:/notes/a.md`, the form
//! `canonicalize` answers in, and a source set by hand may spell the drive
//! `c:`; each names the same file as `C:/notes/a.md`.
//!
//! Both functions work on the text alone, so a store reads the same on every
//! platform. Any other source is its own identity.

use std::borrow::Cow;

const VERBATIM: &str = "//?/";
const VERBATIM_UNC: &str = "//?/UNC/";

/// The identity of `source`: without a `//?/` or `//?/UNC/` prefix, and with
/// an upper-case drive letter. Two sources name the same document exactly
/// when their identities are equal. A verbatim path with no drive and no
/// share (`//?/Volume{...}/`) is its own identity.
pub fn source_identity(source: &str) -> Cow<'_, str> {
    if let Some(share) = source.strip_prefix(VERBATIM_UNC) {
        return Cow::Owned(format!("//{share}"));
    }
    let path = source
        .strip_prefix(VERBATIM)
        .filter(|p| drive(p).is_some())
        .unwrap_or(source);
    match drive(path) {
        Some(d) if !d.is_ascii_uppercase() => {
            Cow::Owned(format!("{}{}", d.to_ascii_uppercase() as char, &path[1..]))
        }
        _ if path.len() < source.len() => Cow::Owned(path.to_string()),
        _ => Cow::Borrowed(source),
    }
}

/// Every source that has `source`'s identity and that a store may hold: the
/// identity itself, the same path with a lower-case drive, and either with
/// the verbatim prefix. The set an index lookup asks for.
pub(crate) fn source_spellings(source: &str) -> Vec<String> {
    let identity = source_identity(source).into_owned();
    if drive(&identity).is_some() {
        let lower = format!("{}{}", identity[..1].to_ascii_lowercase(), &identity[1..]);
        let verbatim = [
            format!("{VERBATIM}{identity}"),
            format!("{VERBATIM}{lower}"),
        ];
        return [identity, lower].into_iter().chain(verbatim).collect();
    }
    match identity.strip_prefix("//").filter(|s| is_share(s)) {
        Some(share) => {
            let verbatim = format!("{VERBATIM_UNC}{share}");
            vec![identity, verbatim]
        }
        None => vec![identity],
    }
}

/// The drive letter `path` opens with, as in `C:/`.
fn drive(path: &str) -> Option<u8> {
    match path.as_bytes() {
        [d, b':', b'/', ..] if d.is_ascii_alphabetic() => Some(*d),
        _ => None,
    }
}

/// Whether what follows `//` names a server, not `//?/` or `//./`.
fn is_share(rest: &str) -> bool {
    !rest.is_empty() && !rest.starts_with(['?', '.', '/'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_spelling_of_a_drive_or_share_path_has_one_identity() {
        for (identity, spellings) in [
            (
                "C:/notes/a.md",
                vec![
                    "C:/notes/a.md",
                    "c:/notes/a.md",
                    "//?/C:/notes/a.md",
                    "//?/c:/notes/a.md",
                ],
            ),
            (
                "//server/share/a.md",
                vec!["//server/share/a.md", "//?/UNC/server/share/a.md"],
            ),
        ] {
            for s in &spellings {
                assert_eq!(source_identity(s), identity, "{s}");
                assert_eq!(source_spellings(s), spellings, "{s}");
            }
        }
    }

    #[test]
    fn any_other_source_is_its_own_identity() {
        for source in [
            "repo/README.md",
            "/home/you/a.md",
            "https://example.com/a",
            "//?/Volume{1b3b1146-4076-11e1-84aa-806e6f6e6963}/a.md",
            "//./pipe/a",
            "C:relative.md",
        ] {
            assert_eq!(source_identity(source), source, "{source}");
            assert_eq!(source_spellings(source), vec![source], "{source}");
        }
    }
}
