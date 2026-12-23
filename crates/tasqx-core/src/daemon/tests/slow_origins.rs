//! An origin that does not answer costs its own caller time, and nobody else
//! (D370).

use std::path::PathBuf;

use super::*;
use crate::daemon::{serve, try_connect, Conn};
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

/// A daemon whose store has a doc read from `a.md`.
struct Running {
    socket: String,
    shutdown: Arc<AtomicBool>,
    server: thread::JoinHandle<std::io::Result<()>>,
}

impl Running {
    fn start(files: &Files) -> Self {
        let engine = Engine::open_in_memory().unwrap();
        engine.memory_import(&files.import("a.md")).unwrap();
        let socket = client_test_socket("slow-origin");
        let shutdown = Arc::new(AtomicBool::new(false));
        let server = {
            let (socket, shutdown) = (socket.clone(), shutdown.clone());
            thread::spawn(move || serve(engine, &socket, shutdown))
        };
        Self {
            socket,
            shutdown,
            server,
        }
    }

    fn client(&self) -> Conn {
        let socket = self.socket.clone();
        with_deadline("connect", move || loop {
            if let Some(conn) = try_connect(&socket) {
                return conn;
            }
            thread::sleep(Duration::from_millis(5));
        })
    }

    fn stop(self) {
        self.shutdown.store(true, Ordering::Relaxed);
        self.server.join().unwrap().unwrap();
    }
}

/// The answer to `method`, for which `a.md` did not answer until another client
/// was served.
fn answer_after_a_wait(files: &Files, method: &'static str, params: Value) -> Value {
    let daemon = Running::start(files);
    let mut slow = daemon.client();
    let held = hold(&files.path("a.md"));
    let call = thread::spawn(move || slow.request(method, &params));
    held.is_waited_for();
    let mut other = daemon.client();
    with_deadline("a client beside the slow one", move || {
        other.request("task.add", &json!({ "title": "written meanwhile" }))
    })
    .expect("the store is free");
    drop(held);
    let answer = call.join().unwrap().expect("an answer");
    daemon.stop();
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

/// A stopping daemon waits for the call that is still running. Who connects
/// meanwhile is told so, and does not wait with it (#247).
#[test]
fn a_client_that_comes_while_a_stopping_daemon_waits_is_refused_at_once() {
    let files = Files::new("stopping");
    let daemon = Running::start(&files);
    let mut slow = daemon.client();
    let held = hold(&files.path("a.md"));
    let call = thread::spawn(move || slow.request("memory.refresh", &json!({})));
    held.is_waited_for();
    daemon.shutdown.store(true, Ordering::Relaxed);
    // Long enough for the accept loop to have ended.
    thread::sleep(Duration::from_millis(200));

    let mut late = daemon.client();
    let refused = with_deadline("a client of a stopping daemon", move || {
        late.request("task.add", &json!({ "title": "late" }))
    })
    .expect_err("the daemon is leaving");
    assert!(refused.to_string().contains("shutting down"), "{refused}");
    drop(held);
    call.join().unwrap().expect("the running call is answered");
    daemon.stop();
}
