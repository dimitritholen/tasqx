//! The skills `setup` copies, and the edited one it keeps.

#[cfg(unix)]
use super::support::fake_cli;
use super::support::{bin, repo_skill, row, run, skill_path};
use crate::common::scratch;

#[test]
fn yes_installs_both_skills_byte_equal_and_a_rerun_changes_nothing() {
    let dir = scratch("yes");
    let (code, out, err) =
        run(bin(&dir).args(["--yes", "--only", "tasqx-workflow", "--only", "retro"]));
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    for name in ["tasqx-workflow", "retro"] {
        assert_eq!(
            std::fs::read(skill_path(&dir, name)).expect("installed skill"),
            repo_skill(name),
            "{name} must be the repo's own file"
        );
        assert!(row(&out, name).contains("installed"), "{out}");
    }
    assert!(!out.contains("mcp"), "--only must leave mcp out: {out}");

    let before = std::fs::metadata(skill_path(&dir, "retro"))
        .and_then(|m| m.modified())
        .unwrap();
    let (code, out, _) =
        run(bin(&dir).args(["--yes", "--only", "tasqx-workflow", "--only", "retro"]));
    assert_eq!(code, 0);
    for name in ["tasqx-workflow", "retro"] {
        assert!(row(&out, name).contains("already current"), "{out}");
    }
    let after = std::fs::metadata(skill_path(&dir, "retro"))
        .and_then(|m| m.modified())
        .unwrap();
    assert_eq!(before, after, "a current skill must not be rewritten");
    assert!(
        !dir.join("tasks.db").exists(),
        "setup must not create a store"
    );
}

#[test]
fn an_edited_skill_is_kept_unless_forced() {
    let dir = scratch("edited");
    let path = skill_path(&dir, "retro");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "my own retro\n").unwrap();

    let (code, out, _) = run(bin(&dir).args(["--list", "--only", "retro"]));
    assert_eq!(code, 0);
    assert!(row(&out, "retro").contains("differs"), "{out}");

    let (code, out, _) = run(bin(&dir).args(["--yes", "--only", "retro"]));
    assert_eq!(code, 0);
    assert!(row(&out, "retro").contains("--force"), "{out}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "my own retro\n");

    let (code, out, _) = run(bin(&dir).args(["--yes", "--force", "--only", "retro"]));
    assert_eq!(code, 0);
    assert!(row(&out, "retro").contains("updated"), "{out}");
    assert_eq!(std::fs::read(&path).unwrap(), repo_skill("retro"));
}

/// A SKILL.md symlinked into a dotfiles checkout that is not there right now
/// is the user's, not a missing file to write over.
#[cfg(unix)]
#[test]
fn a_dangling_skill_symlink_differs_and_is_kept() {
    let dir = scratch("dangling");
    let path = skill_path(&dir, "retro");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(dir.join("dotfiles/retro/SKILL.md"), &path).unwrap();

    let (code, out, _) = run(bin(&dir).args(["--list", "--only", "retro"]));
    assert_eq!(code, 0);
    assert!(row(&out, "retro").contains("differs"), "{out}");

    let (code, out, err) = run(bin(&dir).args(["--yes", "--only", "retro"]));
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert!(row(&out, "retro").contains("--force"), "{out}");
    assert!(
        std::fs::symlink_metadata(&path)
            .unwrap()
            .file_type()
            .is_symlink(),
        "the symlink must still be there"
    );
}

#[cfg(unix)]
#[test]
fn codex_and_gemini_skills_go_under_their_own_directories() {
    let dir = scratch("otherskills");
    let (path, ..) = fake_cli(&dir, "codex", "");
    fake_cli(&dir, "gemini", "");
    let (code, out, err) = run(bin(&dir).env("PATH", &path).args([
        "--yes",
        "--only",
        "codex:tasqx-workflow",
        "--only",
        "gemini:tasqx-workflow",
    ]));
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert_eq!(
        std::fs::read(dir.join("home/.codex/skills/tasqx-workflow/SKILL.md")).unwrap(),
        repo_skill("tasqx-workflow")
    );
    assert_eq!(
        std::fs::read(dir.join("home/.gemini/skills/tasqx-workflow/SKILL.md")).unwrap(),
        repo_skill("tasqx-workflow")
    );
    assert!(!skill_path(&dir, "retro").exists());
    // Retro is Claude Code's alone (D310): Codex and Gemini have no such item.
    for name in ["codex:retro", "gemini:retro"] {
        let (code, _, err) = run(bin(&dir).env("PATH", &path).args(["--yes", "--only", name]));
        assert_eq!(code, 2, "{name}: {err}");
        assert!(!dir.join("home/.codex/skills/retro").exists());
        assert!(!dir.join("home/.gemini/skills/retro").exists());
    }
}
