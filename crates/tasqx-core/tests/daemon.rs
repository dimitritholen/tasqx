//! Daemon transport integration tests (DESIGN.md §2, §6a).
//!
//! Each test starts a real daemon on a temporary socket in a background thread
//! and drives it with the real `daemon::Conn` client — exercising the actual
//! newline-delimited envelope transport, not a mock. Event-wait paths use a
//! reader thread + `recv_timeout` so a regression fails fast instead of hanging.
//!
//! Each module in `daemon/` holds one subject; `support` holds the rig that
//! starts a daemon and waits on it.

use tasqx_scratch as _;

#[path = "daemon/attribution.rs"]
mod attribution;
#[path = "daemon/idle_shutdown.rs"]
mod idle_shutdown;
#[path = "daemon/idle_telemetry.rs"]
mod idle_telemetry;
#[path = "daemon/push.rs"]
mod push;
#[path = "daemon/records.rs"]
mod records;
#[path = "daemon/reminders.rs"]
mod reminders;
#[path = "daemon/support.rs"]
mod support;
#[path = "daemon/transport.rs"]
mod transport;
