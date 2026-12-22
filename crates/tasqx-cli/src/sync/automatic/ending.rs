//! How an automatic sync ends before it is done: with the daemon that started
//! it, or for a person who waits for its lock.
//!
//! It ends whole, with its connector: the job object on Windows and the parent
//! death signal on Linux take that along (D337), and where nothing does, on
//! macOS, the process group does. What it leaves is what a killed `tasqx sync`
//! leaves: everything merged stays, and the next one goes on.

use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

use crate::sync::lock::somebody_waits;
use crate::sync::run_loop::sweep;

/// What a person who waits gives it to finish. It is under half of the five
/// seconds that they wait themselves.
const GRACE: Duration = Duration::from_secs(2);

const LOOK: Duration = Duration::from_millis(100);

/// The exit code of one that gave way, where there is one (`EX_TEMPFAIL`).
pub(super) const GAVE_WAY: i32 = 75;

/// End when stdin does. The daemon holds its other end, and no process that is
/// gone holds anything, however it went.
pub(super) fn with_the_daemon() {
    std::thread::spawn(|| {
        let mut rest = [0; 64];
        while std::io::stdin().read(&mut rest).is_ok_and(|n| n > 0) {}
        now();
    });
}

/// End when somebody waits for one of the locks these belong to.
pub(in crate::sync) fn for_a_person(turns: Vec<PathBuf>) {
    std::thread::spawn(move || {
        while !turns.iter().any(|turn| somebody_waits(turn)) {
            std::thread::sleep(LOOK);
        }
        std::thread::sleep(GRACE);
        now();
    });
}

fn now() -> ! {
    sweep(std::process::id());
    #[cfg(unix)]
    // SAFETY: both calls take and give numbers only. The group is ended only
    // when this process leads it, so it is one that the keeper made for it.
    unsafe {
        if libc::getpgrp() == libc::getpid() {
            libc::kill(0, libc::SIGKILL);
        }
    }
    std::process::exit(GAVE_WAY)
}
