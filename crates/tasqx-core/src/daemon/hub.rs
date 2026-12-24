//! The subscribers and the broadcast to them, gaps included.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};

use serde_json::json;

use super::lock_recover;
use crate::log::Logger;

/// Per-connection outbound queue depth. Responses *and* event pushes share this
/// bounded channel, so a subscriber that stops reading its socket can never make
/// daemon memory grow without bound: broadcasts to a full queue are dropped and
/// the subscriber misses events until it drains.
///
/// This comment used to call that self-healing because "`watch` re-renders the
/// whole working set on the next event it does receive". That holds for the TTY
/// branch only. The non-TTY branch emits one line per event and never resyncs,
/// so for it a drop is unrecoverable data loss, not a coalesced redraw — which
/// is why [`Hub::broadcast`] announces the gap instead of hiding it. A bulk
/// import through the external-writer path (uncapped by `MAX_FRAME_BYTES`) plus
/// a slow consumer is enough to trigger it in practice.
pub(super) const OUT_QUEUE_CAP: usize = 1024;

/// One registered subscriber: its hub-assigned id, the sending half of its
/// connection's writer channel, and how many broadcasts its full queue has
/// swallowed since the last frame it could actually receive.
///
/// This was a `(u64, SyncSender<String>)` alias, which said nothing about which
/// `u64` — and had nowhere to keep the drop count that makes a lost event
/// reportable instead of merely survivable.
struct Subscriber {
    id: u64,
    tx: mpsc::SyncSender<String>,
    /// Events dropped since this subscriber last accepted a frame. Cleared only
    /// when the gap marker carrying the count is actually queued, so the debt
    /// can never be lost by the very congestion that created it.
    dropped: u64,
    /// Whether it asked to be told of syncs (D379).
    syncs: bool,
}

/// The frame that tells a subscriber it missed `dropped` events.
///
/// A new event name is additive under the frozen `"tasqx":"1"` API (DESIGN.md
/// §6a) and `subscribe` is all-or-nothing, so no per-event filtering has to
/// learn about it. `op` is redundant for a reader that switches on `event`; it
/// is here because the shipping non-TTY `watch` arm does not switch on the
/// event name yet and prints `task.changed op=<data.op or "change">` for any
/// frame with an `event` key. Without it the marker would render as a
/// counterfeit `task.changed` line and make the stream strictly worse than the
/// silence it replaces. Drop the field once that arm reads `event`.
fn gap_notification(dropped: u64) -> String {
    let notif = json!({
        "tasqx": crate::API_VERSION,
        "event": "task.changed.gap",
        "data": { "op": "gap", "dropped": dropped },
    });
    format!("{notif}\n")
}

/// A simple in-memory broadcast hub: every subscriber registers the `Sender`
/// end of its connection's writer channel, so a broadcast is just an in-memory
/// `send` per subscriber (never blocks on socket I/O).
#[derive(Clone)]
pub(super) struct Hub {
    subs: Arc<Mutex<Vec<Subscriber>>>,
    next: Arc<AtomicU64>,
    logger: Arc<dyn Logger>,
}

impl Hub {
    pub(super) fn new(logger: Arc<dyn Logger>) -> Self {
        Hub {
            subs: Arc::new(Mutex::new(Vec::new())),
            next: Arc::new(AtomicU64::new(1)),
            logger,
        }
    }
    pub(super) fn register(&self, tx: mpsc::SyncSender<String>) -> u64 {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        lock_recover(&self.subs).push(Subscriber {
            id,
            tx,
            dropped: 0,
            syncs: false,
        });
        id
    }
    /// The subscriber `id` is told of syncs from now on.
    pub(super) fn tell_of_syncs(&self, id: u64) {
        let mut subs = lock_recover(&self.subs);
        for sub in subs.iter_mut().filter(|sub| sub.id == id) {
            sub.syncs = true;
        }
    }
    pub(super) fn unregister(&self, id: u64) {
        lock_recover(&self.subs).retain(|s| s.id != id);
    }
    /// How many subscribers are registered right now.
    ///
    /// Asked by the idle-shutdown check (D5). A subscriber always sits on an
    /// admitted connection today, so this cannot exceed the permit count — but
    /// the two answer different questions, and the one that matters here is
    /// this one: a subscriber is a consumer that would silently stop receiving
    /// `task.changed` frames if the daemon left, which the permit count
    /// describes only by accident of how registration happens to be wired.
    pub(super) fn subscribers(&self) -> usize {
        lock_recover(&self.subs).len()
    }
    /// Push a line to every subscriber. Never blocks the daemon: the send is a
    /// non-blocking `try_send` on a bounded queue. A disconnected subscriber is
    /// pruned; a *full* one keeps its slot and misses this event (bounded
    /// memory, no head-of-line blocking of the broadcaster).
    ///
    /// A miss is **counted and then announced**, because a silent drop is not
    /// recoverable for every consumer: only the full-redraw (TTY) `watch` branch
    /// re-reads the whole working set on the next event it does receive. The
    /// non-TTY branch emits exactly one line per event and never resyncs, so a
    /// dropped row there is a permanently missing record in a stream scripts
    /// tally — with nothing in the stream to attribute the difference to. The
    /// marker goes out immediately *before* the first frame the subscriber can
    /// take again, so the gap is always reported at the position it happened.
    ///
    /// `retain_mut`, not `retain`: the closure has to update `dropped`.
    pub(super) fn broadcast(&self, line: &str) {
        // Logged under the subscriber mutex, delivered after it (D281).
        crate::log::deferred(|| self.broadcast_locked(line, |_| true));
    }

    /// The same, to who asked to be told of syncs. One that misses it hears so
    /// as with any other event, and asks how sync stands.
    pub(super) fn broadcast_sync(&self, line: &str) {
        crate::log::deferred(|| self.broadcast_locked(line, |sub| sub.syncs));
    }

    /// [`Hub::broadcast`]'s body, run inside [`crate::log::deferred`].
    fn broadcast_locked(&self, line: &str, is_for: fn(&Subscriber) -> bool) {
        let mut subs = lock_recover(&self.subs);
        subs.retain_mut(|sub| {
            if !is_for(sub) {
                return true;
            }
            if sub.dropped > 0 {
                match sub.tx.try_send(gap_notification(sub.dropped)) {
                    Ok(()) => {
                        self.logger.log(
                            "daemon",
                            &format!(
                                "subscriber {} resumed after dropping {} event(s)",
                                sub.id, sub.dropped
                            ),
                        );
                        sub.dropped = 0;
                    }
                    // Still congested. Keep the debt (this line is lost too) and
                    // do not attempt the event: the queue that just refused a
                    // marker will refuse it as well, and clearing the counter
                    // here would erase the loss at its largest.
                    Err(mpsc::TrySendError::Full(_)) => {
                        sub.dropped += 1;
                        return true;
                    }
                    Err(mpsc::TrySendError::Disconnected(_)) => return false,
                }
            }
            self.offer(sub, line)
        });
    }

    /// Queue `line` for a subscriber that owes no gap: `false` when it is gone.
    fn offer(&self, sub: &mut Subscriber, line: &str) -> bool {
        match sub.tx.try_send(line.to_string()) {
            Ok(()) => true,
            Err(mpsc::TrySendError::Full(_)) => {
                // One line per congestion episode, not per lost event: the
                // operator needs to know a subscriber fell behind, and the
                // total arrives with the recovery line above.
                if sub.dropped == 0 {
                    self.logger.log(
                            "daemon",
                            &format!(
                                "subscriber {} is not draining its queue (cap {OUT_QUEUE_CAP}); dropping events",
                                sub.id
                            ),
                        );
                }
                sub.dropped += 1;
                true
            }
            Err(mpsc::TrySendError::Disconnected(_)) => false,
        }
    }

    /// Deliver pending gap markers to subscribers whose queues have room
    /// again, without waiting for a further broadcast (#248).
    ///
    /// [`Hub::broadcast`] can only send the marker while sending something
    /// else, so when the burst that congested a subscriber is also the last
    /// write for a while, the subscriber sits on a view N events stale with no
    /// signal at all — and the scenario `OUT_QUEUE_CAP`'s own comment names, a
    /// bulk import plus a slow consumer, is precisely the write that tends to
    /// be the last one. The accept loop calls this every iteration, so
    /// delivery is bounded by the accept cadence (~20 ms while idle) instead
    /// of by the next mutation. The marker still precedes the first frame the
    /// subscriber can take again: either this delivers it first, or a racing
    /// broadcast does through its own gap-first arm.
    ///
    /// A still-full queue leaves the debt **unchanged** — unlike the refusal
    /// inside `broadcast`, no event rode on this attempt, so nothing new was
    /// lost by it.
    pub(super) fn flush_gaps(&self) {
        // Logged under the subscriber mutex, delivered after it (D281).
        crate::log::deferred(|| self.flush_gaps_locked());
    }

    /// [`Hub::flush_gaps`]'s body, run inside [`crate::log::deferred`].
    fn flush_gaps_locked(&self) {
        let mut subs = lock_recover(&self.subs);
        subs.retain_mut(|sub| {
            if sub.dropped == 0 {
                return true;
            }
            match sub.tx.try_send(gap_notification(sub.dropped)) {
                Ok(()) => {
                    self.logger.log(
                        "daemon",
                        &format!(
                            "subscriber {} resumed after dropping {} event(s)",
                            sub.id, sub.dropped
                        ),
                    );
                    sub.dropped = 0;
                    true
                }
                Err(mpsc::TrySendError::Full(_)) => true,
                Err(mpsc::TrySendError::Disconnected(_)) => false,
            }
        });
    }
}

#[cfg(test)]
mod tests;
