//! Engine diagnostic logging.
//!
//! One [`Logger`] seam for `tasqx-core`: [`StderrLogger`] writes formatted
//! `tasqx <component>: <message>` lines to stderr, [`crate::daemon::DaemonOptions::logger`]
//! lets callers and tests inject a custom sink, and the crate-private `line`
//! writes through the sink in scope on this thread, the default stderr sink
//! when there is none.
//!
//! The daemon never calls its sink while it holds a lock (D281). It wraps the
//! configured sink in a `Deferring` logger and runs each locked section
//! inside `deferred`: a line logged there is held in a thread-local buffer
//! and delivered, in order, on the same thread once the section has returned
//! and its guards have dropped. A sink that panics is contained at the call.

use std::cell::RefCell;
use std::io::Write;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::thread;

/// A diagnostic log sink. `Send + Sync` so the daemon can share one behind an
/// `Arc` across its background threads.
pub trait Logger: Send + Sync {
    /// Record one diagnostic `message` attributed to `component`. An empty
    /// `component` marks a line whose stderr bytes predate the
    /// `tasqx <component>: ` prefix and keep their legacy spelling.
    fn log(&self, component: &str, message: &str);

    /// [`log`](Self::log), and whether the line was taken: `false` when the
    /// sink panicked. A wrapper that holds the line for later delivery says
    /// `true` once it holds it.
    fn log_delivered(&self, component: &str, message: &str) -> bool {
        std::panic::catch_unwind(AssertUnwindSafe(|| self.log(component, message))).is_ok()
    }
}

/// The default sink: writes `tasqx <component>: <message>` to stderr.
pub struct StderrLogger;

impl Logger for StderrLogger {
    fn log(&self, component: &str, message: &str) {
        write_line(&mut std::io::stderr().lock(), component, message);
    }
}

/// Format one log line as `tasqx <component>: <message>`, or the bare
/// `message` for the empty component.
pub(crate) fn format_line(component: &str, message: &str) -> String {
    if component.is_empty() {
        message.to_string()
    } else {
        format!("tasqx {component}: {message}")
    }
}

/// Write one formatted log line and a trailing newline to `out`.
pub(crate) fn write_line(out: &mut impl Write, component: &str, message: &str) {
    let _ = writeln!(out, "{}", format_line(component, message));
}

/// A line held back by [`deferred`], with the sink it is owed to.
struct Held {
    sink: Arc<dyn Logger>,
    component: String,
    message: String,
}

thread_local! {
    static SCOPED: RefCell<Option<Arc<dyn Logger>>> = const { RefCell::new(None) };
    static HELD: RefCell<Option<Vec<Held>>> = const { RefCell::new(None) };
    /// The sinks this thread is inside a call to, by data address.
    static ACTIVE: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

/// Write one diagnostic line to the sink `with_sink` put in scope on this
/// thread, or to the default stderr sink.
///
/// Standalone helpers deep in the engine (the Codex transcript parser) have no
/// sink to hand; on a daemon thread this is how their lines still reach
/// [`crate::daemon::DaemonOptions::logger`].
pub(crate) fn line(component: &str, message: &str) {
    match SCOPED.with(|s| s.borrow().clone()) {
        Some(sink) => {
            deliver(&*sink, component, message);
        }
        None => StderrLogger.log(component, message),
    }
}

/// Call `sink` with one line, and say whether it took it.
///
/// The one sink boundary. A panic anywhere in the call, an overriding
/// [`Logger::log_delivered`] included, is contained here, so the next
/// diagnostic is still delivered. A sink that this thread is already inside
/// a call to, re-entering itself (through `line`, say), gets the nested line
/// written to stderr instead; any other sink is called as usual.
pub(crate) fn deliver(sink: &dyn Logger, component: &str, message: &str) -> bool {
    let key = std::ptr::from_ref(sink).cast::<()>() as usize;
    if ACTIVE.with(|a| a.borrow().contains(&key)) {
        StderrLogger.log(component, message);
        return true;
    }
    struct Leave(usize);
    impl Drop for Leave {
        fn drop(&mut self) {
            ACTIVE.with(|a| {
                let mut a = a.borrow_mut();
                if let Some(at) = a.iter().rposition(|k| *k == self.0) {
                    a.remove(at);
                }
            });
        }
    }
    ACTIVE.with(|a| a.borrow_mut().push(key));
    let _leave = Leave(key);
    std::panic::catch_unwind(AssertUnwindSafe(|| sink.log_delivered(component, message)))
        .unwrap_or(false)
}

/// Run `f`, which takes and drops a lock, holding back every line a
/// [`Deferring`] logger is given on this thread until `f` has returned; then
/// deliver them on this thread, in the order they were logged.
///
/// Nested calls share the outermost buffer, so a line logged under an inner
/// lock waits for the outer one too. If `f` unwinds, its guards drop first,
/// the held lines are delivered, and the panic then resumes. The order is
/// the order of ONE thread's lines; lines from different threads interleave
/// as their sections end.
pub(crate) fn deferred<R>(f: impl FnOnce() -> R) -> R {
    let outermost = HELD.with(|h| {
        let mut h = h.borrow_mut();
        h.is_none() && {
            *h = Some(Vec::new());
            true
        }
    });
    if !outermost {
        return f();
    }
    let outcome = std::panic::catch_unwind(AssertUnwindSafe(f));
    let held = HELD.with(|h| h.borrow_mut().take()).unwrap_or_default();
    for line in held {
        deliver(&*line.sink, &line.component, &line.message);
    }
    match outcome {
        Ok(value) => value,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

/// The daemon's wrapper around its configured sink: inside [`deferred`] it
/// holds each line before any sink is called, and anywhere else it delivers
/// it at once, a panic in the sink contained.
pub(crate) struct Deferring(Arc<dyn Logger>);

impl Deferring {
    pub(crate) fn new(sink: Arc<dyn Logger>) -> Self {
        Deferring(sink)
    }
}

impl Logger for Deferring {
    fn log(&self, component: &str, message: &str) {
        self.log_delivered(component, message);
    }

    fn log_delivered(&self, component: &str, message: &str) -> bool {
        let held = HELD.with(|h| match h.borrow_mut().as_mut() {
            Some(held) => {
                held.push(Held {
                    sink: self.0.clone(),
                    component: component.to_string(),
                    message: message.to_string(),
                });
                true
            }
            None => false,
        });
        held || deliver(&*self.0, component, message)
    }
}

/// Run `f` with `sink` as the target of [`line()`] on this thread, restoring
/// the previous one afterwards, even when `f` panics.
pub(crate) fn with_sink<R>(sink: Arc<dyn Logger>, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<Arc<dyn Logger>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            SCOPED.with(|s| *s.borrow_mut() = self.0.take());
        }
    }
    let _restore = Restore(SCOPED.with(|s| s.borrow_mut().replace(sink)));
    f()
}

/// Spawn a thread with this thread's sink, if any, in scope for [`line()`]
/// there too. Every daemon thread starts through this, so a standalone helper
/// it reaches (the Codex transcript parser) logs to the daemon's sink.
pub(crate) fn spawn<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> thread::JoinHandle<T> {
    match SCOPED.with(|s| s.borrow().clone()) {
        Some(sink) => thread::spawn(move || with_sink(sink, f)),
        None => thread::spawn(f),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn format_line_prefixes_component_and_message() {
        assert_eq!(
            format_line("daemon", "listening on sock"),
            "tasqx daemon: listening on sock"
        );
        assert_eq!(
            format_line("mcp", "memory refresh failed: io"),
            "tasqx mcp: memory refresh failed: io"
        );
    }

    #[test]
    fn write_line_emits_formatted_line_with_newline() {
        let mut out = Vec::new();
        write_line(&mut out, "tokens", "codex token-count drift");
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "tasqx tokens: codex token-count drift\n"
        );
    }

    #[test]
    fn the_empty_component_keeps_the_legacy_unprefixed_line() {
        let mut out = Vec::new();
        write_line(&mut out, "", "codex token-count drift in x");
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "codex token-count drift in x\n"
        );
    }

    #[derive(Default)]
    struct Collecting(Mutex<Vec<(String, String)>>);

    impl Logger for Collecting {
        fn log(&self, component: &str, message: &str) {
            self.0
                .lock()
                .unwrap()
                .push((component.to_string(), message.to_string()));
        }
    }

    #[test]
    fn line_reaches_the_sink_in_scope_and_stderr_again_after_it() {
        let sink = Arc::new(Collecting::default());
        with_sink(sink.clone(), || line("tokens", "scoped"));
        line("tokens", "after the scope, to stderr");
        assert_eq!(
            *sink.0.lock().unwrap(),
            vec![("tokens".to_string(), "scoped".to_string())]
        );
    }

    fn messages(sink: &Collecting) -> Vec<String> {
        sink.0
            .lock()
            .unwrap()
            .iter()
            .map(|(_, m)| m.clone())
            .collect()
    }

    /// Codex review of #367: the daemon called its sink while it held its
    /// locks. Lines logged inside a locked section wait for it to return, and
    /// every line arrives in the order it was logged.
    #[test]
    fn held_lines_wait_for_the_section_and_arrive_in_order() {
        let sink = Arc::new(Collecting::default());
        let logger = Deferring::new(sink.clone());
        logger.log("daemon", "before");
        deferred(|| {
            logger.log("daemon", "held one");
            deferred(|| logger.log("daemon", "held two"));
            assert_eq!(messages(&sink), ["before"], "nothing leaks out early");
        });
        logger.log("daemon", "after");
        assert_eq!(messages(&sink), ["before", "held one", "held two", "after"]);
    }

    /// A sink that panics on the line `boom`.
    #[derive(Default)]
    struct Panicky(Collecting);

    impl Logger for Panicky {
        fn log(&self, component: &str, message: &str) {
            assert_ne!(message, "boom", "a sink that panics");
            self.0.log(component, message);
        }
    }

    /// Codex review of task #88: one panic in the sink must not stop the next
    /// diagnostic, held or not.
    #[test]
    fn a_panicking_sink_does_not_stop_the_next_diagnostic() {
        let sink = Arc::new(Panicky::default());
        let logger = Deferring::new(sink.clone());
        assert!(!logger.log_delivered("daemon", "boom"));
        logger.log("daemon", "after the panic");
        deferred(|| {
            logger.log("daemon", "boom");
            logger.log("daemon", "held after the panic");
        });
        assert_eq!(
            messages(&sink.0),
            ["after the panic", "held after the panic"]
        );
    }

    /// A sink that reports each line through `line()` as well.
    #[derive(Default)]
    struct Echoing(Collecting);

    impl Logger for Echoing {
        fn log(&self, component: &str, message: &str) {
            self.0.log(component, message);
            line(component, &format!("echo of {message}"));
        }
    }

    /// Codex review of task #88: a sink that calls `line()` must not recurse
    /// into itself; its nested line goes to stderr.
    #[test]
    fn a_sink_that_logs_through_line_does_not_recurse() {
        let sink = Arc::new(Echoing::default());
        let logger: Arc<dyn Logger> = Arc::new(Deferring::new(sink.clone()));
        with_sink(logger.clone(), || {
            line("daemon", "direct");
            logger.log("daemon", "through the wrapper");
            deferred(|| line("daemon", "held"));
        });
        assert_eq!(messages(&sink.0), ["direct", "through the wrapper", "held"]);
    }

    /// A sink whose own `log_delivered` panics on `boom`.
    #[derive(Default)]
    struct PanickyOverride(Collecting);

    impl Logger for PanickyOverride {
        fn log(&self, component: &str, message: &str) {
            self.0.log(component, message);
        }

        fn log_delivered(&self, component: &str, message: &str) -> bool {
            assert_ne!(message, "boom", "an override that panics");
            self.log(component, message);
            true
        }
    }

    /// Codex review of task #88: an overriding `log_delivered` ran outside
    /// the catch, and a panic there left the sink marked as busy, so its next
    /// line went to stderr.
    #[test]
    fn a_panicking_override_is_contained_and_the_next_line_still_arrives() {
        let sink = PanickyOverride::default();
        assert!(!deliver(&sink, "daemon", "boom"));
        assert!(deliver(&sink, "daemon", "next"));
        assert_eq!(messages(&sink.0), ["next"]);
    }

    /// A sink that forwards every line to another sink through `deliver`.
    struct Forwarding(Arc<Collecting>);

    impl Logger for Forwarding {
        fn log(&self, component: &str, message: &str) {
            deliver(&*self.0, component, &format!("forwarded {message}"));
        }
    }

    /// Codex review of task #88: the recursion guard was one flag per
    /// thread, so a sink handing a line to a DIFFERENT sink lost it to stderr.
    /// Only a sink re-entering itself falls back.
    #[test]
    fn a_sink_may_hand_a_line_to_another_sink() {
        let other = Arc::new(Collecting::default());
        let sink = Forwarding(other.clone());
        assert!(deliver(&sink, "daemon", "a"));
        assert_eq!(messages(&other), ["forwarded a"]);
    }

    /// Codex review of task #88: when a locked section unwound, its held
    /// lines went to stderr only. They reach the sink once the guards have
    /// dropped, and the panic still propagates.
    #[test]
    fn an_unwinding_section_still_delivers_its_held_lines_to_the_sink() {
        let sink = Arc::new(Collecting::default());
        let logger = Deferring::new(sink.clone());
        let unwound = std::panic::catch_unwind(AssertUnwindSafe(|| {
            deferred(|| {
                logger.log("daemon", "held before the panic");
                panic!("the section unwinds");
            })
        }));
        assert!(unwound.is_err(), "the panic must still propagate");
        assert_eq!(messages(&sink), ["held before the panic"]);
        logger.log("daemon", "after");
        assert_eq!(messages(&sink), ["held before the panic", "after"]);
    }

    /// Codex review of task #88: threads the daemon spawned bare had no sink
    /// in scope, so `line()` there went straight to stderr.
    #[test]
    fn a_spawned_thread_inherits_the_sink_in_scope() {
        let sink = Arc::new(Collecting::default());
        with_sink(sink.clone(), || {
            spawn(|| line("daemon", "from the child")).join().unwrap();
        });
        assert_eq!(messages(&sink), ["from the child"]);
    }
}
