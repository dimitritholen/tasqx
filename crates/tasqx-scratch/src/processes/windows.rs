use std::io;
use std::process::Command;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JobObjectBasicProcessIdList,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, QueryFullProcessImageNameW, TerminateProcess,
    WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};

/// How long to wait for a process that was told to end, in milliseconds.
const ENDING: u32 = 10_000;

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is this struct's own and closed only here.
        unsafe { CloseHandle(self.0) };
    }
}

/// A job object with this process in it, and so everything it starts. The only
/// handle is this one, so when this process is killed Windows ends them all.
pub(crate) struct Family(Option<Handle>);

impl Family {
    pub(crate) fn new() -> Family {
        let job = own_job();
        if let Err(e) = &job {
            eprintln!("tasqx-scratch: a process the tests leave running stays: {e}");
        }
        Family(job.ok())
    }

    /// Runs the tests and returns their exit code.
    pub(crate) fn run(&self, tests: &mut Command) -> io::Result<i32> {
        Ok(tests.status()?.code().unwrap_or(1))
    }

    /// Ends every process of the run that is still there, and names them.
    pub(crate) fn stop_the_rest(self) -> Vec<String> {
        let Some(job) = &self.0 else {
            return Vec::new();
        };
        let mut stopped = Vec::new();
        // Again until none is new: one may start another before it ends.
        loop {
            let ended: Vec<String> = members(job)
                .into_iter()
                .filter_map(|pid| end(job, pid))
                .collect();
            if ended.is_empty() {
                break;
            }
            stopped.extend(ended);
        }
        // Closing the job would end this process too, before it has removed the
        // folder. Windows closes the handle when the process is over.
        std::mem::forget(self);
        // The console's own host, which leaves by itself.
        stopped.retain(|name| !name.to_lowercase().starts_with("conhost.exe"));
        stopped
    }
}

fn own_job() -> io::Result<Handle> {
    // SAFETY: a null name and null security attributes make an unnamed job whose
    // handle is not inherited.
    let job = Handle(unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) });
    if job.0.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the struct is plain data for which all zeroes is valid.
    let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: the job handle is live, `info` outlives the call and the size is
    // its own; the current process's pseudo handle is always valid.
    let tied = unsafe {
        SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            std::mem::size_of_val(&info) as u32,
        ) != 0
            && AssignProcessToJobObject(job.0, GetCurrentProcess()) != 0
    };
    match tied {
        true => Ok(job),
        // Read before `job` is dropped, which makes a call of its own.
        false => Err(io::Error::last_os_error()),
    }
}

/// The processes in `job` other than this one.
fn members(job: &Handle) -> Vec<u32> {
    // JOBOBJECT_BASIC_PROCESS_ID_LIST: two u32 counts, then the ids as usize.
    // Room for far more than a run has.
    const HEADER: usize = 8 / std::mem::size_of::<usize>();
    let mut list = [0usize; 1024];
    // SAFETY: the buffer is writable, aligned for the struct and as long as the
    // size says.
    let read = unsafe {
        QueryInformationJobObject(
            job.0,
            JobObjectBasicProcessIdList,
            list.as_mut_ptr().cast(),
            std::mem::size_of_val(&list) as u32,
            std::ptr::null_mut(),
        )
    };
    if read == 0 {
        return Vec::new();
    }
    // Unused places are still zero, which is no process a job can hold.
    list[HEADER..]
        .iter()
        .map(|&pid| pid as u32)
        .filter(|&pid| pid != 0 && pid != std::process::id())
        .collect()
}

/// Ends process `pid` of `job`, waits until it is gone, and names it. `None`
/// when it was gone already or does not go.
fn end(job: &Handle, pid: u32) -> Option<String> {
    let access = PROCESS_TERMINATE | PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
    // SAFETY: OpenProcess touches no memory; a null answer is handled below.
    let process = Handle(unsafe { OpenProcess(access, 0, pid) });
    if process.0.is_null() {
        return None;
    }
    let mut ours = 0;
    // SAFETY: both handles are live and `ours` is writable. An open handle keeps
    // the id from being given away, so what this confirms is what ends below.
    let known = unsafe { IsProcessInJob(process.0, job.0, &mut ours) };
    if known == 0 || ours == 0 {
        return None;
    }
    let name = name(&process);
    // SAFETY: the handle is live and has the rights both calls need.
    let gone = unsafe {
        TerminateProcess(process.0, 1) != 0 && WaitForSingleObject(process.0, ENDING) == 0
    };
    gone.then(|| format!("{name} ({pid})"))
}

fn name(process: &Handle) -> String {
    let mut buffer = [0u16; 1024];
    let mut len = buffer.len() as u32;
    // SAFETY: the handle is live, and `len` is the buffer's length in u16s.
    let read = unsafe { QueryFullProcessImageNameW(process.0, 0, buffer.as_mut_ptr(), &mut len) };
    let path = String::from_utf16_lossy(&buffer[..if read == 0 { 0 } else { len as usize }]);
    path.rsplit('\\').next().unwrap_or_default().to_owned()
}
