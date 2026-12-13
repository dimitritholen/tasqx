//! One way to replace a file whole: [`write_atomic`].

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Replace the file at `path` with `bytes`, so a reader sees either the old
/// contents or the new ones and never a mix, and a crash leaves one of the two.
///
/// The bytes go to a temp file in the target's own directory (a rename is only
/// atomic within one filesystem), named after the pid and a per-process
/// counter so no two writers share one. That file is fsynced, renamed over the
/// target, and on Unix the directory is fsynced too, so the rename itself
/// survives a power cut. The rename replaces an existing file on Windows as
/// well. Missing parent directories are created. On failure the temp file is
/// removed.
///
/// `mode` (Unix only, ignored elsewhere) is the new file's permission bits,
/// set when the temp file is created, so the file never exists with wider
/// ones. `None` keeps an existing target's permissions (best effort; on
/// Windows that is the read-only flag, not the ACL), and a new file gets the
/// umask's default.
///
/// A rename replaces a directory entry, so a symlinked target is resolved
/// first and the write lands on the real file behind the link. A hardlinked
/// target is not kept: the other name keeps the old contents.
pub fn write_atomic(path: &Path, bytes: &[u8], mode: Option<u32>) -> std::io::Result<()> {
    let path = &std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty());
    if let Some(dir) = dir {
        std::fs::create_dir_all(dir)?;
    }
    let temp = temp_path(path);
    let written = write_temp(&temp, path, bytes, mode).and_then(|()| std::fs::rename(&temp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written?;
    #[cfg(unix)]
    if let Some(dir) = dir {
        std::fs::File::open(dir)?.sync_all()?;
    }
    Ok(())
}

fn temp_path(path: &Path) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!(".{name}.{}.{n}.tmp", std::process::id()))
}

fn write_temp(temp: &Path, path: &Path, bytes: &[u8], mode: Option<u32>) -> std::io::Result<()> {
    let _ = std::fs::remove_file(temp);
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    if let Some(mode) = mode {
        use std::os::unix::fs::OpenOptionsExt;
        open.mode(mode);
    }
    let mut file = open.open(temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    if mode.is_none() {
        if let Ok(original) = std::fs::metadata(path) {
            let _ = std::fs::set_permissions(temp, original.permissions());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::write_atomic;

    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("tasqx-atomic-file-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names(dir: &std::path::Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn replaces_an_existing_file_and_leaves_nothing_beside_it() {
        let dir = scratch("replace");
        let path = dir.join("sub").join("f.json");
        write_atomic(&path, b"one", None).unwrap();
        write_atomic(&path, b"two", None).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        assert_eq!(names(&dir.join("sub")), ["f.json"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_two_writers_share_a_temp_file() {
        let target = std::path::Path::new("/d/config.toml");
        let (a, b) = (super::temp_path(target), super::temp_path(target));
        assert_ne!(a, b);
        for p in [&a, &b] {
            assert_eq!(p.parent(), target.parent());
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            assert!(name.contains(&std::process::id().to_string()), "{name}");
        }
    }

    #[test]
    fn a_failed_rename_leaves_the_directory_as_it_was() {
        let dir = scratch("fail");
        let path = dir.join("taken");
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("inside"), "x").unwrap();
        write_atomic(&path, b"bytes", None).expect_err("a directory stands there");
        assert_eq!(names(&dir), ["taken"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn mode_is_the_new_files_and_none_keeps_the_old_ones() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("mode");
        let path = dir.join("key");
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        std::fs::write(&path, "wide").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_atomic(&path, b"secret", Some(0o600)).unwrap();
        assert_eq!(mode(&path), 0o600);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        write_atomic(&path, b"kept", None).unwrap();
        assert_eq!(mode(&path), 0o640);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_target_is_written_through_the_link() {
        let dir = scratch("link");
        let real = dir.join("real.toml");
        let link = dir.join("link.toml");
        std::fs::write(&real, "old").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        write_atomic(&link, b"new", None).unwrap();
        assert!(std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(std::fs::read(&real).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
