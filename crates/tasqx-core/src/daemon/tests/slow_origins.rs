//! An origin that does not answer costs its own caller time, and nobody else
//! (D370).

use std::path::PathBuf;

use super::*;
use crate::daemon::{serve, try_connect};
use crate::memory_doc::held_file::hold;

/// A folder with two repositories' files under one name, removed on drop.
struct Files(PathBuf);

impl Files {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("tasqx-slow-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["a.md", "b.md"] {
            std::fs::write(dir.join(name), format!("# {name}\n\ntext")).unwrap();
        }
        Files(dir)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }

    /// An import of `name` under the one source both files share.
    fn import(&self, name: &str) -> Value {
        json!({ "docs": [{
            "title": name, "body": "text", "source": "repo/README.md",
            "origin_path": self.path(name),
        }] })
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A daemon whose store has a doc read from `a.md`. While that file does not
/// answer to `method`, another client is served; then the call's own answer.
fn answer_after_a_wait(files: &Files, method: &'static str, params: Value) -> Value {
    let engine = Engine::open_in_memory().unwrap();
    engine.memory_import(&files.import("a.md")).unwrap();
    let socket = client_test_socket("slow-origin");
    let shutdown = Arc::new(AtomicBool::new(false));
    let server = {
        let (socket, shutdown) = (socket.clone(), shutdown.clone());
        thread::spawn(move || serve(engine, &socket, shutdown))
    };
    let mut slow = with_deadline("connect", {
        let socket = socket.clone();
        move || loop {
            if let Some(conn) = try_connect(&socket) {
                return conn;
            }
            thread::sleep(Duration::from_millis(5));
        }
    });

    let held = hold(&files.path("a.md"));
    let call = thread::spawn(move || slow.request(method, &params));
    held.is_waited_for();
    let mut other = try_connect(&socket).expect("a second client");
    with_deadline("a client beside the slow one", move || {
        other.request("task.add", &json!({ "title": "written meanwhile" }))
    })
    .expect("the store is free");
    drop(held);

    let answer = call.join().unwrap().expect("an answer");
    shutdown.store(true, Ordering::Relaxed);
    server.join().unwrap().unwrap();
    answer
}

#[test]
fn a_refresh_that_waits_for_a_file_holds_up_no_other_client() {
    let files = Files::new("refresh");
    let answer = answer_after_a_wait(&files, "memory.refresh", json!({}));
    assert_eq!(
        answer["result"]["refreshed"].as_array().map(Vec::len),
        Some(1)
    );
}

/// The replace from another file is refused all the same (D203).
#[test]
fn an_import_that_waits_for_a_stored_file_holds_up_no_other_client() {
    let files = Files::new("import");
    let answer = answer_after_a_wait(&files, "memory.import", files.import("b.md"));
    assert_eq!(answer["error"]["code"], "conflict", "{answer}");
    let said = answer["error"]["message"].as_str().unwrap();
    assert!(
        said.contains("a different file under the same key"),
        "{said}"
    );
}
