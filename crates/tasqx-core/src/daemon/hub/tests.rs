//! A subscriber that falls behind is told how much it missed, and where.

use std::thread;
use std::time::Duration;

use serde_json::Value;

use super::*;
use crate::daemon::events::pump;
use crate::daemon::shared::Shared;
use crate::daemon::tests::{add_task, shared_logging_to};
use crate::engine::Engine;
use crate::log::StderrLogger;

/// #248, the quiet case: flood a subscriber past its queue, let it drain,
/// and the gap marker must arrive **with no further write**. `broadcast`
/// alone can only send the marker while sending something else, so before
/// `flush_gaps` the subscriber held a view N events stale for as long as
/// the store stayed quiet — and the burst that congests a consumer (the
/// bulk import `OUT_QUEUE_CAP`'s comment names) is exactly the write that
/// tends to be the last one for a while.
#[test]
fn a_gap_marker_reaches_a_drained_subscriber_without_a_further_event() {
    let hub = Hub::new(Arc::new(StderrLogger));
    // A deliberately tiny queue: the mechanism is capacity-relative, and
    // OUT_QUEUE_CAP frames of flood would test patience, not delivery.
    let (tx, rx) = mpsc::sync_channel::<String>(2);
    hub.register(tx);

    for line in ["a\n", "b\n", "c\n", "d\n"] {
        hub.broadcast(line);
    }
    assert_eq!(rx.try_recv().as_deref(), Ok("a\n"), "the queue held two");
    assert_eq!(rx.try_recv().as_deref(), Ok("b\n"), "the queue held two");
    assert!(
        rx.try_recv().is_err(),
        "the premise: the flood is over, the queue is drained, and nothing \
         has told the subscriber it is two events short"
    );

    hub.flush_gaps();
    let marker = rx
        .try_recv()
        .expect("the marker must arrive with no further write");
    assert!(
        marker.contains("\"event\":\"task.changed.gap\"") && marker.contains("\"dropped\":2"),
        "the marker must carry the exact count: {marker}"
    );

    // The debt is settled: flushing again delivers nothing, and a fresh
    // broadcast arrives as an ordinary frame with no second marker.
    hub.flush_gaps();
    assert!(
        rx.try_recv().is_err(),
        "a settled debt must not re-announce"
    );
    hub.broadcast("e\n");
    assert_eq!(rx.try_recv().as_deref(), Ok("e\n"));
    assert!(rx.try_recv().is_err());
}

fn frame(rx: &mpsc::Receiver<String>, what: &str) -> Value {
    let line = rx
        .recv_timeout(Duration::from_secs(1))
        .unwrap_or_else(|_| panic!("{what}: nothing was pushed"));
    serde_json::from_str(line.trim()).expect("pushed frames are JSON")
}

/// A dropped broadcast must be *reported*, not merely survived. The bounded
/// queue is the right memory bound, but the subscriber has no way to notice
/// the loss: non-TTY `watch` emits one line per event and never resyncs, so
/// a dropped row is a permanently missing record in a stream scripts tally.
#[test]
fn a_subscriber_that_missed_events_is_told_how_many_before_the_next_one() {
    let hub = Hub::new(Arc::new(StderrLogger));
    let (tx, rx) = mpsc::sync_channel::<String>(2);
    hub.register(tx);

    hub.broadcast("a\n");
    hub.broadcast("b\n");
    // The subscriber is not draining: these three are lost.
    hub.broadcast("c\n");
    hub.broadcast("d\n");
    hub.broadcast("e\n");
    assert_eq!(rx.recv().unwrap(), "a\n");
    assert_eq!(rx.recv().unwrap(), "b\n");

    hub.broadcast("f\n");
    let marker = frame(&rx, "gap marker");
    assert_eq!(
        marker["event"], "task.changed.gap",
        "the gap must be its own event, not a counterfeit task.changed"
    );
    assert_eq!(
        marker["data"]["dropped"], 3,
        "the marker must carry the exact number of lost events"
    );
    assert_eq!(
        rx.recv().unwrap(),
        "f\n",
        "the marker precedes the first event the subscriber can receive again"
    );

    hub.broadcast("g\n");
    assert_eq!(
        rx.recv().unwrap(),
        "g\n",
        "a delivered marker clears the debt; it must not repeat"
    );
}

/// The marker itself goes through the same bounded queue, so it can be
/// dropped too. If that reset the counter, the loss would become invisible
/// again at exactly the moment it is largest.
#[test]
fn a_gap_marker_that_cannot_be_queued_keeps_the_debt() {
    let hub = Hub::new(Arc::new(StderrLogger));
    let (tx, rx) = mpsc::sync_channel::<String>(1);
    hub.register(tx);

    hub.broadcast("a\n"); // fills the queue
    hub.broadcast("b\n"); // dropped (1)
    hub.broadcast("c\n"); // dropped (2)
    hub.broadcast("d\n"); // marker cannot be queued either; d dropped (3)
    assert_eq!(rx.recv().unwrap(), "a\n");

    hub.broadcast("e\n");
    let marker = frame(&rx, "deferred gap marker");
    assert_eq!(marker["event"], "task.changed.gap");
    assert_eq!(
        marker["data"]["dropped"], 3,
        "an undeliverable marker must not swallow the events it was counting"
    );
}

/// A sink that answers a congestion line by pumping the daemon it came
/// from, the way a sink that queries the daemon back reaches its locks.
#[derive(Default)]
struct Repumping {
    sh: std::sync::OnceLock<Shared>,
    lines: Mutex<Vec<String>>,
    done: Mutex<Option<mpsc::Sender<()>>>,
}

impl Logger for Repumping {
    fn log(&self, _component: &str, message: &str) {
        lock_recover(&self.lines).push(message.to_string());
        if message.contains("is not draining its queue") {
            if let Some(sh) = self.sh.get() {
                pump(sh).unwrap();
            }
            if let Some(done) = lock_recover(&self.done).take() {
                let _ = done.send(());
            }
        }
    }
}

/// Codex review of #367: the hub logged under the subscriber mutex, and
/// a pump under the watermark mutex too, so a sink that re-enters the
/// daemon deadlocked on the locks its own line was logged under. The line
/// is delivered after both are released, and the gap marker still goes
/// out right before the first frame the subscriber can take again.
#[test]
fn a_sink_that_reenters_the_daemon_does_not_stall_and_the_gap_keeps_its_place() {
    let sink = Arc::new(Repumping::default());
    let (done_tx, done_rx) = mpsc::channel();
    *lock_recover(&sink.done) = Some(done_tx);
    let sh = shared_logging_to(Engine::open_in_memory().unwrap(), sink.clone());
    assert!(sink.sh.set(sh.clone()).is_ok());
    let (tx, rx) = mpsc::sync_channel(2);
    sh.hub.register(tx);
    add_task(&sh, "queued");
    add_task(&sh, "fills the queue");
    add_task(&sh, "is dropped");

    let pumper = {
        let sh = sh.clone();
        thread::spawn(move || pump(&sh).unwrap())
    };
    assert!(
        done_rx.recv_timeout(Duration::from_secs(10)).is_ok(),
        "a sink that pumps the daemon from its congestion line stalled"
    );
    pumper.join().unwrap();

    // The congestion line came before its recovery, and the frames in
    // order: the two queued events, then the marker, then the next event.
    assert_eq!(frame(&rx, "first event")["event"], "task.changed");
    assert_eq!(frame(&rx, "second event")["event"], "task.changed");
    add_task(&sh, "after the gap");
    pump(&sh).unwrap();
    let marker = frame(&rx, "gap marker");
    assert_eq!(marker["event"], "task.changed.gap");
    assert_eq!(marker["data"]["dropped"], 1);
    assert_eq!(frame(&rx, "next event")["event"], "task.changed");
    let lines = lock_recover(&sink.lines).clone();
    assert!(
        lines[0].contains("is not draining its queue")
            && lines[1].contains("resumed after dropping 1 event(s)"),
        "{lines:?}"
    );
}
