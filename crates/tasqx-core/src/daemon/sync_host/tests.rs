use std::sync::atomic::Ordering;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

use super::{connect, SyncHost};
use crate::daemon::connection::try_subscribe;
use crate::daemon::lock_recover;
use crate::daemon::tests::shared;
use crate::engine::Engine;
use crate::error::ApiError;

type Tell = Box<dyn Fn(Value) + Send + Sync>;

#[derive(Default)]
struct Fake(Mutex<Option<Tell>>);

impl SyncHost for Fake {
    fn status(&self) -> Result<Value, ApiError> {
        Ok(json!({ "of": "the host" }))
    }

    fn start(&self) -> Result<Value, ApiError> {
        Err(ApiError::bad_request("not now"))
    }

    fn tells(&self, tell: Tell) {
        *self.0.lock().unwrap() = Some(tell);
    }
}

/// D379: a sync says itself as an event only to who asked for it. A desktop app
/// from before it reads everything again at an event it does not know.
#[test]
fn only_who_asked_for_it_is_told_of_a_sync() {
    let sh = shared(Engine::open_in_memory().unwrap());
    let host = Fake::default();
    connect(&host, &sh.hub);
    let subscribed = |params: Value| {
        let (tx, rx) = mpsc::sync_channel(4);
        let mut id = None;
        let line = json!({ "tasqx": "1", "method": "subscribe", "params": params });
        let ack = try_subscribe(&line.to_string(), &sh, &tx, &mut id).unwrap();
        let ack: Value = serde_json::from_str(&ack).unwrap();
        (rx, ack["result"].clone())
    };
    let (before, ack) = subscribed(json!({}));
    assert_eq!(ack, json!({ "subscribed": true }));
    let (asked, ack) = subscribed(json!({ "sync": true }));
    assert_eq!(ack, json!({ "subscribed": true, "sync": true }));

    host.0.lock().unwrap().as_ref().unwrap()(json!({ "running": null }));
    let told: Value = serde_json::from_str(&asked.try_recv().unwrap()).unwrap();
    let is = json!({ "tasqx": "1", "event": "sync.changed", "data": { "running": null } });
    assert_eq!(told, is);
    assert!(before.try_recv().is_err());
    sh.hub.broadcast("a change\n");
    assert!(before.try_recv().is_ok() && asked.try_recv().is_ok());
}

/// Whoever holds the engine can wait for a disk; how sync stands is known
/// without it.
#[test]
fn both_methods_answer_while_the_engine_is_taken() {
    let mut sh = shared(Engine::open_in_memory().unwrap());
    sh.sync = Some(Arc::new(Fake::default()));
    let sh = Arc::new(sh);
    let _taken = lock_recover(&sh.engine);
    // On a thread of its own: one that wants the engine would wait for ever.
    let ask = |method: &str, params: Value| {
        let line = json!({ "tasqx": "1", "method": method, "params": params }).to_string();
        let (tell, answer) = mpsc::channel();
        let sh = Arc::clone(&sh);
        std::thread::spawn(move || tell.send(sh.answer(&line)));
        let answer = answer.recv_timeout(Duration::from_secs(30));
        answer.unwrap_or_else(|_| panic!("{method} waits for the engine"))
    };
    assert_eq!(ask("sync.status", json!({}))["result"]["of"], "the host");
    assert_eq!(
        ask("sync.start", json!({}))["error"],
        json!({ "code": "bad_request", "message": "not now" })
    );
    let unknown = ask("sync.start", json!({ "force": true }));
    let said = unknown["error"]["message"].as_str().unwrap();
    assert!(said.contains("force"), "{said}");
    assert!(!sh.shutdown.load(Ordering::Relaxed));
}

#[test]
fn without_a_host_both_methods_say_who_answers_them() {
    let sh = shared(Engine::open_in_memory().unwrap());
    for method in crate::dispatch::DAEMON_METHODS {
        let answer = sh.answer(&json!({ "tasqx": "1", "method": method }).to_string());
        assert_eq!(answer["error"]["code"], "bad_request", "{answer}");
        let said = answer["error"]["message"].as_str().unwrap();
        assert!(said.contains("`tasqx daemon`"), "{said}");
    }
}
