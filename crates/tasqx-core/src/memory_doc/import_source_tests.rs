//! How `import_source` keys a file.

use super::import_source;

/// A private directory per test, same formula `config/tests.rs`
/// uses: named per test so cargo's parallel threads cannot share
/// one tree and race on its contents.
fn temp_dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("tasqx-verbs-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn import_source_is_relative_to_a_git_toplevel_directory() {
    let repo = temp_dir("git-dir");
    let docs = repo.join("docs");
    std::fs::create_dir_all(&docs).unwrap();
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    let file = docs.join("a.md");
    std::fs::write(&file, "# A").unwrap();

    // #972/D203: the toplevel's own directory name leads the key, so
    // the same relative path in two repos is two docs, not one.
    let name = repo.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(import_source(&file), format!("{name}/docs/a.md"));

    let _ = std::fs::remove_dir_all(&repo);
}

/// #972/D203: two repos holding the same relative path compute two
/// different keys — the cross-repo clobber this key format exists for.
#[test]
fn import_source_tells_two_repos_with_the_same_relative_path_apart() {
    let base = temp_dir("two-repos");
    for name in ["alpha", "beta"] {
        std::fs::create_dir_all(base.join(name).join(".git")).unwrap();
        std::fs::write(base.join(name).join("README.md"), "# R").unwrap();
    }

    assert_eq!(
        import_source(&base.join("alpha").join("README.md")),
        "alpha/README.md"
    );
    assert_eq!(
        import_source(&base.join("beta").join("README.md")),
        "beta/README.md"
    );

    let _ = std::fs::remove_dir_all(&base);
}

/// A worktree's `.git` is a FILE (`gitdir: <path>`), not a directory —
/// the toplevel search has to accept either. #972/D203: a worktree is
/// keyed under its MAIN checkout's directory name, read off the
/// `commondir` its gitdir names, so importing from a worktree replaces
/// the doc the main checkout imported instead of making a second one.
#[test]
fn import_source_keys_a_worktree_under_its_main_checkouts_name() {
    let base = temp_dir("git-file");
    let main = base.join("mainrepo");
    let gitdir = main.join(".git").join("worktrees").join("wt");
    std::fs::create_dir_all(&gitdir).unwrap();
    std::fs::write(gitdir.join("commondir"), "../..\n").unwrap();
    let repo = base.join("wt-checkout");
    let docs = repo.join("sub").join("docs");
    std::fs::create_dir_all(&docs).unwrap();
    std::fs::write(repo.join(".git"), format!("gitdir: {}\n", gitdir.display())).unwrap();
    let file = docs.join("b.md");
    std::fs::write(&file, "# B").unwrap();

    assert_eq!(import_source(&file), "mainrepo/sub/docs/b.md");

    let _ = std::fs::remove_dir_all(&base);
}

/// A `.git` file whose gitdir cannot be read (a submodule's, or a main
/// checkout that moved) falls back to the worktree's own directory name.
#[test]
fn import_source_keys_an_unreadable_worktree_under_its_own_name() {
    let repo = temp_dir("git-file-dangling");
    let docs = repo.join("docs");
    std::fs::create_dir_all(&docs).unwrap();
    std::fs::write(repo.join(".git"), "gitdir: /elsewhere/.git/worktrees/x").unwrap();
    let file = docs.join("b.md");
    std::fs::write(&file, "# B").unwrap();

    let name = repo.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(import_source(&file), format!("{name}/docs/b.md"));

    let _ = std::fs::remove_dir_all(&repo);
}

// The no-`.git`/relative-to-cwd case is not a unit test here: `import_source`'s
// fallback reads the process-global current directory, and mutating it
// inside this test binary could break any other test reading a relative
// path while it holds. `memory_import_source_outside_a_git_tree_is_relative_to_cwd`
// in tasqx-cli's `tests/regressions/memory_import_source.rs` proves the same case through a subprocess,
// which owns its cwd exclusively.

/// The THIRD branch — neither a git work tree nor under the cwd — is
/// exercised without touching the process cwd: `temp_dir` already lives
/// outside this crate's checkout. #797's review shrink routed this
/// fallback through the same `slash_joined` the other two branches use;
/// this is the meaningful half of that on a platform where `\` and `/`
/// actually differ (Windows CI), asserting the exact string rather than
/// only `!contains('\\')`, which unix would pass trivially either way.
#[test]
fn import_source_fallback_is_slash_normalised() {
    let outside = temp_dir("fallback");
    std::fs::create_dir_all(&outside).unwrap();
    let file = outside.join("c.md");
    std::fs::write(&file, "# C").unwrap();

    let canon = std::fs::canonicalize(&file).unwrap();
    let expected = canon.to_string_lossy().replace('\\', "/");
    // D340: without the `//?/` that `canonicalize` gives on Windows.
    let expected = expected.trim_start_matches("//?/");
    assert_eq!(import_source(&file), expected);
    assert!(!import_source(&file).contains('\\'));

    let _ = std::fs::remove_dir_all(&outside);
}

/// #798 (Qodo, PR #116): `slash_joined` used to replace every `\` with
/// `/` on every platform, but a unix filename may legally CONTAIN a
/// literal backslash — so `docs/a\b.md` and the real subdirectory file
/// `docs/a/b.md` computed the same `source`, and the second import
/// silently replaced the first's text under D174. Unix-only: `\` is a
/// path separator on Windows, so the two names are not even distinct
/// paths there.
#[test]
#[cfg(unix)]
fn import_source_keeps_a_literal_backslash_in_a_unix_filename() {
    let repo = temp_dir("literal-backslash");
    let docs = repo.join("docs");
    std::fs::create_dir_all(docs.join("a")).unwrap();
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    let flat = docs.join("a\\b.md");
    std::fs::write(&flat, "# flat").unwrap();
    let nested = docs.join("a").join("b.md");
    std::fs::write(&nested, "# nested").unwrap();

    assert_ne!(
        import_source(&flat),
        import_source(&nested),
        "a literal backslash in a unix filename must not collide with a real subdirectory"
    );

    let _ = std::fs::remove_dir_all(&repo);
}
