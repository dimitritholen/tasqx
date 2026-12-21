//! `tasqx export`, and the atomic write its `--out` file gets.

use serde_json::{json, Value};

use crate::backend::Backend;
use crate::{render, CmdOutcome};

pub(crate) fn run_export(
    be: &mut Backend,
    filter: &[String],
    include_unscoped: bool,
    out: Option<String>,
) -> CmdOutcome {
    let mut params = json!({});
    if !filter.is_empty() {
        params["filter"] = Value::String(tasqx_core::filter::from_argv(filter));
    }
    if include_unscoped {
        params["include_unscoped"] = Value::Bool(true);
    }
    // #1116: `--out` goes through the core's `out_path` (D201), because only
    // that answer carries what the document leaves out beside it (D207). It
    // never overwrites, so it writes a scratch sibling of the target, which is
    // read back here and written over the target whole.
    let scratch = match &out {
        Some(path) => {
            let target = std::path::absolute(path).map_err(|e| {
                tasqx_core::ApiError::bad_request(format!("cannot resolve {path}: {e}"))
            })?;
            let dir = target.parent().unwrap_or(std::path::Path::new("/"));
            std::fs::create_dir_all(dir).map_err(|e| {
                tasqx_core::ApiError::bad_request(format!("cannot create {}: {e}", dir.display()))
            })?;
            let name = target.file_name().unwrap_or_default().to_string_lossy();
            let tmp = dir.join(format!(".{name}.export-{}", std::process::id()));
            let _ = std::fs::remove_file(&tmp);
            params["out_path"] = Value::String(tmp.to_string_lossy().into_owned());
            Some((target, tmp))
        }
        None => None,
    };
    let answer = be.call("store.export", &params)?;
    let result = match &scratch {
        Some((_, tmp)) => {
            let read = std::fs::read(tmp);
            let _ = std::fs::remove_file(tmp);
            let bytes = read.map_err(|e| {
                tasqx_core::ApiError::internal(format!("cannot read {}: {e}", tmp.display()))
            })?;
            serde_json::from_slice(&bytes).map_err(|e| {
                tasqx_core::ApiError::internal(format!("the export is not JSON: {e}"))
            })?
        }
        None => answer.clone(),
    };
    // A filter selects a subset, so edges pointing out of it are trimmed to keep
    // the document self-contained. Warn on stderr, never stdout: stdout IS the
    // JSON and a note there would corrupt every pipe.
    let dropped = result
        .get("dropped_dependencies")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    if dropped > 0 {
        // Sized from stderr, where it goes: stdout is usually a file here.
        let unicode = crate::theme::Caps::detect_stderr().unicode;
        eprintln!(
            "{}",
            render::export_note(dropped, crate::theme::detect_stderr_cols(), unicode)
        );
    }
    // Human output IS the canonical JSON document (git-diffable, greppable).
    //
    // D37: the whole document, not just its `tasks` array. This is the surface
    // almost every user actually restores from, and printing one section of a
    // two-section document made the CLI lose exactly what the core had just
    // been taught to carry — projects, their archived state, and the default.
    // `import` has always accepted an object with a `tasks` key as well as a
    // bare array, so files written by this build and by every earlier one both
    // still restore; only the direction that can carry MORE has changed.
    let text = format!(
        "{}\n",
        serde_json::to_string_pretty(&result).unwrap_or_default()
    );
    let Some((target, _)) = scratch else {
        return Ok((result, text));
    };
    // The same pretty bytes stdout prints, so `--out` and `>` write one file.
    write_atomically(&target, &text)?;
    // `report --out`'s answer — where the file landed and how big it is —
    // beside the core's counts of what the document left out.
    let mut summary = answer;
    if let Some(o) = summary.as_object_mut() {
        o.remove("out_path");
    }
    let path = target.to_string_lossy().into_owned();
    summary["path"] = json!(path);
    summary["bytes"] = json!(text.len());
    let tasks = summary["tasks"].as_i64().unwrap_or(0);
    let mut text = format!("Wrote {tasks} tasks → {path}\n");
    // What a restore will not get back, named so its smaller counts are not
    // read as a loss (D207). Only the non-zero ones.
    let left_out: Vec<String> = [
        ("removed_annotations", "removed notes"),
        (
            "dropped_events",
            "events of what this export does not carry",
        ),
        (
            "skipped_events",
            "events earlier imports logged about themselves",
        ),
    ]
    .into_iter()
    .filter_map(|(key, what)| {
        let n = summary[key].as_i64().unwrap_or(0);
        (n > 0).then(|| format!("{n} {what}"))
    })
    .collect();
    if !left_out.is_empty() {
        text.push_str(&format!("Left out: {}\n", left_out.join(", ")));
    }
    Ok((summary, text))
}

/// Replace `path`'s contents with `text` through
/// [`tasqx_core::atomic_file::write_atomic`], keeping an existing file's
/// permissions. `export --out` and `setup`'s skill files go through here.
pub(crate) fn write_atomically(
    path: &std::path::Path,
    text: &str,
) -> Result<(), tasqx_core::ApiError> {
    tasqx_core::atomic_file::write_atomic(path, text.as_bytes(), None).map_err(|e| {
        tasqx_core::ApiError::bad_request(format!("cannot write {}: {e}", path.display()))
    })
}
