//! The processes of a run: the tests, and whatever they start and forget.
//!
//! A daemon that a test leaves running keeps its store open, and Windows then
//! refuses to remove the folder. So nothing of a run outlives it.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(crate) use linux::Family;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::Family;

#[cfg(not(any(windows, target_os = "linux")))]
mod other {
    use std::process::Command;

    /// Neither a job object nor a child subreaper exists here. A process that
    /// outlives the tests does not keep its folder from being removed either.
    pub(crate) struct Family;

    impl Family {
        pub(crate) fn new() -> Family {
            Family
        }

        pub(crate) fn run(&self, tests: &mut Command) -> std::io::Result<i32> {
            let status = tests.status()?;
            let signal = std::os::unix::process::ExitStatusExt::signal(&status);
            Ok(status.code().or(signal.map(|s| 128 + s)).unwrap_or(1))
        }

        pub(crate) fn stop_the_rest(self) -> Vec<String> {
            Vec::new()
        }
    }
}
#[cfg(not(any(windows, target_os = "linux")))]
pub(crate) use other::Family;
