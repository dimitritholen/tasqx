//! The board listener (#637, #638): its security boundary first, then the read
//! path, the live stream and the writes a drag sends.
//!
//! Each test binds a real [`Board`](tasqx_core::board::Board) on an ephemeral
//! loopback port in front of a real daemon on a temporary socket, and speaks raw
//! HTTP to it — the same bytes a browser, or an attacker's page, would send.
//! Each module in `board/` holds one subject; `support` holds the rig.

use tasqx_scratch as _;

#[path = "board/drag_writes.rs"]
mod drag_writes;
#[path = "board/panel_writes.rs"]
mod panel_writes;
#[path = "board/reads.rs"]
mod reads;
#[path = "board/rig.rs"]
mod rig;
#[path = "board/security.rs"]
mod security;
#[path = "board/support.rs"]
mod support;
