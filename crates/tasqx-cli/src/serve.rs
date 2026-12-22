//! The serving surfaces: `tasqx daemon`, `watch`'s subscribe-and-repaint
//! loop, the `api` stdio one-shot, and the MCP stdio server with its panic
//! containment. Everything here owns stdout as a self-framed protocol or
//! never returns; the emit seam it writes through is `output`, and the Exit
//! terminal is in `entry`.

mod ambient_socket;
mod api;
mod board;
mod daemon_process;
mod mcp;
mod mcp_instructions;
mod mcp_stdio;
mod watch;
mod watch_connection;
#[cfg(test)]
mod watch_feed_tests;
mod watch_run;

pub(crate) use api::run_api;
pub(crate) use board::run_board;
pub(crate) use daemon_process::run_daemon;
pub(crate) use mcp::run_mcp;
pub(crate) use mcp_instructions::mcp_instructions;
#[cfg(test)]
pub(crate) use mcp_stdio::{mcp_stdio_loop, MCP_MAX_LINE_BYTES};
pub(crate) use mcp_stdio::{read_capped_line, StdinLine};
pub(crate) use watch::terminal::{Leave, Terminal};
pub(crate) use watch_run::run_watch;
#[cfg(test)]
pub(crate) use watch_run::watch_stream_line;
