mod fixtures;

use super::*;
use fixtures::*;

/// Task 38: the reader thread parks in a read before anything is sent (the
/// daemon sends no greeting), then frames are sent, and every one is
/// answered. On the old shared synchronous pipe handle the first write
/// never returned. The connect also comes straight after the startup
/// probe took the pipe instance, which on Windows is the busy pipe
/// `open_stream` has to wait out.
#[test]
fn frames_are_answered_while_the_reader_is_parked_in_a_read() {
    let scratch = ScratchDaemon::start("parked");
    let daemon = Arc::new(Daemon::default());
    let (sink, lines, closed) = caught();
    let ours = connect(&daemon, sink, reserve(&daemon), &scratch.socket).expect("connect");
    assert!(ours, "the scratch daemon runs as this user (D383)");
    wait_until_the_reader_is_parked(&daemon);

    for id in ["t38-a", "t38-b", "t38-c"] {
        send(&daemon, capabilities(id)).expect("send");
    }
    for id in ["t38-a", "t38-b", "t38-c"] {
        let line = lines
            .recv_timeout(REPLY)
            .unwrap_or_else(|_| panic!("no reply to {id} within {REPLY:?}"));
        assert!(line.contains(&format!(r#""id":"{id}""#)), "{id}: {line}");
    }

    close_connection(&daemon);
    assert_eq!(
        send(&daemon, capabilities("late")),
        Err(TRANSPORT_UNAVAILABLE.into())
    );
    assert!(
        closed.recv_timeout(QUIET).is_err(),
        "a disconnect on our terms raises no close event"
    );
}

/// The daemon going away ends the connection with exactly one close event,
/// and `daemon_send` answers transport_unavailable after it.
#[test]
fn the_daemon_going_away_closes_the_connection_once() {
    let mut scratch = ScratchDaemon::start("gone");
    let daemon = Arc::new(Daemon::default());
    let (sink, _lines, closed) = caught();
    connect(&daemon, sink, reserve(&daemon), &scratch.socket).expect("connect");
    wait_until_the_reader_is_parked(&daemon);

    scratch.child.kill().expect("kill the scratch daemon");
    scratch.child.wait().expect("reap the scratch daemon");
    closed
        .recv_timeout(REPLY)
        .expect("a close event once the daemon is gone");
    assert!(
        closed.recv_timeout(QUIET).is_err(),
        "exactly one close event"
    );
    assert_eq!(
        send(&daemon, capabilities("late")),
        Err(TRANSPORT_UNAVAILABLE.into())
    );
}

/// A second connect replaces the first: the old threads stay silent and
/// the new connection answers.
#[test]
fn a_reconnect_replaces_the_connection_quietly() {
    let scratch = ScratchDaemon::start("again");
    let daemon = Arc::new(Daemon::default());
    let (first, _, first_closed) = caught();
    connect(&daemon, first, reserve(&daemon), &scratch.socket).expect("first connect");
    wait_until_the_reader_is_parked(&daemon);
    let (second, lines, second_closed) = caught();
    connect(&daemon, second, reserve(&daemon), &scratch.socket).expect("second connect");

    send(&daemon, capabilities("t38-again")).expect("send");
    let line = lines
        .recv_timeout(REPLY)
        .expect("a reply on the new connection");
    assert!(line.contains(r#""id":"t38-again""#), "{line}");
    assert!(
        first_closed.recv_timeout(QUIET).is_err(),
        "the replaced one is silent"
    );
    assert!(second_closed.try_recv().is_err());
}

/// A disconnect while a connect is still opening (a busy pipe can hold it
/// for seconds) wins: the open's stream is never installed.
#[test]
fn a_disconnect_during_a_slow_open_leaves_nothing_connected() {
    let scratch = ScratchDaemon::start("stop");
    let daemon = Arc::new(Daemon::default());
    let (open, started, go) = held_open(scratch.socket.clone());
    let (sink, lines, closed) = caught();
    let generation = reserve(&daemon);
    let connecting = std::thread::spawn({
        let daemon = Arc::clone(&daemon);
        move || connect_with(&daemon, sink, generation, open)
    });
    started.recv_timeout(REPLY).expect("the open started");

    close_connection(&daemon);
    go.send(()).unwrap();
    let connected = connecting.join().expect("connect thread");

    assert!(connected.is_err(), "a stopped connect reports so");
    assert_eq!(
        send(&daemon, capabilities("after-stop")),
        Err(TRANSPORT_UNAVAILABLE.into())
    );
    assert!(lines.recv_timeout(QUIET).is_err());
    assert!(closed.try_recv().is_err());
}

/// Of two connects, the one asked for last wins, even when the first one's
/// open finishes after it.
#[test]
fn a_slow_open_never_replaces_a_later_connect() {
    let scratch = ScratchDaemon::start("late");
    let daemon = Arc::new(Daemon::default());
    let (open, started, go) = held_open(scratch.socket.clone());
    let (slow, slow_lines, slow_closed) = caught();
    let generation = reserve(&daemon);
    let connecting = std::thread::spawn({
        let daemon = Arc::clone(&daemon);
        move || connect_with(&daemon, slow, generation, open)
    });
    started.recv_timeout(REPLY).expect("the slow open started");

    let (later, lines, later_closed) = caught();
    connect(&daemon, later, reserve(&daemon), &scratch.socket).expect("the later connect");
    go.send(()).unwrap();
    let slow_connected = connecting.join().expect("connect thread");
    assert!(slow_connected.is_err(), "the superseded connect reports so");

    send(&daemon, capabilities("t38-later")).expect("send");
    let line = lines
        .recv_timeout(REPLY)
        .expect("the later connection answers");
    assert!(line.contains(r#""id":"t38-later""#), "{line}");
    assert!(slow_lines.recv_timeout(QUIET).is_err());
    assert!(slow_closed.try_recv().is_err());
    assert!(later_closed.try_recv().is_err());
}

/// Codex round 2: `daemon_connect` is async, so an older connect can be
/// scheduled after a later disconnect or reservation. It holds an old
/// generation then, and gives up before it ever opens.
#[test]
fn a_connect_scheduled_after_a_later_request_never_opens() {
    let scratch = ScratchDaemon::start("queued");
    let daemon = Arc::new(Daemon::default());
    let never = || -> std::io::Result<Stream> { panic!("a superseded connect opened") };

    let stopped = reserve(&daemon);
    close_connection(&daemon);
    let (sink, _, _) = caught();
    let connected = connect_with(&daemon, sink, stopped, never);
    assert_eq!(
        connected,
        Err(CONNECT_SUPERSEDED.into()),
        "after a disconnect"
    );

    let older = reserve(&daemon);
    let later = reserve(&daemon);
    let (sink, _, _) = caught();
    let connected = connect_with(&daemon, sink, older, never);
    assert_eq!(
        connected,
        Err(CONNECT_SUPERSEDED.into()),
        "after a later reservation"
    );

    let (sink, lines, _) = caught();
    connect(&daemon, sink, later, &scratch.socket).expect("the later connect");
    send(&daemon, capabilities("t38-queued")).expect("send");
    let line = lines
        .recv_timeout(REPLY)
        .expect("the later connect answers");
    assert!(line.contains(r#""id":"t38-queued""#), "{line}");
}

/// Task 100: with no daemon on the address the open fails at once with the
/// OS's "file not found", which the app only ever showed as an attempt
/// count. The host names the case and the address, so the app can say
/// what is wrong and what to run.
#[test]
fn no_daemon_on_the_address_is_named_with_the_address() {
    let name = format!("tqd-none-{}", std::process::id());
    let socket = if cfg!(windows) {
        name
    } else {
        std::env::temp_dir()
            .join(format!("{name}.sock"))
            .to_string_lossy()
            .into_owned()
    };
    let (sink, _lines, _closed) = caught();
    let daemon = Arc::new(Daemon::default());
    let generation = reserve(&daemon);
    let err = connect(&daemon, sink, generation, &socket).unwrap_err();
    assert_eq!(err, format!("daemon_not_running: {socket}"));
    assert!(daemon.live.lock().unwrap().is_none());
}
