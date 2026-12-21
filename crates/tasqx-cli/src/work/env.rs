//! What a launch tells the agent it starts, read back inside its session.

/// The `TASQX_WORK_*` variables `launch` hands the agent it starts, read once
/// by whichever entry point runs inside that agent's session.
pub(super) struct WorkEnv {
    pub(super) task: bool,
    pub(super) task_uuid: Option<String>,
    pub(super) session: Option<String>,
    pub(super) sessions: Option<std::ffi::OsString>,
    pub(super) cwd: Option<std::ffi::OsString>,
    pub(super) since: Option<String>,
}

impl WorkEnv {
    pub(super) fn from_env() -> Self {
        WorkEnv {
            task: std::env::var_os("TASQX_WORK_TASK").is_some(),
            task_uuid: std::env::var("TASQX_WORK_TASK_UUID").ok(),
            session: std::env::var("TASQX_WORK_SESSION").ok(),
            sessions: std::env::var_os("TASQX_WORK_SESSIONS"),
            cwd: std::env::var_os("TASQX_WORK_CWD"),
            since: std::env::var("TASQX_WORK_SINCE").ok(),
        }
    }
}
