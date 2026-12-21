//! The document as a file (D201): written by `store.export`'s `out_path`, read
//! by `store.import`'s `path`.

use super::*;

/// A path param the engine reads or writes: absolute, because through a
/// daemon a relative one would resolve against the daemon's working
/// directory, not the caller's (D201).
pub(super) fn absolute_param(key: &str, raw: &str) -> Result<std::path::PathBuf, ApiError> {
    let path = std::path::PathBuf::from(raw);
    if !path.is_absolute() {
        return Err(ApiError::bad_request(format!(
            "`{key}` must be an absolute path, got {raw:?}"
        )));
    }
    Ok(path)
}

/// `store.export`'s `out_path` (D201): write the document, never over an
/// existing file, and answer with what a caller needs without reading it.
pub(super) fn write_export_file(out: &std::path::Path, doc: &Value) -> Result<Value, ApiError> {
    use std::io::Write;
    let bytes = serde_json::to_vec(doc)
        .map_err(|e| ApiError::internal(format!("cannot encode the export: {e}")))?;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(out)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                ApiError::bad_request(format!(
                    "{} already exists; `out_path` never overwrites a file",
                    out.display()
                ))
            } else {
                ApiError::bad_request(format!("cannot create {}: {e}", out.display()))
            }
        })?;
    file.write_all(&bytes)
        .and_then(|()| file.sync_all())
        .map_err(|e| ApiError::internal(format!("cannot write {}: {e}", out.display())))?;
    let mut summary = json!({
        "out_path": out.to_string_lossy(),
        "bytes": bytes.len(),
        "tasks": opt_array(doc, "tasks")?.map_or(0, Vec::len),
    });
    for (k, v) in doc.as_object().into_iter().flatten() {
        if k.starts_with("dropped_") || k == "default_project" {
            summary[k] = v.clone();
        }
    }
    Ok(summary)
}

/// `store.import`'s `path` (D201): the document read from the file, with the
/// params' own `merge` and `dry_run` on it — a document says what it
/// carries, never how it is applied.
pub(super) fn import_document_from(raw: &str, p: &Value) -> Result<Value, ApiError> {
    let path = absolute_param("path", raw)?;
    if p.get("tasks").is_some() {
        return Err(ApiError::bad_request(
            "store.import takes the document inline (`tasks`, …) or from `path`, not both",
        ));
    }
    let bytes = std::fs::read(&path)
        .map_err(|e| ApiError::bad_request(format!("cannot read {}: {e}", path.display())))?;
    let mut doc: Value = serde_json::from_slice(&bytes)
        .map_err(|e| ApiError::bad_request(format!("{} is not JSON: {e}", path.display())))?;
    if doc.is_array() {
        doc = json!({ "tasks": doc });
    }
    let Some(obj) = doc.as_object_mut() else {
        return Err(ApiError::bad_request(format!(
            "{} is not an export document: expected an object with `tasks`",
            path.display()
        )));
    };
    obj.remove("path");
    for key in ["merge", "dry_run"] {
        match p.get(key) {
            Some(v) => obj.insert(key.into(), v.clone()),
            None => obj.remove(key),
        };
    }
    Ok(doc)
}
