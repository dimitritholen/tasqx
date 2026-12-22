//! `tasqx work` (D245) against a FAKE agent: a shell script on a temp `PATH`
//! named `claude` or `codex` that records its argv, its `TASQX_WORK_*` env, a
//! copy of the start context and the task as the store holds it mid-session,
//! then exits with a chosen code. The real binaries are never run.
//!
//! Unix only, but for `killed`, `codex_shim` and `npm_shims`: the fake agent is a `#!/bin/sh` script, and
//! the spawn path under test is the same code on every platform. The `.cmd`
//! shim npm installs on Windows is not, and is tested there.

#[path = "../common/mod.rs"]
mod common;

#[cfg(unix)]
mod cleanup;
#[cfg(unix)]
mod codex_done;
#[cfg(unix)]
mod codex_hook;
#[cfg(windows)]
mod codex_shim;
mod killed;
#[cfg(unix)]
mod launch;
#[cfg(windows)]
mod npm_shims;
#[cfg(unix)]
mod session_hook;
#[cfg(unix)]
mod support;
