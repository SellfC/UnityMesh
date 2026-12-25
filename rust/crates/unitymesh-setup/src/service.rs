use std::ffi::c_void;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use chrono::Local;
use unitymesh_core::atomic_io::write_file_atomic_utf8;
use unitymesh_core::client_helpers::quote_win32_arg;
use unitymesh_core::models::StatusResponse;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, FreeLibrary, GetLastError, BOOL, ERROR_SERVICE_ALREADY_RUNNING,
    ERROR_SERVICE_DOES_NOT_EXIST, HANDLE, INVALID_HANDLE_VALUE, MAX_PATH,
};
use windows::Win32::Security::{
    AllocateAndInitializeSid, CheckTokenMembership, FreeSid, PSID, SECURITY_NT_AUTHORITY,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows::Win32::System::Services::{
    ChangeServiceConfig2W, ChangeServiceConfigW, CloseServiceHandle, ControlService,
    CreateServiceW, DeleteService, OpenSCManagerW, OpenServiceW, QueryServiceStatus, StartServiceW,
    SC_ACTION, SC_ACTION_RESTART, SC_HANDLE, SC_MANAGER_ALL_ACCESS, SERVICE_ALL_ACCESS,
    SERVICE_AUTO_START, SERVICE_CONFIG_DESCRIPTION, SERVICE_CONFIG_FAILURE_ACTIONS,
    SERVICE_CONTROL_STOP, SERVICE_DEMAND_START, SERVICE_DESCRIPTIONW, SERVICE_ERROR_NORMAL,
    SERVICE_FAILURE_ACTIONSW, SERVICE_NO_CHANGE, SERVICE_RUNNING, SERVICE_START_PENDING,
    SERVICE_STATUS, SERVICE_STOPPED, SERVICE_WIN32_OWN_PROCESS,
};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, OpenProcess, QueryFullProcessImageNameW, TerminateProcess,
    WaitForSingleObject, INFINITE, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_TERMINATE,
};
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL};

use crate::acl::{
    ensure_auth_token, harden_install_acls, to_wide_nul, unblock_file, unblock_tree,
    write_config_shas,
};
use crate::cleanup::remove_nrpt_rules_in_root;
use crate::progress::{ProgressFileWriter, StepState};
use crate::shortcuts::{configure_spotify_prefs, register_uninstall_entry};
use crate::{safe_eprintln, safe_println, SERVICE_NAME};

pub const UAC_CANCELLED_TEXT: &str = "Операция отменена пользователем (UAC)";

pub fn is_uac_cancelled_error(msg: &str) -> bool {
    msg.contains(UAC_CANCELLED_TEXT) || msg.contains("1223")
}

const SECURITY_BUILTIN_DOMAIN_RID: u32 = 0x0000_0020;
const DOMAIN_ALIAS_RID_ADMINS: u32 = 0x0000_0220;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

struct HandleGuard(HANDLE);
impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0 .0.is_null() {
            // SAFETY: Valid Win32 HANDLE.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

struct ScHandleGuard(SC_HANDLE);
impl Drop for ScHandleGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0 .0.is_null() {
            // SAFETY: Valid SCM handle.
            unsafe {
                let _ = CloseServiceHandle(self.0);
            }
        }
    }
}

pub fn wide_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Returns true if the current process token is a member of Builtin Administrators (elevated).
pub fn is_elevated() -> bool {
    let mut sid = PSID::default();
    let ok = unsafe {
        AllocateAndInitializeSid(
            &SECURITY_NT_AUTHORITY,
            2,
            SECURITY_BUILTIN_DOMAIN_RID,
            DOMAIN_ALIAS_RID_ADMINS,
            0,
            0,
            0,
            0,
            0,
            0,
            &mut sid,
        )
    };
    if ok.is_err() {
        return false;
    }
    let mut is_member = BOOL(0);
    let check = unsafe { CheckTokenMembership(None, sid, &mut is_member) };
    unsafe {
        FreeSid(sid);
    }
    check.is_ok() && is_member.as_bool()
}

/// Launches `exe` elevated via UAC (`ShellExecuteExW` with verb `"runas"`) and waits for its exit code.
pub fn run_elevated_and_wait(
    exe: &Path,
    args: &[String],
    working_dir: Option<&Path>,
    hidden: bool,
) -> Result<i32, String> {
    let verb_w = to_wide_nul("runas");
    let file_w = to_wide_nul(&exe.to_string_lossy());
    let params_str = args
        .iter()
        .map(|a| quote_win32_arg(a))
        .collect::<Vec<_>>()
        .join(" ");
    let params_w = to_wide_nul(&params_str);
    let dir_w = working_dir.map(|d| to_wide_nul(&d.to_string_lossy()));

    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(verb_w.as_ptr()),
        lpFile: PCWSTR(file_w.as_ptr()),
        lpParameters: PCWSTR(params_w.as_ptr()),
        lpDirectory: dir_w
            .as_ref()
            .map(|w| PCWSTR(w.as_ptr()))
            .unwrap_or(PCWSTR::null()),
        nShow: if hidden { SW_HIDE.0 } else { SW_SHOWNORMAL.0 },
        ..Default::default()
    };

    // SAFETY: All wide strings outlive ShellExecuteExW call.
    let res = unsafe { ShellExecuteExW(&mut sei) };
    if let Err(e) = res {
        let code = unsafe { GetLastError().0 };
        if code == 1223 {
            return Err("Операция отменена пользователем (UAC)".to_string());
        }
        return Err(format!("Не удалось запросить права администратора: {e}"));
    }

    if sei.hProcess.is_invalid() || sei.hProcess.0.is_null() {
        return Ok(0);
    }
    let _guard = HandleGuard(sei.hProcess);
    unsafe {
        let _ = WaitForSingleObject(sei.hProcess, INFINITE);
    }
    let mut exit_code = 0u32;
    let ok = unsafe { GetExitCodeProcess(sei.hProcess, &mut exit_code) };
    if ok.is_ok() {
        Ok(exit_code as i32)
    } else {
        Ok(1)
    }
}

#[derive(Debug, Clone)]
pub struct ProcInfo {
    pub pid: u32,
    pub name: String,
    pub exe_path: String,
}

pub fn snapshot_processes() -> Vec<ProcInfo> {
    let mut out = Vec::new();
    let snap = match unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) } {
        Ok(h) if !h.is_invalid() && h != INVALID_HANDLE_VALUE => HandleGuard(h),
        _ => return out,
    };
    let mut pe = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    if unsafe { Process32FirstW(snap.0, &mut pe) }.is_err() {
        return out;
    }
    loop {
        let pid = pe.th32ProcessID;
        let name = wide_to_string(&pe.szExeFile);
        let exe_path = query_process_path(pid).unwrap_or_default();
        out.push(ProcInfo {
            pid,
            name,
            exe_path,
        });
        if unsafe { Process32NextW(snap.0, &mut pe) }.is_err() {
            break;
        }
    }
    out
}

fn query_process_path(pid: u32) -> Option<String> {
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let _guard = HandleGuard(h);
    let mut buf = vec![0u16; (MAX_PATH as usize) * 4];
    let mut len = buf.len() as u32;
    if unsafe {
        QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
    }
    .is_ok()
    {
        buf.truncate(len as usize);
        Some(String::from_utf16_lossy(&buf))
    } else {
        None
    }
}

pub fn terminate_pid(pid: u32) -> bool {
    if pid == 0 || pid == std::process::id() {
        return false;
    }
    let Ok(h) = (unsafe { OpenProcess(PROCESS_TERMINATE, false, pid) }) else {
        return false;
    };
    let _guard = HandleGuard(h);
    unsafe { TerminateProcess(h, 1).is_ok() }
}

pub fn stop_processes_by_name(names_lower: &[&str]) -> usize {
    let me = std::process::id();
    let mut count = 0usize;
    for p in snapshot_processes() {
        if p.pid == me {
            continue;
        }
        let low = p.name.to_ascii_lowercase();
        if names_lower.iter().any(|&n| low == n) && terminate_pid(p.pid) {
            count += 1;
        }
    }
    count
}

pub fn stop_processes_under_dir(base_dir: &Path, target_names_lower: &[&str]) -> usize {
    let me = std::process::id();
    let base_norm = base_dir
        .to_string_lossy()
        .trim_end_matches('\\')
        .to_ascii_lowercase();
    let mut count = 0usize;
    for p in snapshot_processes() {
        if p.pid == me {
            continue;
        }
        let name_low = p.name.to_ascii_lowercase();
        let path_low = p.exe_path.to_ascii_lowercase();
        let in_base = !path_low.is_empty()
            && (path_low.starts_with(&format!("{base_norm}\\")) || path_low == base_norm);
        if in_base && target_names_lower.iter().any(|&n| name_low == n) && terminate_pid(p.pid) {
            count += 1;
        }
    }
    count
}

/// Calls System32 `dnsapi.dll!DnsFlushResolverCache` securely (`LOAD_LIBRARY_SEARCH_SYSTEM32`, G15).
pub fn flush_windows_dns_cache() -> bool {
    let dll_w = to_wide_nul("dnsapi.dll");
    let hmod =
        match unsafe { LoadLibraryExW(PCWSTR(dll_w.as_ptr()), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
        {
            Ok(m) if !m.is_invalid() => m,
            _ => return false,
        };
    let ok = unsafe {
        type FlushFn = unsafe extern "system" fn() -> i32;
        match GetProcAddress(hmod, windows::core::s!("DnsFlushResolverCache")) {
            Some(proc_addr) => {
                let func: FlushFn = std::mem::transmute(proc_addr);
                func() != 0
            }
            None => false,
        }
    };
    unsafe {
        let _ = FreeLibrary(hmod);
    }
    ok
}

pub fn system32_exe(name: &str) -> PathBuf {
    let windir = std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("WINDIR"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    windir.join("System32").join(name)
}

pub fn remove_legacy_scheduled_task(task_name: &str) {
    use std::os::windows::process::CommandExt;
    let schtasks = system32_exe("schtasks.exe");
    let _ = Command::new(&schtasks)
        .args(["/End", "/TN", task_name])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    let _ = Command::new(&schtasks)
        .args(["/Delete", "/TN", task_name, "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

pub fn stop_service_wait(name: &str, timeout: Duration) -> Result<bool, String> {
    let scm = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ALL_ACCESS) }
        .map_err(|e| format!("OpenSCManagerW: {e}"))?;
    let _scm_guard = ScHandleGuard(scm);
    let name_w = to_wide_nul(name);
    let svc = match unsafe { OpenServiceW(scm, PCWSTR(name_w.as_ptr()), SERVICE_ALL_ACCESS) } {
        Ok(s) => ScHandleGuard(s),
        Err(_) => {
            let err = unsafe { GetLastError() };
            if err == ERROR_SERVICE_DOES_NOT_EXIST {
                return Ok(false);
            }
            return Err(format!("OpenServiceW({name}) failed: code={}", err.0));
        }
    };

    let mut st = SERVICE_STATUS::default();
    if unsafe { QueryServiceStatus(svc.0, &mut st) }.is_ok() && st.dwCurrentState == SERVICE_STOPPED
    {
        return Ok(true);
    }

    let _ = unsafe { ControlService(svc.0, SERVICE_CONTROL_STOP, &mut st) };
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if unsafe { QueryServiceStatus(svc.0, &mut st) }.is_ok()
            && st.dwCurrentState == SERVICE_STOPPED
        {
            return Ok(true);
        }
        thread::sleep(Duration::from_millis(200));
    }
    Ok(true)
}

pub fn delete_service_if_exists(name: &str) -> Result<bool, String> {
    let existed = stop_service_wait(name, Duration::from_secs(8))?;
    if !existed {
        return Ok(false);
    }
    let scm = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ALL_ACCESS) }
        .map_err(|e| format!("OpenSCManagerW: {e}"))?;
    let _scm_guard = ScHandleGuard(scm);
    let name_w = to_wide_nul(name);
    let Ok(svc) = (unsafe { OpenServiceW(scm, PCWSTR(name_w.as_ptr()), SERVICE_ALL_ACCESS) })
    else {
        return Ok(false);
    };
    let _svc_guard = ScHandleGuard(svc);
    unsafe { DeleteService(svc) }.map_err(|e| format!("DeleteService({name}): {e}"))?;
    Ok(true)
}

/// Gracefully stops conflicting Happ UI, HappService (sets Manual), and lingering Happ binaries.
pub fn stop_conflicting_happ<F: FnMut(&str)>(mut log: F) {
    let killed_ui = stop_processes_by_name(&["happ.exe"]);
    if killed_ui > 0 {
        log(&format!("Stopped {killed_ui} Happ.exe process(es)."));
    }

    if let Ok(scm) =
        unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ALL_ACCESS) }
    {
        let _scm_guard = ScHandleGuard(scm);
        let name_w = to_wide_nul("HappService");
        if let Ok(svc) = unsafe { OpenServiceW(scm, PCWSTR(name_w.as_ptr()), SERVICE_ALL_ACCESS) } {
            let _svc_guard = ScHandleGuard(svc);
            let mut st = SERVICE_STATUS::default();
            if unsafe { QueryServiceStatus(svc, &mut st) }.is_ok()
                && st.dwCurrentState != SERVICE_STOPPED
            {
                log("Stopping HappService...");
                let _ = unsafe { ControlService(svc, SERVICE_CONTROL_STOP, &mut st) };
                let dl = Instant::now() + Duration::from_secs(10);
                while Instant::now() < dl {
                    if unsafe { QueryServiceStatus(svc, &mut st) }.is_ok()
                        && st.dwCurrentState == SERVICE_STOPPED
                    {
                        log("HappService stopped cleanly.");
                        break;
                    }
                    thread::sleep(Duration::from_millis(250));
                }
            }
            let _ = unsafe {
                ChangeServiceConfigW(
                    svc,
                    windows::Win32::System::Services::ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE),
                    SERVICE_DEMAND_START,
                    windows::Win32::System::Services::SERVICE_ERROR(SERVICE_NO_CHANGE),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    None,
                    PCWSTR::null(),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    PCWSTR::null(),
                )
            };
            log("Set HappService StartupType to Manual.");
        }
    }

    const HAPP_PATHS: &[&str] = &[
        r"c:\program files\flyfrogllc\happ\core\xray.exe",
        r"c:\program files\flyfrogllc\happ\tun\sing-box.exe",
        r"c:\program files\flyfrogllc\happ\tun2\tun2proxy-bin.exe",
    ];
    let dl = Instant::now() + Duration::from_secs(5);
    while Instant::now() < dl {
        let lingering: Vec<ProcInfo> = snapshot_processes()
            .into_iter()
            .filter(|p| {
                let lp = p.exe_path.to_ascii_lowercase();
                HAPP_PATHS.iter().any(|&hp| lp == hp)
            })
            .collect();
        if lingering.is_empty() {
            break;
        }
        thread::sleep(Duration::from_millis(300));
    }
    for p in snapshot_processes() {
        let lp = p.exe_path.to_ascii_lowercase();
        if HAPP_PATHS.iter().any(|&hp| lp == hp) {
            log(&format!(
                "Force-stopping lingering Happ child PID={} ({})",
                p.pid, p.exe_path
            ));
            terminate_pid(p.pid);
        }
    }
}

pub fn register_and_start_service(svc_exe: &Path) -> Result<(), String> {
    let scm = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ALL_ACCESS) }
        .map_err(|e| format!("OpenSCManagerW: {e}"))?;
    let _scm_guard = ScHandleGuard(scm);

    let name_w = to_wide_nul(SERVICE_NAME);
    let disp_w = to_wide_nul("UnityMesh VPN Service");
    let bin_w = to_wide_nul(&format!("\"{}\"", svc_exe.display()));

    let svc = match unsafe { OpenServiceW(scm, PCWSTR(name_w.as_ptr()), SERVICE_ALL_ACCESS) } {
        Ok(existing) => {
            let existing = ScHandleGuard(existing);
            unsafe {
                ChangeServiceConfigW(
                    existing.0,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_AUTO_START,
                    SERVICE_ERROR_NORMAL,
                    PCWSTR(bin_w.as_ptr()),
                    PCWSTR::null(),
                    None,
                    PCWSTR::null(),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    PCWSTR(disp_w.as_ptr()),
                )
            }
            .map_err(|e| format!("ChangeServiceConfigW: {e}"))?;
            existing
        }
        Err(_) => {
            let created = unsafe {
                CreateServiceW(
                    scm,
                    PCWSTR(name_w.as_ptr()),
                    PCWSTR(disp_w.as_ptr()),
                    SERVICE_ALL_ACCESS,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_AUTO_START,
                    SERVICE_ERROR_NORMAL,
                    PCWSTR(bin_w.as_ptr()),
                    PCWSTR::null(),
                    None,
                    PCWSTR::null(),
                    PCWSTR::null(),
                    PCWSTR::null(),
                )
            }
            .map_err(|e| format!("CreateServiceW: {e}"))?;
            ScHandleGuard(created)
        }
    };

    let mut desc_w = to_wide_nul(
        "UnityMesh VPN native background controller (auto-starts reliably on boot regardless of Windows Energy Saver)",
    );
    let desc = SERVICE_DESCRIPTIONW {
        lpDescription: PWSTR(desc_w.as_mut_ptr()),
    };
    let _ = unsafe {
        ChangeServiceConfig2W(
            svc.0,
            SERVICE_CONFIG_DESCRIPTION,
            Some(&desc as *const _ as *const c_void),
        )
    };

    let mut actions = [
        SC_ACTION {
            Type: SC_ACTION_RESTART,
            Delay: 3000,
        },
        SC_ACTION {
            Type: SC_ACTION_RESTART,
            Delay: 5000,
        },
        SC_ACTION {
            Type: SC_ACTION_RESTART,
            Delay: 10000,
        },
    ];
    let fail = SERVICE_FAILURE_ACTIONSW {
        dwResetPeriod: 86400,
        lpRebootMsg: PWSTR::null(),
        lpCommand: PWSTR::null(),
        cActions: actions.len() as u32,
        lpsaActions: actions.as_mut_ptr(),
    };
    let _ = unsafe {
        ChangeServiceConfig2W(
            svc.0,
            SERVICE_CONFIG_FAILURE_ACTIONS,
            Some(&fail as *const _ as *const c_void),
        )
    };

    if let Err(e) = unsafe { StartServiceW(svc.0, None) } {
        let code = unsafe { GetLastError() };
        if code != ERROR_SERVICE_ALREADY_RUNNING {
            return Err(format!("StartServiceW: {e}"));
        }
    }
    Ok(())
}

pub fn query_service_running_or_starting(name: &str) -> bool {
    let Ok(scm) =
        (unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ALL_ACCESS) })
    else {
        return false;
    };
    let _scm_guard = ScHandleGuard(scm);
    let name_w = to_wide_nul(name);
    let Ok(svc) = (unsafe { OpenServiceW(scm, PCWSTR(name_w.as_ptr()), SERVICE_ALL_ACCESS) })
    else {
        return false;
    };
    let _svc_guard = ScHandleGuard(svc);
    let mut st = SERVICE_STATUS::default();
    unsafe { QueryServiceStatus(svc, &mut st) }.is_ok()
        && (st.dwCurrentState == SERVICE_RUNNING || st.dwCurrentState == SERVICE_START_PENDING)
}

pub fn test_local_port(port: u16, timeout_ms: u64) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(timeout_ms)).is_ok()
}

pub fn fetch_daemon_status_sync(port: u16, token: &str) -> Option<StatusResponse> {
    if token.trim().is_empty() {
        return None;
    }
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(1200)).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(1500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(1500)));
    let req = format!(
        "GET /status HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-UnityMesh-Token: {}\r\nConnection: close\r\n\r\n",
        token.trim()
    );
    stream.write_all(req.as_bytes()).ok()?;
    let mut resp = Vec::with_capacity(4096);
    let _ = stream.read_to_end(&mut resp);
    let text = String::from_utf8_lossy(&resp);
    let (_, body) = text.split_once("\r\n\r\n")?;
    serde_json::from_str::<StatusResponse>(body).ok()
}

/// Copies all files from `payload_src` to `base_dir`, copying `version.txt` last and unblocking MOTW.
pub fn copy_payload_tree(payload_src: &Path, base_dir: &Path) -> Result<usize, String> {
    if !payload_src.is_dir() {
        return Err(format!(
            "Payload directory not found: {}",
            payload_src.display()
        ));
    }
    fs::create_dir_all(base_dir).map_err(|e| format!("create base_dir: {e}"))?;
    fs::create_dir_all(base_dir.join("bin")).map_err(|e| format!("create bin: {e}"))?;
    fs::create_dir_all(base_dir.join("logs")).map_err(|e| format!("create logs: {e}"))?;

    let mut files = Vec::new();
    collect_files_recursive(payload_src, payload_src, &mut files)?;
    // Copy version.txt last so partial installs never advertise the new version early.
    files.sort_by_key(|rel| {
        if rel.file_name().and_then(|s| s.to_str()) == Some("version.txt") {
            1u8
        } else {
            0u8
        }
    });

    let mut copied = 0usize;
    for rel in files {
        // Never deploy source code or legacy PS1/batch wrapper files.
        let rel_str = rel.to_string_lossy().to_ascii_lowercase();
        if rel_str.starts_with("src\\")
            || rel_str.starts_with("lib\\")
            || rel_str.ends_with(".ps1")
            || rel_str.ends_with(".bat")
            || rel_str.ends_with(".cmd")
        {
            continue;
        }
        let src = payload_src.join(&rel);
        let dst = base_dir.join(&rel);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
        let mut last_err = None;
        for attempt in 0..5 {
            match copy_with_self_replace(&src, &dst) {
                Ok(()) => {
                    unblock_file(&dst);
                    last_err = None;
                    copied += 1;
                    break;
                }
                Err(e) => {
                    last_err = Some(e);
                    if attempt < 4 {
                        thread::sleep(Duration::from_millis(300));
                    }
                }
            }
        }
        if let Some(e) = last_err {
            return Err(format!(
                "Failed copying {} -> {}: {e}",
                src.display(),
                dst.display()
            ));
        }
    }
    Ok(copied)
}

/// Copies `src` to `dst`, handling the case where `dst` is a currently running `.exe` by renaming
/// the running image to `dst.old` (or `dst.old.<pid>` if `.old` is still locked) and scheduling
/// the renamed `.old` binary for deletion on reboot.
pub fn copy_with_self_replace(src: &Path, dst: &Path) -> std::io::Result<()> {
    if src == dst {
        return Ok(());
    }
    match fs::copy(src, dst) {
        Ok(_) => Ok(()),
        Err(e) if matches!(e.raw_os_error(), Some(5 | 32)) => {
            let mut old_path = PathBuf::from(format!("{}.old", dst.display()));
            if old_path.exists() && fs::remove_file(&old_path).is_err() {
                old_path = PathBuf::from(format!("{}.old.{}", dst.display(), std::process::id()));
                let _ = fs::remove_file(&old_path);
            }
            fs::rename(dst, &old_path)?;
            if let Err(copy_err) = fs::copy(src, dst) {
                let _ = fs::rename(&old_path, dst);
                return Err(copy_err);
            }
            let _ = crate::cleanup::schedule_delete_on_reboot(&old_path);
            Ok(())
        }
        Err(e) => Err(e),
    }
}

fn collect_files_recursive(root: &Path, cur: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(cur).map_err(|e| format!("read_dir({}): {e}", cur.display()))?;
    for ent in entries.flatten() {
        let p = ent.path();
        if p.is_dir() {
            collect_files_recursive(root, &p, out)?;
        } else if p.is_file() {
            if let Ok(rel) = p.strip_prefix(root) {
                out.push(rel.to_path_buf());
            }
        }
    }
    Ok(())
}

/// Removes leftover `*.old` / `*.old.<pid>` binaries from earlier self-replacing updates (best-effort).
pub fn cleanup_stale_old_files(base_dir: &Path) {
    if let Ok(entries) = fs::read_dir(base_dir) {
        for ent in entries.flatten() {
            let p = ent.path();
            if p.is_file()
                && p.file_name().and_then(|s| s.to_str()).is_some_and(|n| {
                    let low = n.to_ascii_lowercase();
                    low.ends_with(".old") || low.contains(".exe.old.")
                })
            {
                let _ = fs::remove_file(&p);
            }
        }
    }
}

/// Executes the elevated `install-service` phase with optional JSONL progress reporting.
pub fn run_install_service(stage_dir: Option<&Path>, base_dir: &Path, elevated_flag: bool) -> i32 {
    run_install_service_with_progress(stage_dir, base_dir, elevated_flag, None)
}

pub fn run_install_service_with_progress(
    stage_dir: Option<&Path>,
    base_dir: &Path,
    elevated_flag: bool,
    progress_file: Option<&Path>,
) -> i32 {
    if !is_elevated() {
        if elevated_flag {
            safe_eprintln!("ERROR: install-service must run as Administrator.");
            return 1;
        }
        let Ok(cur_exe) = std::env::current_exe() else {
            safe_eprintln!("ERROR: cannot resolve current executable for UAC elevation.");
            return 1;
        };
        let mut args = vec![
            "install-service".to_string(),
            "--elevated".to_string(),
            "--base-dir".to_string(),
            base_dir.to_string_lossy().to_string(),
        ];
        if let Some(st) = stage_dir {
            args.push("--stage-dir".to_string());
            args.push(st.to_string_lossy().to_string());
        }
        if let Some(pf) = progress_file {
            args.push("--progress-file".to_string());
            args.push(pf.to_string_lossy().to_string());
        }
        return match run_elevated_and_wait(&cur_exe, &args, stage_dir, true) {
            Ok(code) => code,
            Err(e) => {
                safe_eprintln!("ERROR: {e}");
                1
            }
        };
    }

    let reporter = progress_file.map(|p| ProgressFileWriter::new(p.to_path_buf()));
    let emit_step = |step: &str, st: StepState, pct: u8, msg: &str| {
        if let Some(r) = &reporter {
            r.emit_step(step, st, pct, msg);
        }
    };
    let emit_log = |step: &str, pct: u8, msg: &str, detail: &str| {
        if let Some(r) = &reporter {
            r.emit_log(step, pct, msg, detail);
        }
    };

    cleanup_stale_old_files(base_dir);

    let log_dir = base_dir.join("logs");
    let _ = fs::create_dir_all(&log_dir);
    let log_path = log_dir.join("install.log");
    let _ = fs::write(&log_path, "");

    let write_log = |msg: &str| {
        let line = format!("[{}] {}", Local::now().format("%Y-%m-%d %H:%M:%S"), msg);
        safe_println!("{line}");
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&log_path) {
            let _ = writeln!(f, "{line}");
        }
    };

    write_log("=== Starting UnityMeshVPN Elevated Native Install ===");
    emit_step(
        "stop_services",
        StepState::Active,
        24,
        "Остановка предыдущих служб и процессов...",
    );

    // 1. Stop previous service & core processes cleanly.
    // Only stop UnityMeshVPN.exe when deploying staged files (not when GUI clicks "Запустить (UAC)").
    let replacing_files = stage_dir.is_some();
    if replacing_files {
        let _ = stop_processes_by_name(&["unitymeshvpn.exe"]);
    }
    let _ = stop_service_wait(SERVICE_NAME, Duration::from_secs(8));
    remove_legacy_scheduled_task(SERVICE_NAME);
    let _ = stop_processes_under_dir(
        base_dir,
        &["unitymeshservice.exe", "xray.exe", "sing-box.exe"],
    );

    let stop_dl = Instant::now() + Duration::from_secs(6);
    while Instant::now() < stop_dl {
        let base_low = base_dir
            .to_string_lossy()
            .trim_end_matches('\\')
            .to_ascii_lowercase();
        let any_alive = snapshot_processes().iter().any(|p| {
            let n = p.name.to_ascii_lowercase();
            let ep = p.exe_path.to_ascii_lowercase();
            (replacing_files && n == "unitymeshvpn.exe")
                || (ep.starts_with(&format!("{base_low}\\"))
                    && matches!(
                        n.as_str(),
                        "unitymeshservice.exe" | "xray.exe" | "sing-box.exe"
                    ))
        });
        if !any_alive {
            break;
        }
        thread::sleep(Duration::from_millis(200));
    }

    // Stop conflicting Happ / HappService
    stop_conflicting_happ(|m| {
        write_log(m);
        emit_log("stop_services", 34, "Остановка конфликтующих служб...", m);
    });
    emit_step(
        "stop_services",
        StepState::Done,
        38,
        "Конфликтующие службы остановлены",
    );

    // 2. Copy payload if stage_dir provided
    emit_step(
        "copy_acl",
        StepState::Active,
        42,
        "Копирование файлов программы...",
    );
    if let Some(stage) = stage_dir {
        unblock_tree(stage);
        let payload_dir = if stage.join("payload").is_dir() {
            stage.join("payload")
        } else {
            stage.to_path_buf()
        };
        match copy_payload_tree(&payload_dir, base_dir) {
            Ok(n) => {
                let msg = format!("Copied {n} payload file(s) to {}", base_dir.display());
                write_log(&msg);
                emit_log(
                    "copy_acl",
                    56,
                    &format!("Скопировано файлов: {n}. Настройка прав доступа..."),
                    &msg,
                );
            }
            Err(e) => {
                let err_msg = format!("Ошибка копирования файлов: {e}");
                write_log(&format!("ERROR copying payload: {e}"));
                emit_step("copy_acl", StepState::Error, 50, &err_msg);
                return 1;
            }
        }
    }

    // 3. Configure Spotify prefs if enabled in state.json
    configure_spotify_prefs(base_dir, |m| {
        write_log(m);
        emit_log("copy_acl", 60, "Настройка конфигурации и прав ACL...", m);
    });

    // 4. Ensure default state.json, ui-settings.json, auth.token, config-shas.json & harden ACLs
    let ui_settings = base_dir.join("ui-settings.json");
    if !ui_settings.is_file() {
        let _ = write_file_atomic_utf8(
            &ui_settings,
            "{\r\n  \"minimize_to_tray\": true,\r\n  \"hotkey_enabled\": true\r\n}\r\n",
            false,
        );
    }
    let state_path = base_dir.join("state.json");
    if !state_path.is_file() {
        let _ = write_file_atomic_utf8(
            &state_path,
            r#"{"autostart_vpn":true,"discord_tun_enabled":true}"#,
            false,
        );
        write_log("Created default state.json.");
    }

    let token_path = base_dir.join("auth.token");
    let token = match ensure_auth_token(&token_path) {
        Ok((tok, created)) => {
            if created {
                write_log("Generated new cryptographic 32-byte auth.token.");
            } else {
                write_log("Preserved existing auth.token.");
            }
            tok
        }
        Err(e) => {
            write_log(&format!("ERROR ensuring auth.token: {e}"));
            emit_step(
                "copy_acl",
                StepState::Error,
                62,
                &format!("Не удалось создать auth.token: {e}"),
            );
            return 1;
        }
    };

    if let Err(e) = write_config_shas(base_dir) {
        write_log(&format!("WARNING: {e}"));
    }
    for w in harden_install_acls(base_dir) {
        write_log(&format!("WARNING ACL: {w}"));
    }
    write_log("Applied hardened NTFS ACLs.");
    emit_step(
        "copy_acl",
        StepState::Done,
        68,
        "Файлы скопированы и защищены ACL",
    );

    // 5. Clean stale NRPT before service start
    emit_step(
        "register_service",
        StepState::Active,
        72,
        "Регистрация службы Windows (LocalSystem)...",
    );
    let removed_nrpt = remove_nrpt_rules_in_root(
        windows::Win32::System::Registry::HKEY_LOCAL_MACHINE,
        r"SYSTEM\CurrentControlSet\Services\Dnscache\Parameters\DnsPolicyConfig",
    );
    if removed_nrpt > 0 {
        write_log(&format!(
            "Cleaned {removed_nrpt} stale UnityMeshDiscord NRPT rule(s)."
        ));
    }

    // 6. Register and start native Rust UnityMeshService.exe
    let svc_exe = base_dir.join("UnityMeshService.exe");
    if !svc_exe.is_file() {
        let msg = format!("Отсутствует файл службы: {}", svc_exe.display());
        write_log(&format!("ERROR: Missing {}", svc_exe.display()));
        emit_step("register_service", StepState::Error, 74, &msg);
        return 1;
    }
    if let Err(e) = register_and_start_service(&svc_exe) {
        write_log(&format!("ERROR registering/starting service: {e}"));
        emit_step(
            "register_service",
            StepState::Error,
            76,
            &format!("Не удалось запустить службу Windows: {e}"),
        );
        return 1;
    }
    let reg_msg = format!(
        "Registered and started Windows Service '{}' -> {}",
        SERVICE_NAME,
        svc_exe.display()
    );
    write_log(&reg_msg);
    emit_log(
        "register_service",
        80,
        "Ожидание запуска службы UnityMeshVPN...",
        &reg_msg,
    );

    // 7. Register Windows Installed Apps (Uninstall) entry
    if let Err(e) = register_uninstall_entry(base_dir) {
        write_log(&format!("WARNING registering Uninstall entry: {e}"));
    }

    // 8. Wait up to 45s for 127.0.0.1:10810 readiness
    write_log("Waiting up to 45s for 127.0.0.1:10810 readiness...");
    let dl = Instant::now() + Duration::from_secs(45);
    let mut ready = false;
    let mut last_socks = false;
    let mut api_ok = false;
    let start_wait = Instant::now();
    while Instant::now() < dl {
        api_ok = test_local_port(10810, 200);
        if api_ok {
            if let Some(st) = fetch_daemon_status_sync(10810, &token) {
                last_socks = st.socks_listening;
                let need_socks = st.vpn_enabled;
                if !st.starting && (!need_socks || st.socks_listening) {
                    ready = true;
                    break;
                }
            }
        }
        let elapsed = start_wait.elapsed().as_secs();
        let wait_pct = (80 + (elapsed.min(10) as u8)).min(90);
        emit_step(
            "register_service",
            StepState::Active,
            wait_pct,
            "Ожидание готовности службы (127.0.0.1:10810)...",
        );
        thread::sleep(Duration::from_millis(400));
    }

    let _ = flush_windows_dns_cache();
    write_log("Flushed Windows DNS cache.");

    if ready {
        write_log(&format!(
            "SUCCESS: 127.0.0.1:10810 ready (socks={last_socks})."
        ));
        emit_step(
            "register_service",
            StepState::Done,
            92,
            "Служба UnityMeshVPN запущена и готова",
        );
        0
    } else {
        write_log(&format!(
            "WARNING: Readiness check did not complete within 45s (api={api_ok}, socks={last_socks})."
        ));
        emit_step(
            "register_service",
            StepState::Done,
            92,
            "Служба зарегистрирована (продолжает запуск в фоне)",
        );
        2
    }
}
