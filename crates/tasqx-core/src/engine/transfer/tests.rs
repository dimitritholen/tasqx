//! `store.export` and `store.import`, one file per topic. This one holds the
//! helpers more than one topic uses.
//!
//! Each module says `#[cfg(test)]` again, because the guards that read the
//! engine's sources take a file for test code only where its parent says so.

use super::*;
use crate::engine::undo::revert;
use crate::error::ErrorCode;

#[cfg(test)]
mod archived_projects;
#[cfg(test)]
mod child_owners;
#[cfg(test)]
mod corrected_counts;
#[cfg(test)]
mod crafted;
#[cfg(test)]
mod doc_merge;
#[cfg(test)]
mod docs;
#[cfg(test)]
mod dry_run;
#[cfg(test)]
mod export;
#[cfg(test)]
mod files;
#[cfg(test)]
mod ids;
#[cfg(test)]
mod links;
#[cfg(test)]
mod merge_children;
#[cfg(test)]
mod projects;
#[cfg(test)]
mod quiet_merge;
#[cfg(test)]
mod removals;
#[cfg(test)]
mod rev_guard;
#[cfg(test)]
mod two_machines;
#[cfg(test)]
mod undone_occurrences;
#[cfg(test)]
mod undone_steps;

fn exported_task_count(e: &Engine) -> usize {
    e.store_export(&json!({})).expect("export")["tasks"]
        .as_array()
        .expect("tasks array")
        .len()
}

/// Wait until the clock reads past every event `stores` hold, so the
/// next write is later in the log and not only in the source. A fixed
/// pause is not enough: the wall clock can step backwards (a VM's time
/// sync does), and a merge test that orders two machines' edits by their
/// stamps then reads them the other way round.
fn tick(stores: &[&Engine]) {
    let latest = stores
        .iter()
        .flat_map(|e| {
            let doc = e.store_export(&json!({})).expect("export");
            doc["events"]
                .as_array()
                .expect("events")
                .iter()
                .filter_map(|ev| ev["ts"].as_str().and_then(parse_ts))
                .collect::<Vec<_>>()
        })
        .max();
    loop {
        std::thread::sleep(std::time::Duration::from_millis(2));
        if latest.is_none_or(|l| crate::clock::now() > l) {
            break;
        }
    }
}

/// The exported row of task `id` in `e`.
fn exported_row(e: &Engine, id: &str) -> Value {
    e.store_export(&json!({})).expect("export")["tasks"]
        .as_array()
        .expect("tasks")
        .iter()
        .find(|t| t["id"] == json!(id))
        .cloned()
        .unwrap_or_else(|| panic!("task {id} exported"))
}

/// `import --merge` of `from`'s export into `into`.
fn merge_into(into: &Engine, from: &Engine) -> Value {
    let mut payload = from.store_export(&json!({})).expect("export");
    payload["merge"] = json!(true);
    into.store_import(&payload).expect("merge")
}

/// A scratch directory of this test's own for the by-file forms (D201).
fn file_dir(label: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!(
        "tasqx-transfer-files-{label}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}
