use std::io::Write;

use super::*;
use crate::otlp::tests::logs_doc;

// ---- end-to-end over a real socket ----

/// Records every line, so a test asserts on what one sink was given.
#[derive(Default)]
struct Collecting(Mutex<Vec<String>>);

impl Logger for Collecting {
    fn log(&self, component: &str, message: &str) {
        self.0
            .lock()
            .unwrap()
            .push(crate::log::format_line(component, message));
    }
}

/// POST one `application/x-protobuf` export and read the whole response.
fn post_protobuf(addr: std::net::SocketAddr) -> String {
    use std::io::Read;
    let mut stream = std::net::TcpStream::connect(addr).expect("connect to receiver");
    stream
        .write_all(
            b"POST /v1/logs HTTP/1.1\r\nContent-Type: application/x-protobuf\r\n\
              Content-Length: 2\r\nConnection: close\r\n\r\n{}",
        )
        .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

/// A sink that panics on the first line it is given.
#[derive(Default)]
struct FailsOnce {
    failed: AtomicBool,
    seen: Collecting,
}

impl Logger for FailsOnce {
    fn log(&self, component: &str, message: &str) {
        assert!(
            self.failed.swap(true, Ordering::Relaxed),
            "the first line fails"
        );
        self.seen.log(component, message);
    }
}

/// Codex review of task #88: the once flag latched even when the sink did
/// not take the hint, so a lost first hint was never said at all.
#[test]
fn a_hint_the_sink_did_not_take_is_given_on_the_next_rejection() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind ephemeral");
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let sink = Arc::new(FailsOnce::default());
    let engine = Arc::new(Mutex::new(Engine::open_in_memory().unwrap()));
    let shutdown = Arc::new(AtomicBool::new(false));
    let activity: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));
    let handle = {
        let shutdown = shutdown.clone();
        let logger: Arc<dyn Logger> = sink.clone();
        thread::spawn(move || accept_loop(&listener, &engine, &shutdown, &activity, &logger))
    };
    for _ in 0..3 {
        assert!(post_protobuf(addr).starts_with("HTTP/1.1 415"));
    }
    shutdown.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let hints = sink.seen.0.lock().unwrap().len();
    assert_eq!(hints, 1, "the lost hint is given once, on the next 415");
}

/// Codex review of #367: the protobuf hint was deduplicated for the whole
/// process, so a second receiver with its own sink never got it once a
/// first one had logged a 415. Each receiver owes its own sink one hint,
/// and repeats on the same receiver stay quiet.
#[test]
fn each_receiver_gives_its_own_sink_one_protobuf_hint() {
    let shutdown = Arc::new(AtomicBool::new(false));
    let mut receivers = Vec::new();
    for _ in 0..2 {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind ephemeral");
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let sink = Arc::new(Collecting::default());
        let engine = Arc::new(Mutex::new(Engine::open_in_memory().unwrap()));
        let shutdown = shutdown.clone();
        let activity: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));
        let logger: Arc<dyn Logger> = sink.clone();
        let handle =
            thread::spawn(move || accept_loop(&listener, &engine, &shutdown, &activity, &logger));
        receivers.push((addr, sink, handle));
    }

    for (addr, _, _) in &receivers {
        for _ in 0..2 {
            let response = post_protobuf(*addr);
            assert!(response.starts_with("HTTP/1.1 415"), "{response}");
        }
    }
    shutdown.store(true, Ordering::Relaxed);

    for (n, (_, sink, handle)) in receivers.into_iter().enumerate() {
        handle.join().unwrap();
        let hints: Vec<String> = sink
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|line| line.contains("rejected a application/x-protobuf export"))
            .cloned()
            .collect();
        assert_eq!(
            hints.len(),
            1,
            "receiver {n} must log the hint once to its own sink, got {hints:?}"
        );
    }
}

#[test]
fn a_slow_connection_does_not_delay_another() {
    use std::io::Read;
    use std::net::TcpStream;

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind ephemeral");
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let engine = Arc::new(Mutex::new(Engine::open_in_memory().unwrap()));
    let shutdown = Arc::new(AtomicBool::new(false));
    let activity: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));
    let handle = {
        let engine = engine.clone();
        let shutdown = shutdown.clone();
        let activity = activity.clone();
        let logger: Arc<dyn Logger> = Arc::new(crate::log::StderrLogger);
        thread::spawn(move || accept_loop(&listener, &engine, &shutdown, &activity, &logger))
    };

    let mut slow = TcpStream::connect(addr).expect("connect slow peer");
    slow.write_all(b"POST /v1/logs HTTP/1.1\r\n").unwrap();
    thread::sleep(ACCEPT_STEP * 3);

    let started = Instant::now();
    let mut fast = TcpStream::connect(addr).expect("connect fast peer");
    fast.write_all(
        b"POST /v1/logs HTTP/1.1\r\nContent-Type: application/json\r\n\
          Content-Length: 2\r\nConnection: close\r\n\r\n{}",
    )
    .unwrap();
    let mut response = String::new();
    fast.read_to_string(&mut response).unwrap();
    let waited = started.elapsed();

    shutdown.store(true, Ordering::Relaxed);
    drop(slow);
    handle.join().unwrap();

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(
        waited < Duration::from_secs(2),
        "the fast peer waited {waited:?} behind the slow one"
    );
}

#[test]
fn a_posted_export_is_parsed_and_buffered_then_answered_200() {
    use std::io::Read;
    use std::net::TcpStream;

    // Ephemeral port so parallel test runs never collide; the loop is driven
    // directly (not through the bind path) so we know the address to POST to.
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind ephemeral");
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();

    let engine = Arc::new(Mutex::new(Engine::open_in_memory().unwrap()));
    let shutdown = Arc::new(AtomicBool::new(false));
    let activity: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));
    let handle = {
        let engine = engine.clone();
        let shutdown = shutdown.clone();
        let activity = activity.clone();
        let logger: Arc<dyn Logger> = Arc::new(crate::log::StderrLogger);
        thread::spawn(move || accept_loop(&listener, &engine, &shutdown, &activity, &logger))
    };

    let body = serde_json::to_string(&logs_doc(
        "claude_code.api_request",
        "1774339200000000000",
        &[
            ("input_tokens", r#"{"intValue":"100"}"#),
            ("output_tokens", r#"{"intValue":"50"}"#),
            ("session.id", r#"{"stringValue":"sess-live"}"#),
        ],
    ))
    .unwrap();
    let headers = format!(
        "POST /v1/logs HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );

    let mut stream = TcpStream::connect(addr).expect("connect to receiver");
    // Deliberately split the request and pause between the halves, longer
    // than one `ACCEPT_STEP`, so the receiver's first read on the BODY is
    // guaranteed to find an EMPTY buffer.
    //
    // Without this pause the test cannot fail. Writing the whole request
    // microseconds after connect, while `accept_loop` polls on a 50 ms
    // step, means every byte is already in the receive buffer by the time
    // `accept` returns, so a single read satisfies the whole request and
    // the socket's blocking mode never matters. That kept this test green
    // over a receiver that was genuinely broken wherever an accepted
    // socket inherits the listener's O_NONBLOCK — macOS AND Windows — a
    // read past the buffered bytes returning WouldBlock, which
    // `read_exact` reports as a 400 on a valid export. Split like this,
    // the test reddens on a nonblocking accepted stream and passes on a
    // blocking one, so deleting the `set_nonblocking(false)` in
    // `handle_connection` is a mutation this guard actually catches —
    // verified by doing exactly that on Windows and watching it fail.
    //
    // WHICH of the two calls below reports the failure depends on buffering,
    // so both carry the explanation. An earlier version of this comment
    // asserted the second WRITE is what fails and put the diagnostic only
    // there; measured on Windows with the `set_nonblocking(false)` deleted,
    // the write SUCCEEDS — the bytes land in the socket buffer of a peer
    // that has already gone — and the failure surfaces on the read, which
    // was then the bare connection-reset errno the comment claimed to have
    // replaced. A comment describing a diagnostic that does not fire is
    // worse than none: the first Darwin run of this guard is exactly when a
    // maintainer needs the explanation, and they would not have got it.
    let split_write = (|| -> std::io::Result<()> {
        stream.write_all(headers.as_bytes())?;
        stream.flush()?;
        thread::sleep(ACCEPT_STEP * 3);
        stream.write_all(body.as_bytes())?;
        stream.flush()
    })();
    assert!(
        split_write.is_ok(),
        "the receiver hung up mid-request instead of waiting for the body — \
         the accepted socket is nonblocking, so a read past the buffered \
         bytes returned WouldBlock and was mistaken for a dead peer: {:?}",
        split_write.unwrap_err()
    );
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap_or_else(|e| {
        panic!(
            "the receiver hung up instead of waiting for the body — the \
             accepted socket is nonblocking, so a read past the buffered \
             bytes returned WouldBlock and was mistaken for a dead peer. \
             This is the arm that fires in practice; see the comment above. \
             Cause: {e:?}"
        )
    });

    shutdown.store(true, Ordering::Relaxed);
    handle.join().unwrap();

    // The accept loop stamped the activity clock. This is what D5's idle
    // shutdown reads to tell a busy receiver from a silent one; an accept
    // loop that forgot to stamp would leave `[otlp] enabled` unable to hold
    // a daemon open through an export it is in the middle of receiving.
    assert!(
        activity.lock().unwrap().is_some(),
        "an accepted OTLP peer must stamp the D5 activity clock"
    );

    assert!(
        response.starts_with("HTTP/1.1 200"),
        "expected 200, got: {response}"
    );
    assert!(response.contains("partialSuccess"), "{response}");

    // The sample landed in the buffer, correlated by its session id.
    let (samples, tool) = engine
        .lock()
        .unwrap()
        .otlp_samples_for_session("sess-live")
        .unwrap();
    assert_eq!(samples.len(), 1, "the POSTed sample was buffered");
    assert_eq!(samples[0].input_tokens, 100);
    assert_eq!(samples[0].output_tokens, 50);
    assert_eq!(tool.as_deref(), Some("claude-code"));
}
