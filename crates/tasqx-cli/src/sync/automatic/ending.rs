//! How an automatic sync ends before it is done: with the daemon that started
//! it, for a person who waits for its lock, or because it was turned off.
//!
//! It ends whole, with its connector: the job object on Windows and the parent
//! death signal on Linux take that along (D337), and where nothing does, on
//! macOS, the process group does. What it leaves is what a killed `tasqx sync`
//! leaves: everything merged stays, and the next one goes on. A merge or a push
//! that has begun is finished first ([`Gate`]): cut off there, a sync could
//! leave the lock of the folder behind, or a new number that nobody was told.

use std::io::Read;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::gate::Gate;
use crate::sync::run_loop::sweep;

/// What a merge or a push that has begun gets when the daemon is gone. The
/// daemon that stops waits three seconds for this process.
const GRACE: Duration = Duration::from_secs(2);

const LOOK: Duration = Duration::from_millis(100);

/// The exit code of one that gave way, where there is one (`EX_TEMPFAIL`).
pub(super) const GAVE_WAY: i32 = 75;

/// End when stdin does. The daemon holds its other end, and no process that is
/// gone holds anything, however it went.
pub(super) fn with_the_daemon(gate: Arc<Gate>) {
    std::thread::spawn(move || {
        let mut rest = [0; 64];
        while std::io::stdin().read(&mut rest).is_ok_and(|n| n > 0) {}
        let began = Instant::now();
        let mut free = gate.if_free();
        while free.is_none() && began.elapsed() < GRACE {
            std::thread::sleep(LOOK / 5);
            free = gate.if_free();
        }
        now();
    });
}

/// End when the gate closes.
pub(super) fn with_the_gate(gate: Arc<Gate>) {
    std::thread::spawn(move || loop {
        if gate.is_closed() {
            let Some(_free) = gate.when_free() else {
                return;
            };
            now();
        }
        std::thread::sleep(LOOK);
    });
}

fn now() -> ! {
    sweep(std::process::id());
    #[cfg(unix)]
    end_the_group();
    std::process::exit(GAVE_WAY)
}

/// End the connector, by the group that this process leads. It first goes to the
/// group of the daemon, to live on and say that it gave way: the daemon takes a
/// sync that a signal ended for a failure. Without a daemon nobody asks.
#[cfg(unix)]
fn end_the_group() {
    // SAFETY: all of them take and give numbers only. The group is ended only
    // when this process leads it, so it is one that the keeper made for it, and
    // its number stays its own as long as this process is there.
    unsafe {
        let own = libc::getpid();
        if libc::getpgrp() == own {
            libc::setpgid(0, libc::getpgid(libc::getppid()));
            libc::kill(-own, libc::SIGKILL);
        }
    }
}
