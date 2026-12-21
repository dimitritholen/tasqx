//! Idle shutdown (§12-D5): what ends a daemon, and what holds it open.

use crate::support::{ok, serve_result, start_daemon_observing_result, unique_target, Collecting};
use serde_json::json;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use tasqx_core::daemon;
use tasqx_core::log::Logger;

/// D5 end to end: a configured daemon with nobody connected leaves on its own,
/// and it leaves through the ordinary shutdown return rather than by dying.
///
/// The timeout here is 400 ms because the option is a `Duration`, not the
/// setting's minutes — the CLI does the minutes conversion, which is what keeps
/// this assertable in under a second instead of over fifteen.
#[test]
fn a_configured_daemon_with_no_clients_and_no_work_exits_on_its_own() {
    let (db, sock) = unique_target();
    let (shutdown, result_rx, server) = start_daemon_observing_result(
        &db,
        &sock,
        daemon::DaemonOptions {
            idle_timeout: Some(Duration::from_millis(400)),
            retired_marker: None,
            ..Default::default()
        },
    );

    let outcome = serve_result(&result_rx, Duration::from_secs(20));
    // Flagged only after the wait, exactly as `fatal_message` does it: setting
    // it first would let a daemon that ignored its idle timeout return anyway
    // and the test would read that as a pass.
    shutdown.store(true, Ordering::Relaxed);
    server.join().expect("server thread");
    let outcome = outcome.expect("an idle daemon must return from serve, not sit there");
    outcome.expect("idle shutdown is an ordinary stop, not a failure");
    assert!(
        daemon::try_connect(&sock).is_none(),
        "the socket must be gone once the daemon has left"
    );
    let _ = std::fs::remove_file(&db);
}

/// The other half, and the one that protects everybody who never configured
/// this: with no `idle_timeout`, a daemon nobody talks to stays.
///
/// A negative test with a deadline, so it is honest about what it proves — 2 s
/// of silence against a feature whose only "on" state in this suite fires in
/// 400 ms. A default that leaked D5's 15 minutes in would not fail here; a
/// default that leaked *any* timeout short enough to observe would.
#[test]
fn a_daemon_without_the_setting_stays_up_through_the_same_silence() {
    let (db, sock) = unique_target();
    let (shutdown, result_rx, server) =
        start_daemon_observing_result(&db, &sock, daemon::DaemonOptions::default());

    assert!(
        serve_result(&result_rx, Duration::from_secs(2)).is_none(),
        "an unconfigured daemon must not exit by itself"
    );
    assert!(
        daemon::try_connect(&sock).is_some(),
        "and must still be serving"
    );

    shutdown.store(true, Ordering::Relaxed);
    let stopped = serve_result(&result_rx, Duration::from_secs(20));
    server.join().expect("server thread");
    stopped
        .expect("Ctrl-C must still stop it")
        .expect("a flagged shutdown is a clean stop");
    let _ = std::fs::remove_file(&db);
}

/// Connects a client that says nothing, on the daemon's own thread, between its
/// bind and the start of its idle clock. A client connected from the test
/// thread had to win a race against the idle timeout.
struct ConnectsOnceBound {
    sock: String,
    conn: Mutex<Option<daemon::Conn>>,
}

impl Logger for ConnectsOnceBound {
    fn log(&self, _component: &str, message: &str) {
        if message.starts_with("listening on") {
            *self.conn.lock().unwrap() = daemon::try_connect(&self.sock);
        }
    }
}

/// The clock is the SERVER's, not the connection's: a client that connects and
/// says nothing for many times the idle timeout keeps the daemon alive, and the
/// countdown only starts when it goes away.
///
/// This is the distinction `CLIENT_IDLE_TIMEOUT` (15 min, per connection) and
/// D5's timeout would collapse into each other if the idle check consulted
/// anything but the admitted-client count.
#[test]
fn a_connected_client_holds_the_daemon_open_and_leaving_starts_the_countdown() {
    let (db, sock) = unique_target();
    let early = Arc::new(ConnectsOnceBound {
        sock: sock.clone(),
        conn: Mutex::new(None),
    });
    let (shutdown, result_rx, server) = start_daemon_observing_result(
        &db,
        &sock,
        daemon::DaemonOptions {
            idle_timeout: Some(Duration::from_millis(400)),
            retired_marker: None,
            logger: early.clone(),
            ..Default::default()
        },
    );

    let mut conn = early.conn.lock().unwrap().take().expect("connected");
    assert!(
        serve_result(&result_rx, Duration::from_millis(1500)).is_none(),
        "a connected client — even a silent one — is a reason to stay"
    );
    // A daemon that decided to leave waits for open connections before `serve`
    // returns, but it refuses what they ask.
    conn.request("core.capabilities", &json!({}))
        .expect("the daemon is still serving, not winding down");

    drop(conn);
    let outcome = serve_result(&result_rx, Duration::from_secs(20));
    shutdown.store(true, Ordering::Relaxed);
    server.join().expect("server thread");
    outcome
        .expect("the countdown must start when the last client leaves")
        .expect("idle shutdown is an ordinary stop");
    let _ = std::fs::remove_file(&db);
}

/// A reminder about to ripen is work, and the accept loop can only know that if
/// the scheduler's soonest instant actually reaches it.
///
/// The whole path is here — `reminder_loop` republishing `peek_at()` after each
/// tick, and `server_busy` reading it — because none of it is observable from a
/// unit test: the mirror could be left unwritten and every predicate test would
/// still pass while a live daemon walked out one second before a delivery.
///
/// **The two outcomes differ in what happens, not in when.** The reminder leads
/// by 3 s against a 2 s idle timeout, and both numbers are constrained — from
/// opposite ends. The lead must EXCEED the timeout, or a daemon that cannot see
/// the reminder is still there when it ripens and delivers it anyway, which is
/// what the 1.8 s lead below got wrong. And the lead must stay under TWICE the
/// timeout, because the horizon `server_busy` judges against is the timeout
/// itself: the reminder only enters that horizon `lead - timeout` after the
/// client leaves, while the idle clock expires `timeout` after the same instant.
/// At 3 s against 2 s each margin is a full second. At 4 s against 2 s — which
/// this briefly was — the second margin is exactly zero.
///
/// So a daemon that honours the horizon has its idle clock reset a second before
/// it would have fired, stays, delivers at ~3 s and leaves ~2 s after that. One
/// that cannot see the reminder returns at ~2 s, a second before it was due, and
/// then nothing delivers it, ever. The assertion is an order between two
/// observable events — the delivery, and `serve`'s return — not a stopwatch
/// reading.
///
/// **The daemon may not start its idle clock until it has seen the reminder**,
/// which is what the second, already-due reminder is for. It is added alongside
/// the first and waited for WHILE THE WRITER IS STILL CONNECTED — where a client
/// is itself a reason to stay, so the wait cannot be raced and costs nothing.
/// Its delivery can only come from a tick that rebuilt the heap from a store
/// already holding both, and every tick republishes `peek_at()` for the accept
/// loop on its way out. Only then does the client leave.
///
/// #398, in two parts. The first cut led by 1.8 s against the same 2 s, which
/// makes BOTH daemons deliver the reminder (the reminder loop fires
/// independently of the idle decision) and leaves "was it still here at 3 s" as
/// the only difference — a 3 s window against a ~3.8 s departure. The comment
/// here claimed slowness could only cost a missed defect, never a red run. That
/// was wrong in the one direction that matters: `at` is an ABSOLUTE instant
/// fixed BEFORE the `task.add` round trip while the window starts AFTER it, so
/// every millisecond that round trip loses under load comes straight off the
/// 800 ms margin. One second of injected delay reddens it with the daemon
/// untouched.
///
/// Lengthening the lead alone did not finish the job, and two stress runs said
/// so — 25 runs of this binary beside a full `cargo test` and one busy core
/// each, twice over. The first reddened here with the daemon's own stderr
/// showing it had left at its 2 s deadline: the reminder loop had not ticked
/// yet, so the mirror the accept loop reads was still empty when the idle clock
/// ran out — a window that opens at the `task.add` and has nothing to do with
/// how far out the reminder is. Hence the barrier, which closes that window by
/// construction instead of by making the numbers bigger. The second reddened the
/// same line for the opposite reason: the lead had been pushed to 4 s, exactly
/// twice the timeout, so the reminder entered the horizon at the same instant
/// the idle clock expired and which loop looked first decided the run.
///
/// Slowness costs a missed defect here — a round trip slow enough to drag the
/// ripening back before the wrong daemon's deadline makes the delivery happen
/// either way — but slowness alone cannot redden the run.
///
/// **What no margin can fix, measured rather than assumed.** The daemon judges
/// the horizon on the WALL clock (`reminder_due_within` reads
/// `jiff::Timestamp::now()`) while its idle deadline runs on a monotonic
/// `Instant`. A wall clock that steps BACKWARDS therefore makes a pending
/// reminder look further away than it is while the deadline keeps running, and
/// the daemon leaves for a reason that has nothing to do with the mechanism
/// under test. That is not hypothetical here: sampling both clocks for 60 s
/// under the load this suite runs beside measured four backward steps, the worst
/// 5.4 s — every one of them at least 2 s, half of them over 5 s. A margin that
/// absorbs that is a 6 s timeout and a twenty-second test, and it would still be
/// a bet rather than a guarantee.
///
/// So an early departure is not a verdict by itself. The window samples both
/// clocks, and a departure with a backward excursion in it is a SPOILED
/// observation, retried on a fresh store up to three times. A daemon that has
/// genuinely stopped seeing the reminder fails on the FIRST attempt, because
/// nothing spoiled it — which is exactly what the injected-drift run checks.
///
/// **What the instrument covers, and what it does not.** Two stretches are
/// sampled, and both are reported when the daemon leaves early: the judged
/// WINDOW, from the client's disconnect to the outcome, and the SETUP stretch
/// before it — from where `at` is computed, through the two adds and the barrier
/// wait, up to the instant the window opens. The setup number is recorded and
/// never judged. A step there is invisible to the window and still decides the
/// run, because `at` is absolute: the reminder ends up further out by the size
/// of the step against the daemon's own clock, which can put it beyond twice the
/// timeout and out of reach of the horizon. The pair is what tells a blind
/// instrument from a second mechanism.
///
/// It settles nothing by itself, and it makes no failure less likely — it makes
/// the next one self-diagnosing. The state of the question, to be re-derived
/// from a run rather than trusted here: one failure in 25 runs before the setup
/// stretch was sampled, whose window read -0.000s and could not say why; then
/// none in 75 runs after. So the hypothesis that a step lands in the setup
/// stretch is UNTESTED rather than confirmed — the failure has not fired again,
/// so nothing has read that stretch at the moment it matters. Note also that the
/// sampling adds clock reads inside the barrier loop, so it cannot be claimed
/// perfectly timing-neutral.
#[test]
fn a_reminder_about_to_ripen_holds_the_daemon_past_its_own_deadline() {
    let mut spoiled = Vec::new();
    for _ in 0..3 {
        match observe_a_reminder_holding_the_daemon() {
            Ok(()) => return,
            Err((skew, setup)) => {
                // Half a second is far below the smallest step ever measured
                // here (2 s) and far above anything a healthy clock does, so
                // this separates "the clock moved" from "the daemon stopped
                // honouring the horizon" without straddling either.
                //
                // Judged on the WINDOW alone. `setup` is reported beside it and
                // never tested: it is there to say which stretch moved when this
                // fires, not to widen the excuse.
                assert!(
                    skew <= -0.5,
                    "the daemon returned at its own idle deadline while a reminder it should \
                     have waited for was still pending, so nothing ever delivered it — and the \
                     wall clock held still across the judged window (worst backward excursion \
                     {skew:.3}s; across the earlier stretch, from `at` through the barrier, \
                     {setup:.3}s), which leaves the mechanism this test guards"
                );
                spoiled.push(format!("window {skew:.3}s / setup {setup:.3}s"));
            }
        }
    }
    panic!(
        "three observations running were spoiled by a backward wall-clock step ({}), so this \
         run never got to see the property. The daemon is not implicated: `reminder_due_within` \
         reads the wall clock while the idle deadline runs on a monotonic `Instant`.",
        spoiled.join(", ")
    );
}

/// One observation of the horizon: `Ok(())` when the reminder was delivered
/// before `serve` returned, `Err((window, setup))` when the daemon returned
/// first. Both are the worst BACKWARD wall-clock excursion in seconds, `0.0`
/// meaning the clock ran forward throughout — `window` across the judged stretch
/// after the client leaves, `setup` across the stretch before it. Only `window`
/// is ever judged; see this test's doc comment for why `setup` is carried.
fn observe_a_reminder_holding_the_daemon() -> Result<(), (f64, f64)> {
    let (db, sock) = unique_target();
    let collector: Arc<Collecting> = Arc::new(Collecting::default());
    let (shutdown, result_rx, server) = start_daemon_observing_result(
        &db,
        &sock,
        daemon::DaemonOptions {
            notifier: collector.clone(),
            idle_timeout: Some(Duration::from_secs(2)),
            retired_marker: None,
            ..Default::default()
        },
    );

    // Observation only (#398): the stretch the judged window below cannot see,
    // opened here so it covers `at` itself.
    let (setup_mono, setup_wall) = (std::time::Instant::now(), tasqx_core::clock::now());
    let mut worst_setup: f64 = 0.0;

    {
        let mut writer = daemon::try_connect(&sock).expect("connect writer");
        let at = tasqx_core::clock::now() + jiff::SignedDuration::from_millis(3000);
        let added = writer
            .request(
                "task.add",
                &json!({ "title": "hold the door", "remind": at.to_string() }),
            )
            .expect("add a task with a reminder");
        ok(&added);
        // The barrier: already due, so the scheduler fires it on its first tick
        // after both of these writes.
        let barrier = writer
            .request(
                "task.add",
                &json!({ "title": "already due", "remind": "2020-01-01T00:00:00Z" }),
            )
            .expect("add the barrier reminder");
        ok(&barrier);

        // Waited for here, still connected: a tick has now rebuilt the heap
        // from a store holding both reminders, and republished what it holds.
        let seen = std::time::Instant::now() + Duration::from_secs(30);
        while !collector
            .titles()
            .iter()
            .any(|t| t.as_str() == "already due")
        {
            assert!(
                std::time::Instant::now() < seen,
                "the scheduler never delivered an already-due reminder within 30s"
            );
            let mono = setup_mono.elapsed().as_secs_f64();
            let wall = tasqx_core::clock::now()
                .duration_since(setup_wall)
                .as_secs_f64();
            worst_setup = worst_setup.min(wall - mono);
            thread::sleep(Duration::from_millis(20));
        }
    } // The client leaves; from here the reminder is the only reason to stay.

    // Closes the setup stretch where the judged window opens, so the two
    // together cover everything since `at` — including the case where the
    // barrier had already been delivered when the loop above first looked and
    // its body never ran.
    {
        let mono = setup_mono.elapsed().as_secs_f64();
        let wall = tasqx_core::clock::now()
            .duration_since(setup_wall)
            .as_secs_f64();
        worst_setup = worst_setup.min(wall - mono);
    }

    // Whichever comes first decides, and one of them always comes: a daemon that
    // honours the horizon delivers, one that does not returns at its own
    // deadline a second before the reminder was due and delivers nothing ever.
    // Both clocks are sampled across the window, because on this machine a
    // backward wall-clock step is its own explanation for an early return.
    let (mono_start, wall_start) = (std::time::Instant::now(), tasqx_core::clock::now());
    let mut worst_skew: f64 = 0.0;
    let deadline = mono_start + Duration::from_secs(30);
    let left_early = loop {
        let mono = mono_start.elapsed().as_secs_f64();
        let wall = tasqx_core::clock::now()
            .duration_since(wall_start)
            .as_secs_f64();
        worst_skew = worst_skew.min(wall - mono);
        // By NAME. The barrier is already in the collector, so "something was
        // delivered" is satisfied the instant the client lets go, and this
        // would break out having proved nothing.
        if collector
            .titles()
            .iter()
            .any(|t| t.as_str() == "hold the door")
        {
            break None;
        }
        if let Some(returned) = serve_result(&result_rx, Duration::from_millis(50)) {
            break Some(returned);
        }
        assert!(
            std::time::Instant::now() < deadline,
            "neither the reminder nor the daemon's return arrived within 30s"
        );
    };

    if left_early.is_some() {
        // Already returned, so the join is immediate; the caller decides whether
        // this was the defect or the clock.
        shutdown.store(true, Ordering::Relaxed);
        server.join().expect("server thread");
        let _ = std::fs::remove_file(&db);
        return Err((worst_skew, worst_setup));
    }

    assert_eq!(
        collector.titles(),
        vec!["already due".to_string(), "hold the door".to_string()],
        "the barrier, then the reminder it stayed for — each delivered exactly once"
    );

    let outcome = serve_result(&result_rx, Duration::from_secs(20));
    shutdown.store(true, Ordering::Relaxed);
    server.join().expect("server thread");
    outcome
        .expect("and once the reminder is delivered it may leave")
        .expect("idle shutdown is an ordinary stop");
    let _ = std::fs::remove_file(&db);
    Ok(())
}

/// A TCP port nothing is listening on right now, for the daemon's OTLP receiver
/// to bind. Asking the OS for an ephemeral port and immediately giving it back
/// is the standard trick; the window in which another process could steal it is
/// tiny, and losing it only means the receiver logs a bind failure — which the
/// test below then reports as a failed POST rather than as a silent pass.
fn free_local_port() -> u16 {
    let probe = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .expect("bind an ephemeral probe port");
    probe.local_addr().expect("probe address").port()
}

/// POST one minimal OTLP log export at `port`. Returns whether the receiver
/// answered at all — the tests here care that the request reached the accept
/// loop, not what it parsed to.
fn post_otlp_export(port: u16) -> bool {
    use std::io::{Read, Write};

    let body = json!({
        "resourceLogs": [{ "scopeLogs": [{ "logRecords": [{
            "eventName": "claude_code.api_request",
            "observedTimeUnixNano": "1774339200000000000",
            "attributes": [
                { "key": "input_tokens", "value": { "intValue": "7" } },
                { "key": "session.id", "value": { "stringValue": "idle-clock" } }
            ]
        }] }] }]
    })
    .to_string();
    let request = format!(
        "POST /v1/logs HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let Ok(mut stream) = std::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port)) else {
        return false;
    };
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut response = String::new();
    stream.read_to_string(&mut response).is_ok() && response.starts_with("HTTP/1.1 200")
}

/// `[otlp] enabled` must not quietly cancel `[daemon] idle_timeout`.
///
/// It did. The accept loop asked `server_busy` whether telemetry was in play by
/// passing `otlp_port.is_some()` — a constant for the whole process — so with
/// the receiver on, the idle clock never started and the daemon ran forever
/// after printing "will exit after N minute(s) with no clients and no work" on
/// its own stderr. Every unit test still passed: they all call the predicate
/// with a literal, and none of them can see what the call site feeds it. Only a
/// daemon built with BOTH options can, which is why this test is here and not
/// next to the predicate.
#[test]
fn an_open_but_silent_otlp_receiver_does_not_cancel_the_idle_timeout() {
    let (db, sock) = unique_target();
    let (shutdown, result_rx, server) = start_daemon_observing_result(
        &db,
        &sock,
        daemon::DaemonOptions {
            otlp_port: Some(free_local_port()),
            idle_timeout: Some(Duration::from_millis(400)),
            retired_marker: None,
            ..Default::default()
        },
    );

    let outcome = serve_result(&result_rx, Duration::from_secs(20));
    shutdown.store(true, Ordering::Relaxed);
    server.join().expect("server thread");
    outcome
        .expect(
            "a daemon with the OTLP receiver bound but nobody posting must still \
             honour its idle timeout — an open port is configuration, not work",
        )
        .expect("idle shutdown is an ordinary stop");
    let _ = std::fs::remove_file(&db);
}

/// The other half, and the reason the fix is a clock rather than a deletion:
/// telemetry that actually arrives IS work, and holds the daemon open.
///
/// An OTLP client holds no daemon connection and no subscription, so the accept
/// loop cannot see it any other way; a daemon that left mid-export would drop it
/// with no error at either end. Traffic is generated for well over three times
/// the timeout, so a daemon that ignores it leaves long before the loop ends —
/// and the posts are five times more frequent than the deadline, so it takes a
/// five-fold stall, not a slow machine, to fail this spuriously.
#[test]
fn telemetry_arriving_holds_the_daemon_open_and_silence_then_releases_it() {
    let (db, sock) = unique_target();
    let port = free_local_port();
    let (shutdown, result_rx, server) = start_daemon_observing_result(
        &db,
        &sock,
        daemon::DaemonOptions {
            otlp_port: Some(port),
            idle_timeout: Some(Duration::from_millis(500)),
            retired_marker: None,
            ..Default::default()
        },
    );

    // The idle clock starts with `serve`, not with the receiver: a POST that
    // missed a slow bind let the daemon retire and take the receiver with it
    // (#666). A held client connection is work, so the clock waits for the
    // receiver's first answer; a bind that lost the port race still fails.
    let holding_open = daemon::try_connect(&sock).expect("the daemon accepted a holding client");
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    let mut answered = false;
    while std::time::Instant::now() < deadline {
        if post_otlp_export(port) {
            answered = true;
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    assert!(
        answered,
        "the daemon's OTLP receiver never answered a POST within 30s"
    );
    drop(holding_open);

    for _ in 0..15 {
        assert!(
            post_otlp_export(port),
            "the receiver stopped answering: the daemon left while telemetry \
             was still arriving"
        );
        assert!(
            serve_result(&result_rx, Duration::from_millis(100)).is_none(),
            "a daemon being posted to must not leave: an OTLP export is the one \
             kind of work that holds no connection here"
        );
    }

    // Nothing posts any more. The clock that telemetry kept resetting now runs.
    let outcome = serve_result(&result_rx, Duration::from_secs(20));
    shutdown.store(true, Ordering::Relaxed);
    server.join().expect("server thread");
    outcome
        .expect("once the telemetry stops the daemon must be free to go")
        .expect("idle shutdown is an ordinary stop");
    let _ = std::fs::remove_file(&db);
}
