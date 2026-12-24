use std::ffi::c_void;
use std::fs::OpenOptions;
use std::io;
use std::mem::{size_of, zeroed};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::process::{Child, Command};
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, SetPriorityClass, TerminateProcess,
    ABOVE_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, NORMAL_PRIORITY_CLASS, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, PROCESS_SET_QUOTA,
    PROCESS_TERMINATE,
};

#[link(name = "kernel32")]
extern "system" {
    fn ProcessIdToSessionId(dw_process_id: u32, p_session_id: *mut u32) -> i32;
}

pub struct OwnedHandle(HANDLE);

impl OwnedHandle {
    pub fn new(h: HANDLE) -> Option<Self> {
        if h.is_invalid() || h.0.is_null() {
            None
        } else {
            Some(Self(h))
        }
    }

    pub fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0 .0.is_null() {
            // SAFETY: Valid owned Win32 kernel handle.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// RAII Windows Job Object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
/// Guarantees every child `xray.exe` / `sing-box.exe` terminates when the daemon exits or crashes.
pub struct ProcessJob {
    handle: HANDLE,
}

// SAFETY: Windows Job Object kernel handles are safe to share across threads.
unsafe impl Send for ProcessJob {}
// SAFETY: Windows Job Object kernel handles are safe to share across threads.
unsafe impl Sync for ProcessJob {}

impl ProcessJob {
    pub fn new() -> io::Result<Self> {
        // SAFETY: Creating an anonymous Windows Job Object.
        let handle = unsafe { CreateJobObjectW(None, None) }
            .map_err(|e| io::Error::other(format!("CreateJobObjectW: {e}")))?;

        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { zeroed() };
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

        // SAFETY: `handle` is valid and `info` matches `JobObjectExtendedLimitInformation`.
        let res = unsafe {
            SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast::<c_void>(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if let Err(e) = res {
            // SAFETY: Clean up handle before returning error.
            unsafe {
                let _ = CloseHandle(handle);
            }
            return Err(io::Error::other(format!("SetInformationJobObject: {e}")));
        }

        Ok(Self { handle })
    }

    pub fn assign_child(&self, child: &Child) -> io::Result<()> {
        if let Some(raw_ptr) = child.raw_handle() {
            // SAFETY: `self.handle` is a valid Job Object and `raw_ptr` is the live child process handle.
            unsafe { AssignProcessToJobObject(self.handle, HANDLE(raw_ptr)) }
                .map_err(|e| io::Error::other(format!("AssignProcessToJobObject: {e}")))?;
            return Ok(());
        }
        if let Some(pid) = child.id() {
            return self.assign_pid(pid);
        }
        Err(io::Error::other("child process handle unavailable"))
    }

    pub fn assign_pid(&self, pid: u32) -> io::Result<()> {
        // SAFETY: Opening process handle for job assignment.
        let proc_h = unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, false, pid) }
            .map_err(|e| io::Error::other(format!("OpenProcess({pid}): {e}")))?;
        let _guard = OwnedHandle::new(proc_h);
        // SAFETY: Both handles are valid.
        unsafe { AssignProcessToJobObject(self.handle, proc_h) }
            .map_err(|e| io::Error::other(format!("AssignProcessToJobObject({pid}): {e}")))
    }
}

impl Drop for ProcessJob {
    fn drop(&mut self) {
        if !self.handle.is_invalid() && !self.handle.0.is_null() {
            // SAFETY: Closing Job Object handle terminates all assigned processes.
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

pub struct ManagedChild {
    child: Child,
    pid: u32,
}

impl ManagedChild {
    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn try_exit_code(&mut self) -> Option<i32> {
        match self.child.try_wait() {
            Ok(Some(status)) => Some(status.code().unwrap_or(-1)),
            _ => None,
        }
    }

    pub async fn kill_and_wait(&mut self, timeout: Duration) {
        if matches!(self.child.try_wait(), Ok(Some(_))) {
            return;
        }
        let _ = self.child.start_kill();
        let _ = tokio::time::timeout(timeout, self.child.wait()).await;
    }
}

pub fn set_current_process_normal_priority() {
    let pid = std::process::id();
    // SAFETY: Setting current process priority to NORMAL_PRIORITY_CLASS.
    if let Ok(h) = unsafe { OpenProcess(PROCESS_SET_INFORMATION, false, pid) } {
        let _guard = OwnedHandle::new(h);
        unsafe {
            let _ = SetPriorityClass(h, NORMAL_PRIORITY_CLASS);
        }
    }
}

pub fn spawn_hidden_child(
    exe: &Path,
    args: &[String],
    cwd: &Path,
    stdout_path: Option<&Path>,
    stderr_path: Option<&Path>,
    above_normal: bool,
    job: Option<&ProcessJob>,
) -> io::Result<ManagedChild> {
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .creation_flags(CREATE_NO_WINDOW.0);

    if let Some(p) = stdout_path {
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let f = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(p)?;
        cmd.stdout(Stdio::from(f));
    } else {
        cmd.stdout(Stdio::null());
    }

    if let Some(p) = stderr_path {
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let f = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(p)?;
        cmd.stderr(Stdio::from(f));
    } else {
        cmd.stderr(Stdio::null());
    }

    let mut child = cmd.spawn()?;
    let pid = child.id().unwrap_or(0);

    if let Some(j) = job {
        if let Err(e) = j.assign_child(&child) {
            // If job assignment failed and process already exited, ignore; otherwise best effort.
            if matches!(child.try_wait(), Ok(None)) {
                let _ = e;
            }
        }
    }

    if above_normal {
        if let Some(raw_ptr) = child.raw_handle() {
            // SAFETY: Valid live child handle.
            unsafe {
                let _ = SetPriorityClass(HANDLE(raw_ptr), ABOVE_NORMAL_PRIORITY_CLASS);
            }
        }
    }

    Ok(ManagedChild { child, pid })
}

#[derive(Debug, Clone)]
pub struct ProcessSnapshotEntry {
    pub pid: u32,
    pub exe_name: String,
    pub full_path: Option<String>,
    pub session_id: Option<u32>,
}

pub fn query_process_image_path(pid: u32) -> Option<String> {
    // SAFETY: Opens limited query handle to inspect process image path.
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let _guard = OwnedHandle::new(h)?;
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: Buffer pointer and length are valid.
    unsafe {
        QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
            .ok()?;
    }
    Some(String::from_utf16_lossy(&buf[..len as usize]))
}

pub fn snapshot_processes() -> Vec<ProcessSnapshotEntry> {
    let mut out = Vec::new();
    // SAFETY: Standard Toolhelp32 snapshot.
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return out;
    };
    if snap == INVALID_HANDLE_VALUE {
        return out;
    }
    let _snap_guard = OwnedHandle::new(snap);

    let mut entry: PROCESSENTRY32W = unsafe { zeroed() };
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;

    // SAFETY: `entry.dwSize` initialized.
    if unsafe { Process32FirstW(snap, &mut entry) }.is_err() {
        return out;
    }

    loop {
        let nul_pos = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        let exe_name = String::from_utf16_lossy(&entry.szExeFile[..nul_pos]);
        let pid = entry.th32ProcessID;
        let full_path = if pid > 4 {
            query_process_image_path(pid)
        } else {
            None
        };
        let mut sess = 0u32;
        let session_id = if pid > 4 && unsafe { ProcessIdToSessionId(pid, &mut sess) } != 0 {
            Some(sess)
        } else {
            None
        };
        out.push(ProcessSnapshotEntry {
            pid,
            exe_name,
            full_path,
            session_id,
        });

        // SAFETY: Advancing Toolhelp32 enumeration.
        if unsafe { Process32NextW(snap, &mut entry) }.is_err() {
            break;
        }
    }
    out
}

pub fn terminate_pid(pid: u32) -> bool {
    if pid <= 4 || pid == std::process::id() {
        return false;
    }
    // SAFETY: Standard TerminateProcess on target PID.
    let Ok(h) = (unsafe { OpenProcess(PROCESS_TERMINATE, false, pid) }) else {
        return false;
    };
    let Some(_guard) = OwnedHandle::new(h) else {
        return false;
    };
    unsafe { TerminateProcess(h, 1).is_ok() }
}

pub fn is_pid_alive(pid: u32) -> bool {
    if pid <= 4 {
        return false;
    }
    // SAFETY: Querying process exit code.
    let Ok(h) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return false;
    };
    let Some(_guard) = OwnedHandle::new(h) else {
        return false;
    };
    let mut exit_code = 0u32;
    let ok =
        unsafe { windows::Win32::System::Threading::GetExitCodeProcess(h, &mut exit_code).is_ok() };
    ok && exit_code == 259 // STILL_ACTIVE
}

pub fn stop_processes_by_exact_path(exe_path: &Path) -> usize {
    let target_norm = exe_path.to_string_lossy().to_ascii_lowercase();
    if target_norm.is_empty() {
        return 0;
    }
    let self_pid = std::process::id();
    let mut killed = 0usize;
    for proc_entry in snapshot_processes() {
        if proc_entry.pid <= 4 || proc_entry.pid == self_pid {
            continue;
        }
        if let Some(ref p) = proc_entry.full_path {
            if p.to_ascii_lowercase() == target_norm && terminate_pid(proc_entry.pid) {
                killed += 1;
            }
        }
    }
    killed
}
