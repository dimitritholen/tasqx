//! Idle shutdown (§12-D5): what ends a daemon, and what holds it open.

use crate::support::{
    ok, serve_result, spawn_daemon, start_daemon_observing_result, unique_target, Collecting,
    SLOW_NOT_BROKEN,
};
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

/// Connects a client that says nothing, on the daemon's own thread, at a line it
/// logs. A client connected from the test thread had to win a race for that
/// moment.
///
/// It has to be the first client there. On Windows a connect waits while another
/// one is not accepted yet, and here it would wait on the only thread that
/// accepts: the daemon then never answers anybody. So these tests start it with
/// `spawn_daemon`, which sends no client of its own (#247).
struct ConnectsOn {
    /// What the line it connects at starts with.
    line: &'static str,
    sock: String,
    conn: Mutex<Option<daemon::Conn>>,
}

impl ConnectsOn {
    fn new(line: &'static str, sock: &str) -> Arc<Self> {
        Arc::new(Self {
            line,
            sock: sock.to_string(),
            conn: Mutex::new(None),
        })
    }

    /// The client, once the daemon has logged the line.
    fn client(&self) -> daemon::Conn {
        let deadline = std::time::Instant::now() + SLOW_NOT_BROKEN;
        while std::time::Instant::now() < deadline {
            if let Some(conn) = self.conn.lock().unwrap().take() {
                return conn;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("no client connected at {:?}", self.line);
    }
}

impl Logger for ConnectsOn {
    fn log(&self, _component: &str, message: &str) {
        if message.starts_with(self.line) {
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
    let early = ConnectsOn::new("listening on", &sock);
    let (shutdown, result_rx, server) = spawn_daemon(
        &db,
        &sock,
        daemon::DaemonOptions {
            idle_timeout: Some(Duration::from_millis(400)),
            retired_marker: None,
            logger: early.clone(),
            ..Default::default()
        },
    );

    let mut conn = early.client();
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

/// A client can connect after the daemon looked for one and before its socket is
/// gone. It is told that the daemon leaves, and that its request did not run: a
/// connection that only closes leaves it guessing.
#[test]
fn a_client_that_connects_while_an_idle_daemon_leaves_is_refused_in_words() {
    let (db, sock) = unique_target();
    let late = ConnectsOn::new("no clients and no work", &sock);
    let (_shutdown, result_rx, server) = spawn_daemon(
        &db,
        &sock,
        daemon::DaemonOptions {
            idle_timeout: Some(Duration::from_millis(400)),
            retired_marker: None,
            logger: late.clone(),
            ..Default::default()
        },
    );
    let mut conn = late.client();
    let refused = conn
        .request("task.add", &json!({ "title": "late" }))
        .expect_err("the daemon has decided to leave");
    assert_eq!(
        refused.kind(),
        std::io::ErrorKind::ConnectionRefused,
        "{refused}"
    );
    assert!(refused.to_string().contains("shutting down"), "{refused}");
    serve_result(&result_rx, Duration::from_secs(20))
        .expect("the daemon has left")
        .expect("idle shutdown is an ordinary stop");
    server.join().expect("server thread");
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
