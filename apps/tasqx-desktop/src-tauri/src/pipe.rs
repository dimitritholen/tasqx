//! The client end of the daemon's named pipe, opened for overlapped I/O.
//!
//! Task 38: a pipe handle opened the ordinary way is synchronous, and Windows
//! serialises every read and write on a synchronous file object, clones
//! included. The reader thread parks in `ReadFile` before anything is sent
//! (the daemon sends no greeting), so the first `WriteFile` waited for that
//! read, which waited for a reply to a frame that was never sent. On an
//! overlapped handle each operation carries its own `OVERLAPPED` and event,
//! and a read and a write proceed side by side.
//!
//! Each operation still blocks its caller: it is started, then waited for with
//! `GetOverlappedResult`, so `Read` and `Write` keep their ordinary meaning.

use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsHandle, AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_HANDLE_EOF, ERROR_IO_PENDING, ERROR_MORE_DATA, ERROR_PIPE_BUSY,
    ERROR_PIPE_NOT_CONNECTED, HANDLE,
};
use windows_sys::Win32::Storage::FileSystem::{ReadFile, WriteFile, FILE_FLAG_OVERLAPPED};
use windows_sys::Win32::System::Pipes::WaitNamedPipeW;
use windows_sys::Win32::System::Threading::CreateEventW;
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

/// How long `open` waits for a free pipe instance. The daemon creates the next
/// instance only after it accepts the previous client, so a connect that
/// lands in that gap sees `ERROR_PIPE_BUSY` (231). A missing daemon still
/// fails at once with "file not found".
const BUSY_BUDGET: Duration = Duration::from_secs(5);

struct Shared {
    file: std::fs::File,
    /// Set by `shutdown`; an operation started after it fails at once.
    closed: AtomicBool,
    /// Reads that went pending in the kernel. The tests wait on it to know
    /// the reader is parked before they send.
    parked_reads: AtomicU64,
}

/// One handle to the pipe. `try_clone` shares the handle and gives the clone
/// its own completion event, so a reader and a writer never share one.
pub struct Pipe {
    shared: Arc<Shared>,
    event: OwnedHandle,
}

fn new_event() -> io::Result<OwnedHandle> {
    // Manual reset, as `GetOverlappedResult` expects; ReadFile and WriteFile
    // reset it when they start.
    let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
    if event.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(event) })
}

fn closed_error() -> io::Error {
    io::Error::new(io::ErrorKind::NotConnected, "connection closed")
}

impl Pipe {
    /// Open `path` (a full `\\.\pipe\...` name) for overlapped read and write,
    /// waiting out a busy pipe for up to `BUSY_BUDGET`.
    pub fn open(path: &str) -> io::Result<Pipe> {
        Pipe::open_within(path, BUSY_BUDGET)
    }

    fn open_within(path: &str, budget: Duration) -> io::Result<Pipe> {
        let deadline = Instant::now() + budget;
        let wide: Vec<u16> = OsStr::new(path).encode_wide().chain([0]).collect();
        let file = loop {
            match std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(FILE_FLAG_OVERLAPPED)
                .open(path)
            {
                Ok(file) => break file,
                Err(err) if err.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return Err(err);
                    }
                    let ms = u32::try_from(left.as_millis()).unwrap_or(u32::MAX).max(1);
                    // Returns once an instance is free. A failed wait (the
                    // budget ran out, the pipe went away) is the answer: only
                    // a successful one sends us round to open again.
                    if unsafe { WaitNamedPipeW(wide.as_ptr(), ms) } == 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                Err(err) => return Err(err),
            }
        };
        Ok(Pipe {
            shared: Arc::new(Shared {
                file,
                closed: AtomicBool::new(false),
                parked_reads: AtomicU64::new(0),
            }),
            event: new_event()?,
        })
    }

    pub fn try_clone(&self) -> io::Result<Pipe> {
        Ok(Pipe {
            shared: Arc::clone(&self.shared),
            event: new_event()?,
        })
    }

    /// Fail every operation in flight on this pipe, on any clone and thread,
    /// and every one started after. The handle itself closes when the last
    /// clone drops.
    pub fn shutdown(&self) {
        self.shared.closed.store(true, Ordering::SeqCst);
        unsafe { CancelIoEx(self.handle(), std::ptr::null()) };
    }

    /// How many reads on this pipe have gone pending in the kernel, which is
    /// the state a reader parked before the daemon speaks is in.
    #[cfg(test)]
    pub fn parked_reads(&self) -> u64 {
        self.shared.parked_reads.load(Ordering::SeqCst)
    }

    fn handle(&self) -> HANDLE {
        self.shared.file.as_raw_handle()
    }

    /// Start one operation with `start`, then wait for it. Answers the byte
    /// count, `Ok(0)` once the daemon has closed its end.
    ///
    /// The kernel writes the `OVERLAPPED`'s status fields until the operation
    /// completes, so after the start it is reached only through the one raw
    /// pointer handed to `start`, never through a reference. It and the buffer
    /// `start` borrowed stay where they are until `GetOverlappedResult`, which
    /// waits, has seen the completion; a cancelled operation completes too.
    fn overlapped(
        &self,
        read: bool,
        start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> windows_sys::core::BOOL,
    ) -> io::Result<usize> {
        if self.shared.closed.load(Ordering::SeqCst) {
            return Err(closed_error());
        }
        // SAFETY: all-zero is a valid OVERLAPPED; offsets are ignored on pipes.
        let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
        ov.hEvent = self.event.as_raw_handle();
        let ov: *mut OVERLAPPED = &raw mut ov;
        let handle = self.handle();
        if start(handle, ov) == 0 {
            let err = io::Error::last_os_error();
            // A message longer than the buffer completes at once, as
            // MORE_DATA; the wait below answers how much did fit.
            let started = [ERROR_IO_PENDING, ERROR_MORE_DATA].map(|code| Some(code as i32));
            if !started.contains(&err.raw_os_error()) {
                return eof_or(err, 0);
            }
            if read && err.raw_os_error() == Some(ERROR_IO_PENDING as i32) {
                self.shared.parked_reads.fetch_add(1, Ordering::SeqCst);
            }
            // `shutdown` may have run between the check above and the start:
            // its cancel found nothing in flight, so cancel this one here.
            if self.shared.closed.load(Ordering::SeqCst) {
                unsafe { CancelIoEx(handle, ov) };
            }
        }
        let mut done = 0u32;
        // SAFETY: `ov` points at the local above, which outlives this wait,
        // and the wait returns only once the operation has completed.
        if unsafe { GetOverlappedResult(handle, ov, &mut done, 1) } == 0 {
            return eof_or(io::Error::last_os_error(), done as usize);
        }
        Ok(done as usize)
    }
}

/// The daemon closing its end reads as end of file; a message longer than the
/// buffer is the bytes that did fit. Anything else is an error.
fn eof_or(err: io::Error, done: usize) -> io::Result<usize> {
    match err.raw_os_error().map(|code| code as u32) {
        Some(ERROR_BROKEN_PIPE | ERROR_HANDLE_EOF | ERROR_PIPE_NOT_CONNECTED) => Ok(0),
        Some(ERROR_MORE_DATA) => Ok(done),
        _ => Err(err),
    }
}

fn len(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl AsHandle for Pipe {
    fn as_handle(&self) -> BorrowedHandle<'_> {
        self.shared.file.as_handle()
    }
}

impl io::Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let (ptr, n) = (buf.as_mut_ptr(), len(buf.len()));
        self.overlapped(true, |h, ov| unsafe {
            ReadFile(h, ptr, n, std::ptr::null_mut(), ov)
        })
    }
}

impl io::Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let (ptr, n) = (buf.as_ptr(), len(buf.len()));
        match self.overlapped(false, |h, ov| unsafe {
            WriteFile(h, ptr, n, std::ptr::null_mut(), ov)
        }) {
            // A write that "reached end of file" went nowhere: the daemon is gone.
            Ok(0) if n > 0 => Err(io::Error::from(io::ErrorKind::BrokenPipe)),
            other => other,
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Foundation::{ERROR_SEM_TIMEOUT, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
    use windows_sys::Win32::System::Pipes::CreateNamedPipeW;

    /// A pipe whose only instance a client holds stays busy, so the open waits
    /// for its budget and then answers the wait's own error, the timeout,
    /// instead of retrying the open until the deadline.
    #[test]
    fn a_pipe_busy_past_the_budget_answers_the_wait_timeout() {
        let path = format!(r"\\.\pipe\tasqx-desktop-busy-{}", std::process::id());
        let wide: Vec<u16> = OsStr::new(&path).encode_wide().chain([0]).collect();
        let server = unsafe {
            CreateNamedPipeW(
                wide.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                0,
                1,
                4096,
                4096,
                0,
                std::ptr::null(),
            )
        };
        assert_ne!(
            server,
            INVALID_HANDLE_VALUE,
            "{}",
            io::Error::last_os_error()
        );
        let _server = unsafe { OwnedHandle::from_raw_handle(server) };
        let _holder = Pipe::open(&path).expect("the first client takes the instance");

        let began = Instant::now();
        let busy = Pipe::open_within(&path, Duration::from_millis(200));
        let err = busy.err().expect("the busy open fails");
        assert_eq!(err.raw_os_error(), Some(ERROR_SEM_TIMEOUT as i32), "{err}");
        assert!(
            began.elapsed() < Duration::from_secs(5),
            "{:?}",
            began.elapsed()
        );
    }
}
